//! Viewer for Corrode 3D.
//!
//! One code path serves desktop, Android and the browser. For now it opens a
//! window and fills it with a single colour, which proves the whole stack on
//! every platform before the renderers arrive.

use std::sync::Arc;

use corrode_core::gpu::{self, Gpu};
use corrode_core::wgpu;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

/// Background colour, linear RGBA.
const BACKGROUND: [f64; 4] = [0.012, 0.014, 0.020, 1.0];

/// A window together with everything needed to draw into it.
struct Canvas {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
}

impl Canvas {
    async fn open(instance: wgpu::Instance, window: Arc<Window>) -> Result<Self, String> {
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
        Ok(Self {
            window,
            surface,
            config,
            gpu,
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

    fn draw(&mut self) {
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
        self.gpu.clear(&view, BACKGROUND);
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
    }
}

/// Sent to the event loop when the canvas has finished opening.
pub struct Opened(Result<Canvas, String>);

struct Viewer {
    instance: wgpu::Instance,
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
        let opening = Canvas::open(self.instance.clone(), window);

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
                    canvas.draw();
                }
            }
            _ => {}
        }
    }
}

fn viewer(event_loop: &EventLoop<Opened>) -> Viewer {
    Viewer {
        instance: gpu::instance(Some(Box::new(event_loop.owned_display_handle()))),
        proxy: event_loop.create_proxy(),
        canvas: None,
    }
}

/// Open the viewer window and run until it is closed.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn run() -> Result<(), winit::error::EventLoopError> {
    let _ = env_logger::builder()
        .filter_level(log::LevelFilter::Info)
        .parse_default_env()
        .try_init();
    let event_loop = EventLoop::with_user_event().build()?;
    let mut viewer = viewer(&event_loop);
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
    let mut viewer = viewer(&event_loop);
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
    let viewer = viewer(&event_loop);
    event_loop.spawn_app(viewer);
    Ok(())
}
