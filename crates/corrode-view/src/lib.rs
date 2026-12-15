//! Viewer and player for Corrode 3D.
//!
//! One code path serves desktop, Android and the browser. It plays a
//! project shot by shot through each shot's camera, with a timeline to
//! move along, a camera to look around the set with, and each shot's
//! reference to lay over the picture. A single glTF scene can be looked
//! at the same way.
//!
//! Keys: space plays and stops; left and right step a frame; up and down
//! (or page up and page down) step a shot; home and end go to the ends;
//! C leaves or returns to the shot's camera; O lays the reference over
//! the picture and `[` and `]` change how strongly; R switches between
//! the preview and the reference renderer; H hides the bars. Dragging in
//! the picture looks around, dragging with the right button or two
//! fingers slides, and the wheel or a pinch comes closer.

pub mod hud;
pub mod player;
pub mod screen;

use std::sync::Arc;

use corrode_core::gpu::{self, Gpu};
use corrode_core::wgpu;
use corrode_film::project::{EXAMPLE, Project};
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::hud::{Hit, Layout};
use crate::player::{Action, Files, Player};
use crate::screen::Screen;

/// The small film that comes with Corrode, for when nothing is opened.
pub fn example() -> Player {
    let project = Project::from_json(EXAMPLE).expect("the example project is sound");
    Player::film(project, Files::Held(Default::default()))
}

/// Open a project (`.json`) or a scene (`.gltf` or `.glb`) from a file.
#[cfg(not(target_arch = "wasm32"))]
pub fn open(path: &std::path::Path) -> Result<Player, String> {
    let is_project = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
    if is_project {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let project = Project::from_json(&text).map_err(|problems| {
            format!(
                "{} is not a sound project:\n- {}",
                path.display(),
                problems.join("\n- ")
            )
        })?;
        let folder = match path.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder.to_owned(),
            _ => ".".into(),
        };
        Ok(Player::film(project, Files::Folder(folder)))
    } else {
        let imported = corrode_core::gltf_import::load(path).map_err(|error| error.to_string())?;
        for warning in &imported.warnings {
            log::warn!("{warning}");
        }
        Ok(Player::scene(imported.scene))
    }
}

