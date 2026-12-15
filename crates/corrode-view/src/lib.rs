//! Viewer for Corrode 3D.
//!
//! One code path serves desktop, Android and the browser. It shows a scene
//! through its first camera, or framed automatically if it has none. There
//! are no controls yet.

use std::sync::Arc;

use corrode_core::gpu::{self, Gpu};
use corrode_core::render::{RenderSettings, Renderer, SceneGpu};
use corrode_core::scene::{Scene, View};
use corrode_core::wgpu;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

/// A window together with everything needed to draw into it.
struct Canvas {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    renderer: Renderer,
    uploaded: SceneGpu,
}

impl Canvas {
    async fn open(
        instance: wgpu::Instance,
        window: Arc<Window>,
        scene: Arc<Scene>,
    ) -> Result<Self, String> {
        let surface = instance
            .create_surface(window.clone())
            .map_err(|error| format!("could not create a drawing surface: {error}"))?;
        let gpu = Gpu::new(&instance, Some(&surface))
            .await
            .map_err(|error| error.to_string())?;
        let size = window.inner_size();
        let config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the graphics adapter cannot present to this window")?;
        surface.configure(&gpu.device, &config);
        log::info!("rendering with {:?}", gpu.summary());
        let renderer = Renderer::new(&gpu, config.format);
        let uploaded = renderer.upload(&scene);
        Ok(Self {
            window,
            surface,
            config,
            gpu,
            renderer,
            uploaded,
        })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.gpu.device, &self.config);
        self.window.request_redraw();
    }

    fn draw(&mut self, scene: &Scene) {
        use wgpu::CurrentSurfaceTexture as Current;
        let frame = match self.surface.get_current_texture() {
            Current::Success(frame) | Current::Suboptimal(frame) => frame,
            Current::Outdated | Current::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                self.window.request_redraw();
                return;
            }
            Current::Timeout | Current::Occluded => return,
            Current::Validation => {
                log::error!("the drawing surface rejected a frame");
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let (width, height) = (self.config.width, self.config.height);
        match view_of(scene, width as f32 / height as f32) {
            Some(camera) => self.renderer.render(
                &self.uploaded,
                &camera,
                &RenderSettings::default(),
                &view,
                width,
                height,
            ),
            // Nothing to look at: show the empty background.
            None => {
                let [r, g, b] = scene.environment.background.map(f64::from);
                self.gpu.clear(&view, [r, g, b, 1.0]);
            }
        }
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
    }
}

/// The scene's first camera, or a view that fits everything in a picture of
/// the given shape. `None` if the scene has neither a camera nor geometry.
fn view_of(scene: &Scene, aspect: f32) -> Option<View> {
    scene
        .camera_nodes()
        .first()
        .and_then(|&node| scene.view_from(node))
        .or_else(|| scene.framing_view(aspect))
}

/// Sent to the event loop when the canvas has finished opening.
pub struct Opened(Result<Canvas, String>);

struct Viewer {
    instance: wgpu::Instance,
    scene: Arc<Scene>,
    // Only the browser build opens the canvas in the background and needs to
    // send the result back.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    proxy: EventLoopProxy<Opened>,
    canvas: Option<Canvas>,
}

impl Viewer {
    fn window_attributes() -> winit::window::WindowAttributes {
        let attributes = Window::default_attributes().with_title("Corrode View");
        #[cfg(target_arch = "wasm32")]
        let attributes = {
            use winit::platform::web::WindowAttributesExtWebSys;
            attributes.with_append(true)
        };
        attributes
    }

    fn accept(&mut self, event_loop: &ActiveEventLoop, opened: Opened) {
        match opened.0 {
            Ok(canvas) => {
                canvas.window.request_redraw();
                self.canvas = Some(canvas);
            }
            Err(error) => {
                log::error!("{error}");
                event_loop.exit();
            }
        }
    }
}

impl ApplicationHandler<Opened> for Viewer {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.canvas.is_some() {
            return;
        }
        let window = match event_loop.create_window(Self::window_attributes()) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                log::error!("could not open a window: {error}");
                event_loop.exit();
                return;
            }
        };
        let opening = Canvas::open(self.instance.clone(), window, self.scene.clone());

        // A browser cannot block while the device opens, so finish in the
        // background and hand the result back through the event loop.
        #[cfg(target_arch = "wasm32")]
        {
            let proxy = self.proxy.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let _ = proxy.send_event(Opened(opening.await));
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.accept(event_loop, Opened(pollster::block_on(opening)));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, opened: Opened) {
        self.accept(event_loop, opened);
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        // Android takes the drawing surface away while the app is in the
        // background, so let go of it and open a new one on return.
        self.canvas = None;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(canvas) = &mut self.canvas {
                    canvas.resize(size);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(canvas) = &mut self.canvas {
                    canvas.draw(&self.scene);
                }
            }
            _ => {}
        }
    }
}

fn viewer(event_loop: &EventLoop<Opened>, mut scene: Scene) -> Viewer {
    scene.add_default_light_if_unlit();
    Viewer {
        scene: Arc::new(scene),
        instance: gpu::instance(Some(Box::new(event_loop.owned_display_handle()))),
        proxy: event_loop.create_proxy(),
        canvas: None,
    }
}

/// Open a window showing `scene` and run until it is closed.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn run(scene: Scene) -> Result<(), winit::error::EventLoopError> {
    let _ = env_logger::builder()
        .filter_level(log::LevelFilter::Info)
        .parse_default_env()
        .try_init();
    let event_loop = EventLoop::with_user_event().build()?;
    let mut viewer = viewer(&event_loop, scene);
    event_loop.run_app(&mut viewer)
}

/// Entry point called by Android when the activity starts.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("corrode")
            .with_max_level(log::LevelFilter::Info),
    );
    let event_loop = match EventLoop::with_user_event().with_android_app(app).build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            log::error!("could not start the event loop: {error}");
            return;
        }
    };
    // There is no way to pick a file yet, so show the built-in scene.
    let mut viewer = viewer(&event_loop, Scene::demo());
    if let Err(error) = event_loop.run_app(&mut viewer) {
        log::error!("the viewer stopped: {error}");
    }
}

/// Entry point called by the browser when the module loads.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() -> Result<(), wasm_bindgen::JsValue> {
    use winit::platform::web::EventLoopExtWebSys;

    console_error_panic_hook::set_once();
    let event_loop = EventLoop::with_user_event()
        .build()
        .map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))?;
    // There is no way to pick a file yet, so show the built-in scene.
    let viewer = viewer(&event_loop, Scene::demo());
    event_loop.spawn_app(viewer);
    Ok(())
}