/// A window together with everything needed to draw into it.
pub struct Canvas {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    screen: Screen,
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
        let screen = Screen::new(&gpu, config.format);
        Ok(Self {
            window,
            surface,
            config,
            gpu,
            screen,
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

    fn layout(&self, player: &Player) -> Layout {
        Layout::new(
            self.config.width,
            self.config.height,
            player.aspect(),
            player.total() > 1,
            player.hud,
        )
    }

    /// Draw the player's frame. Returns whether to draw again straight
    /// away.
    fn draw(&mut self, player: &mut Player) -> bool {
        use wgpu::CurrentSurfaceTexture as Current;
        let frame = match self.surface.get_current_texture() {
            Current::Success(frame) | Current::Suboptimal(frame) => frame,
            Current::Outdated | Current::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                return true;
            }
            Current::Timeout | Current::Occluded => return false,
            Current::Validation => {
                log::error!("the drawing surface rejected a frame");
                return false;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let again = self.screen.draw(
            &self.gpu,
            player,
            &view,
            self.config.width,
            self.config.height,
        );
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        again
    }
}

/// Sent to the event loop when the canvas has finished opening.
pub struct Opened(Result<Canvas, String>);

/// What a held press is doing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    /// Moving along the timeline.
    Scrub,
    /// Looking around.
    Turn,
    /// Sliding the view sideways.
    Slide,
}

struct Viewer {
    instance: wgpu::Instance,
    player: Player,
    // Only the browser build opens the canvas in the background and needs to
    // send the result back.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    proxy: EventLoopProxy<Opened>,
    canvas: Option<Canvas>,
    started: Instant,
    /// Where the pointer, or the one finger down, is.
    pointer: (f64, f64),
    drag: Option<Drag>,
    /// Fingers on the screen, by their numbers.
    fingers: Vec<(u64, (f64, f64))>,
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
                // A page has no terminal to read that in.
                #[cfg(target_arch = "wasm32")]
                web::say(&format!("Corrode View could not start: {error}"));
                event_loop.exit();
            }
        }
    }

    fn press(&mut self, (x, y): (f64, f64), slide: bool) {
        let Some(canvas) = &self.canvas else {
            return;
        };
        self.pointer = (x, y);
        match canvas.layout(&self.player).hit(x, y, self.player.total()) {
            Hit::Button(action) => self.player.act(action),
            Hit::Timeline(frame) => {
                self.player.seek(frame);
                self.drag = Some(Drag::Scrub);
            }
            Hit::Picture => self.drag = Some(if slide { Drag::Slide } else { Drag::Turn }),
            Hit::Nothing => {}
        }
    }

    fn moved(&mut self, (x, y): (f64, f64)) {
        let (from_x, from_y) = std::mem::replace(&mut self.pointer, (x, y));
        let (Some(canvas), Some(drag)) = (&self.canvas, self.drag) else {
            return;
        };
        let layout = canvas.layout(&self.player);
        let height = f64::from(layout.picture.height.max(1));
        let (right, down) = (
            ((x - from_x) / height) as f32,
            ((y - from_y) / height) as f32,
        );
        match drag {
            Drag::Scrub => self.player.seek(layout.frame_at(x, self.player.total())),
            Drag::Turn => {
                if let Some(orbit) = self.player.orbit() {
                    orbit.turn(right, down);
                }
            }
            Drag::Slide => {
                if let Some(orbit) = self.player.orbit() {
                    orbit.slide(right, down);
                }
            }
        }
    }

    fn zoom(&mut self, factor: f32) {
        if let Some(orbit) = self.player.orbit() {
            orbit.zoom(factor);
        }
    }

    fn touch(&mut self, touch: Touch) {
        let at = (touch.location.x, touch.location.y);
        match touch.phase {
            TouchPhase::Started => {
                self.fingers.push((touch.id, at));
                if self.fingers.len() == 1 {
                    self.press(at, false);
                } else {
                    // A second finger turns the press into a pinch.
                    self.drag = None;
                }
            }
            TouchPhase::Moved => {
                let Some(index) = self.fingers.iter().position(|(id, _)| *id == touch.id) else {
                    return;
                };
                if self.fingers.len() == 1 {
                    self.fingers[0].1 = at;
                    self.moved(at);
                } else if index < 2 {
                    let spread = |fingers: &[(u64, (f64, f64))]| {
                        let ((ax, ay), (bx, by)) = (fingers[0].1, fingers[1].1);
                        (
                            (ax - bx).hypot(ay - by).max(1.0),
                            ((ax + bx) / 2.0, (ay + by) / 2.0),
                        )
                    };
                    let (before, was_at) = spread(&self.fingers);
                    self.fingers[index].1 = at;
                    let (after, now_at) = spread(&self.fingers);
                    self.zoom((before / after) as f32);
                    // Two fingers moving together slide the view.
                    let on_picture = self.canvas.as_ref().is_some_and(|canvas| {
                        canvas
                            .layout(&self.player)
                            .picture
                            .contains(now_at.0, now_at.1)
                    });
                    if on_picture {
                        self.pointer = was_at;
                        self.drag = Some(Drag::Slide);
                        self.moved(now_at);
                        self.drag = None;
                    }
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.fingers.retain(|(id, _)| *id != touch.id);
                self.drag = None;
                if let [(_, left)] = self.fingers[..] {
                    self.pointer = left;
                }
            }
        }
    }

    fn key(&mut self, key: &Key, repeat: bool) {
        let action = match key {
            Key::Named(NamedKey::ArrowLeft) => Action::StepBack,
            Key::Named(NamedKey::ArrowRight) => Action::StepForward,
            Key::Named(NamedKey::ArrowUp | NamedKey::PageUp) => Action::PreviousShot,
            Key::Named(NamedKey::ArrowDown | NamedKey::PageDown) => Action::NextShot,
            Key::Character(key) if key.as_str() == "]" => Action::OverlayMore,
            Key::Character(key) if key.as_str() == "[" => Action::OverlayLess,
            // The rest act once however long they are held.
            _ if repeat => return,
            Key::Named(NamedKey::Space) => Action::PlayPause,
            Key::Named(NamedKey::Home) => Action::First,
            Key::Named(NamedKey::End) => Action::Last,
            Key::Character(key) => match key.to_ascii_lowercase().as_str() {
                " " => Action::PlayPause,
                "c" => Action::Camera,
                "o" => Action::Overlay,
                "r" => Action::Renderer,
                "h" => Action::Hud,
                _ => return,
            },
            _ => return,
        };
        self.player.act(action);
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
        self.fingers.clear();
        self.drag = None;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
                return;
            }
            WindowEvent::Resized(size) => {
                if let Some(canvas) = &mut self.canvas {
                    canvas.resize(size);
                }
                return;
            }
            WindowEvent::RedrawRequested => {
                let now = self.started.elapsed().as_secs_f64();
                self.player.tick(now);
                if let Some(canvas) = &mut self.canvas {
                    let again = canvas.draw(&mut self.player);
                    if again || self.player.is_playing() {
                        canvas.window.request_redraw();
                    }
                }
                return;
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key, event.repeat);
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.drag.is_none() {
                    self.pointer = (position.x, position.y);
                    return;
                }
                self.moved((position.x, position.y));
            }
            WindowEvent::MouseInput { state, button, .. } => match (state, button) {
                (ElementState::Pressed, MouseButton::Left) => self.press(self.pointer, false),
                (ElementState::Pressed, MouseButton::Right | MouseButton::Middle) => {
                    self.press(self.pointer, true);
                }
                (ElementState::Released, _) => self.drag = None,
                _ => return,
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => lines,
                    MouseScrollDelta::PixelDelta(pixels) => pixels.y as f32 / 60.0,
                };
                self.zoom(0.9_f32.powf(notches));
            }
            WindowEvent::Touch(touch) => self.touch(touch),
            _ => return,
        }
        // Whatever was done, show it.
        if let Some(canvas) = &self.canvas {
            canvas.window.request_redraw();
        }
    }
}

fn viewer(event_loop: &EventLoop<Opened>, player: Player) -> Viewer {
    Viewer {
        player,
        instance: gpu::instance(Some(Box::new(event_loop.owned_display_handle()))),
        proxy: event_loop.create_proxy(),
        canvas: None,
        started: Instant::now(),
        pointer: (0.0, 0.0),
        drag: None,
        fingers: Vec::new(),
    }
}

/// Open a window showing `player` and run until it is closed.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn run(player: Player) -> Result<(), winit::error::EventLoopError> {
    let event_loop = EventLoop::with_user_event().build()?;
    let mut viewer = viewer(&event_loop, player);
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
    // A project put in the app's own files folder is the one shown:
    // Android/data/dev.corrode.view/files/project.json, with its models
    // and references beside it. Otherwise the example film.
    let own = app
        .external_data_path()
        .map(|folder| folder.join("project.json"))
        .filter(|path| path.is_file());
    let player = match own {
        Some(path) => open(&path).unwrap_or_else(|error| {
            log::error!("{error}");
            example()
        }),
        None => example(),
    };
    let event_loop = match EventLoop::with_user_event().with_android_app(app).build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            log::error!("could not start the event loop: {error}");
            return;
        }
    };
    let mut viewer = viewer(&event_loop, player);
    if let Err(error) = event_loop.run_app(&mut viewer) {
        log::error!("the viewer stopped: {error}");
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    //! Opening what the page's address asks for.

    use std::collections::HashMap;

    use corrode_film::project::Project;
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    use crate::player::{Files, Player};

    async fn fetch(url: &str) -> Result<Vec<u8>, String> {
        let failed = |_| format!("could not load {url}");
        let window = web_sys::window().ok_or("there is no window")?;
        let response: web_sys::Response = JsFuture::from(window.fetch_with_str(url))
            .await
            .map_err(failed)?
            .dyn_into()
            .map_err(failed)?;
        if !response.ok() {
            return Err(format!(
                "could not load {url}: status {}",
                response.status()
            ));
        }
        let buffer = JsFuture::from(response.array_buffer().map_err(failed)?)
            .await
            .map_err(failed)?;
        Ok(js_sys::Uint8Array::new(&buffer).to_vec())
    }

    /// The value of `name` in the page's address, as in `?name=value`.
    fn asked_for(search: &str, name: &str) -> Option<String> {
        search
            .trim_start_matches('?')
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
            .and_then(|value| js_sys::decode_uri_component(value).ok())
            .map(String::from)
    }

    fn is_picture(name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        [".png", ".jpg", ".jpeg"]
            .iter()
            .any(|end| name.ends_with(end))
    }

    /// `?project=film.json` plays a project and `?scene=set.glb` shows a
    /// scene, from addresses relative to the page. With neither, `None`.
    pub async fn load() -> Result<Option<Player>, String> {
        let location = web_sys::window().ok_or("there is no window")?.location();
        let search = location.search().unwrap_or_default();
        let page = location.href().unwrap_or_default();
        let absolute = |name: &str, base: &str| {
            web_sys::Url::new_with_base(name, base)
                .map(|url| url.href())
                .map_err(|_| format!("{name} is not an address"))
        };
        if let Some(scene) = asked_for(&search, "scene") {
            let bytes = fetch(&absolute(&scene, &page)?).await?;
            let imported = corrode_core::gltf_import::load_slice(&bytes)
                .map_err(|error| format!("{scene}: {error}"))?;
            return Ok(Some(Player::scene(imported.scene)));
        }
        let Some(asked) = asked_for(&search, "project") else {
            return Ok(None);
        };
        let address = absolute(&asked, &page)?;
        let text = String::from_utf8(fetch(&address).await?)
            .map_err(|_| format!("{asked} is not text"))?;
        let project = Project::from_json(&text).map_err(|problems| {
            format!("{asked} is not a sound project: {}", problems.join("; "))
        })?;

        // Everything the project names is fetched now, from beside it:
        // there is no reading files later on.
        let mut names: Vec<&str> = Vec::new();
        for set in project.sets.values() {
            names.extend(
                set.objects
                    .iter()
                    .filter_map(|object| object.file.as_deref()),
            );
            names.extend(set.lights.iter().filter_map(|light| light.ies.as_deref()));
            names.extend(
                set.surroundings
                    .hdri
                    .as_ref()
                    .map(|hdri| hdri.file.as_str()),
            );
        }
        names.extend(project.look.as_ref().and_then(|look| look.lut.as_deref()));
        let mut pictures: Vec<&str> = project.references.iter().map(|r| r.file.as_str()).collect();
        for entry in project.shots() {
            pictures.extend(entry.scene.references.iter().map(|r| r.file.as_str()));
            pictures.extend(entry.shot.references.iter().map(|r| r.file.as_str()));
        }
        names.extend(pictures.into_iter().filter(|name| is_picture(name)));
        names.sort_unstable();
        names.dedup();
        let mut held = HashMap::new();
        for name in names {
            match fetch(&absolute(name, &address)?).await {
                Ok(bytes) => {
                    held.insert(name.to_owned(), bytes);
                }
                // Carry on without: the shot that needs it says so.
                Err(error) => log::warn!("{error}"),
            }
        }
        Ok(Some(Player::film(project, Files::Held(held))))
    }

    /// Put words on the page in place of the viewer.
    pub fn say(text: &str) {
        let message = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.get_element_by_id("message"));
        if let Some(message) = message {
            message.set_text_content(Some(text));
            let _ = message.remove_attribute("hidden");
        }
    }
}

/// Entry point called by the browser when the module loads.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    use winit::platform::web::EventLoopExtWebSys;

    console_error_panic_hook::set_once();
    wasm_bindgen_futures::spawn_local(async {
        let player = match web::load().await {
            Ok(Some(player)) => player,
            Ok(None) => example(),
            Err(error) => return web::say(&error),
        };
        match EventLoop::with_user_event().build() {
            Ok(event_loop) => {
                let viewer = viewer(&event_loop, player);
                event_loop.spawn_app(viewer);
            }
            Err(error) => web::say(&error.to_string()),
        }
    });
}
