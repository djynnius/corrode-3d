//! The same API for JavaScript, with names in its style. Things in a scene
//! and materials are plain numbers, and what goes wrong is thrown as an
//! `Error`.

use js_sys::{Array, Object, Reflect};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use corrode_core::gpu::{self, Gpu};
use corrode_core::wgpu;

use crate::{
    AlphaMode, Encoding, Error, Exposure, ExposureSettings, Lut, Material, Node, Settings,
    ToneMapping,
};

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
/** Colours are linear red, green and blue, usually 0 to 1. */
export type Color = [number, number, number];
export type Point = [number, number, number];

export interface MaterialOptions {
    color?: Color;
    /** 0 to 1; less than 1 is see-through. */
    opacity?: number;
    /** 0 for most things, 1 for bare metal. */
    metallic?: number;
    /** 0 for a mirror, 1 for chalk. */
    roughness?: number;
    /** Light the surface gives off. */
    emissive?: Color;
    doubleSided?: boolean;
}

export interface Settings {
    /** Stops brighter or darker. */
    exposure?: number;
    toneMapping?: "aces" | "neutral" | "none";
    /** Camera log in place of a picture for a display. */
    encoding?: "display" | "acescct" | "logc3" | "logc4" | "slog3" | "log3g10";
    shadows?: boolean;
    /** Points across the lens, for depth of field. */
    lensSamples?: number;
    /** Expose as a camera would: all three, or none. */
    iso?: number;
    tStop?: number;
    shutterSeconds?: number;
}

export interface Shot {
    id: string;
    frames: number;
    start: number;
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "MaterialOptions")]
    pub type MaterialOptions;
    #[wasm_bindgen(typescript_type = "Settings")]
    pub type SettingsOptions;
    #[wasm_bindgen(typescript_type = "Shot[]")]
    pub type Shots;
    #[wasm_bindgen(typescript_type = "[Point, Point]")]
    pub type Box;
}

type Result<T> = std::result::Result<T, JsError>;

#[wasm_bindgen(start)]
fn start() {
    console_error_panic_hook::set_once();
}

fn field(object: &JsValue, name: &str) -> Option<JsValue> {
    let value = Reflect::get(object, &name.into()).ok()?;
    (!value.is_undefined() && !value.is_null()).then_some(value)
}

fn number(object: &JsValue, name: &str) -> Result<Option<f64>> {
    let Some(value) = field(object, name) else {
        return Ok(None);
    };
    let number = value.as_f64().filter(|number| number.is_finite());
    let number = number.ok_or_else(|| JsError::new(&format!("\"{name}\" should be a number")))?;
    Ok(Some(number))
}

fn color(object: &JsValue, name: &str) -> Result<Option<[f32; 3]>> {
    let Some(value) = field(object, name) else {
        return Ok(None);
    };
    let parts: Vec<f32> = Array::from(&value)
        .iter()
        .filter_map(|part| part.as_f64().map(|part| part as f32))
        .collect();
    let parts = <[f32; 3]>::try_from(parts);
    let parts = parts.map_err(|_| JsError::new(&format!("\"{name}\" should be three numbers")))?;
    Ok(Some(parts))
}

/// Refuse names that mean nothing, which are likely misspelt.
fn known(object: &JsValue, names: &[&str]) -> Result<()> {
    let Some(object) = object.dyn_ref::<Object>() else {
        return Ok(());
    };
    for key in Object::keys(object)
        .iter()
        .filter_map(|key| key.as_string())
    {
        if !names.contains(&key.as_str()) {
            let names = names.join(", ");
            return Err(JsError::new(&format!("\"{key}\" is not one of {names}")));
        }
    }
    Ok(())
}

fn material(options: &JsValue) -> Result<Material> {
    known(
        options,
        &[
            "color",
            "opacity",
            "metallic",
            "roughness",
            "emissive",
            "doubleSided",
        ],
    )?;
    let default = Material::default();
    let [r, g, b, _] = default.base_color;
    let [r, g, b] = color(options, "color")?.unwrap_or([r, g, b]);
    let opacity = number(options, "opacity")?.unwrap_or(1.0) as f32;
    let level = |name: &str, default: f32| -> Result<f32> {
        Ok(number(options, name)?.map_or(default, |value| value as f32))
    };
    Ok(Material {
        base_color: [r, g, b, opacity],
        alpha_mode: if opacity < 1.0 {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        metallic: level("metallic", default.metallic)?,
        roughness: level("roughness", default.roughness)?,
        emissive: color(options, "emissive")?.unwrap_or(default.emissive),
        double_sided: field(options, "doubleSided").is_some_and(|value| value.is_truthy()),
        ..default
    })
}

fn settings(options: &JsValue) -> Result<Settings> {
    known(
        options,
        &[
            "exposure",
            "toneMapping",
            "encoding",
            "shadows",
            "lensSamples",
            "iso",
            "tStop",
            "shutterSeconds",
        ],
    )?;
    let mut settings = Settings::default();
    if let Some(stops) = number(options, "exposure")? {
        settings.exposure_stops = stops as f32;
    }
    if let Some(name) = field(options, "toneMapping") {
        settings.tone_mapping = match name.as_string().as_deref() {
            Some("aces") => ToneMapping::Aces,
            Some("neutral") => ToneMapping::Neutral,
            Some("none") => ToneMapping::None,
            _ => return Err(JsError::new("toneMapping is aces, neutral or none")),
        };
    }
    if let Some(name) = field(options, "encoding") {
        let encoding = name.as_string().and_then(|name| Encoding::from_name(&name));
        settings.encoding = encoding.ok_or_else(|| {
            let names = Encoding::ALL.map(Encoding::name).join(", ");
            JsError::new(&format!("encoding is one of {names}"))
        })?;
    }
    if let Some(shadows) = field(options, "shadows") {
        settings.shadows = shadows.is_truthy();
    }
    if let Some(samples) = number(options, "lensSamples")? {
        settings.lens_samples = samples.clamp(1.0, 4096.0) as u32;
    }
    let camera = [
        number(options, "iso")?,
        number(options, "tStop")?,
        number(options, "shutterSeconds")?,
    ];
    settings.exposure = match camera {
        [Some(iso), Some(t_stop), Some(shutter_seconds)] => Exposure::Physical(ExposureSettings {
            iso,
            t_stop,
            shutter_seconds,
        }),
        [None, None, None] => Exposure::Relative,
        _ => {
            return Err(JsError::new(
                "exposing as a camera does needs iso, tStop and shutterSeconds together",
            ));
        }
    };
    Ok(settings)
}

/// Everything there is to look at.
#[wasm_bindgen]
pub struct Scene(crate::Scene);

#[wasm_bindgen]
impl Scene {
    /// An empty scene, softly lit from all around.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self(crate::Scene::new())
    }

    /// Two shapes on a floor, with a light and a camera.
    pub fn demo() -> Self {
        Self(crate::Scene::demo())
    }

    /// Read a .glb, .usdz or other self-contained glTF or USD file.
    pub fn read(bytes: &[u8]) -> Result<Scene> {
        Ok(Self(crate::Scene::read(bytes)?))
    }

    /// What was left out or assumed in reading files.
    #[wasm_bindgen(getter)]
    pub fn warnings(&self) -> Vec<String> {
        self.0.warnings().to_vec()
    }

    #[wasm_bindgen(js_name = addMaterial)]
    pub fn add_material(&mut self, options: MaterialOptions) -> Result<usize> {
        Ok(self.0.add_material(material(&options)?))
    }

    #[wasm_bindgen(js_name = setMaterial)]
    pub fn set_material(&mut self, index: usize, options: MaterialOptions) -> Result<()> {
        Ok(self.0.set_material(index, material(&options)?)?)
    }

    /// Add a box around its middle, by its sizes along X, Y and Z.
    #[wasm_bindgen(js_name = addBox)]
    pub fn add_box(
        &mut self,
        width: f32,
        height: f32,
        depth: f32,
        material: Option<usize>,
    ) -> usize {
        self.0.add_box(width, height, depth, material).0
    }

    #[wasm_bindgen(js_name = addSphere)]
    pub fn add_sphere(&mut self, radius: f32, material: Option<usize>) -> usize {
        self.0.add_sphere(radius, material).0
    }

    /// Add a flat floor, facing up.
    #[wasm_bindgen(js_name = addPlane)]
    pub fn add_plane(&mut self, width: f32, depth: f32, material: Option<usize>) -> usize {
        self.0.add_plane(width, depth, material).0
    }

    /// Add a shape of your own: three numbers to a point, and three points
    /// to a triangle, anticlockwise from the front. Normals and uvs may be
    /// left out.
    #[wasm_bindgen(js_name = addMesh)]
    pub fn add_mesh(
        &mut self,
        positions: &[f32],
        indices: &[u32],
        normals: Option<Vec<f32>>,
        uvs: Option<Vec<f32>>,
        material: Option<usize>,
    ) -> Result<usize> {
        let (normals, uvs) = (normals.unwrap_or_default(), uvs.unwrap_or_default());
        Ok(self
            .0
            .add_mesh(positions, indices, &normals, &uvs, material)?
            .0)
    }

    /// Add everything in a glTF or USD file, under one node.
    #[wasm_bindgen(js_name = addModel)]
    pub fn add_model(&mut self, bytes: &[u8]) -> Result<usize> {
        Ok(self.0.add_model(bytes)?.0)
    }

    /// Add another thing with the same shape as one there is.
    #[wasm_bindgen(js_name = addCopy)]
    pub fn add_copy(&mut self, node: usize) -> Result<usize> {
        Ok(self.0.add_copy(Node(node))?.0)
    }

    /// Add an empty node, for others to be put under and moved with.
    #[wasm_bindgen(js_name = addGroup)]
    pub fn add_group(&mut self) -> usize {
        self.0.add_group().0
    }

    /// Add light that comes from one way everywhere, in lux.
    #[wasm_bindgen(js_name = addSun)]
    pub fn add_sun(&mut self, r: f32, g: f32, b: f32, lux: f32) -> usize {
        self.0.add_sun([r, g, b], lux).0
    }

    /// Add a light that shines every way from a point, in candela.
    #[wasm_bindgen(js_name = addLamp)]
    pub fn add_lamp(&mut self, r: f32, g: f32, b: f32, candela: f32) -> usize {
        self.0.add_lamp([r, g, b], candela).0
    }

    /// Add a light that shines in a cone so many degrees across.
    #[wasm_bindgen(js_name = addSpot)]
    pub fn add_spot(&mut self, r: f32, g: f32, b: f32, candela: f32, cone_deg: f32) -> usize {
        self.0.add_spot([r, g, b], candela, cone_deg).0
    }

    /// Change the colour and strength of a light.
    #[wasm_bindgen(js_name = setLight)]
    pub fn set_light(&mut self, node: usize, r: f32, g: f32, b: f32, intensity: f32) -> Result<()> {
        Ok(self.0.set_light(Node(node), [r, g, b], intensity)?)
    }

    /// Set the soft light from above and below, and the colour behind
    /// everything.
    #[wasm_bindgen(js_name = setSurroundings)]
    pub fn set_surroundings(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "Color")] sky: JsValue,
        #[wasm_bindgen(unchecked_param_type = "Color")] ground: JsValue,
        #[wasm_bindgen(unchecked_param_type = "Color")] background: JsValue,
    ) -> Result<()> {
        let all = Object::new();
        let read = |name: &str, value: &JsValue| -> Result<[f32; 3]> {
            let _ = Reflect::set(&all, &name.into(), value);
            color(&all, name)?
                .ok_or_else(|| JsError::new(&format!("\"{name}\" should be three numbers")))
        };
        let (sky, ground) = (read("sky", &sky)?, read("ground", &ground)?);
        let background = read("background", &background)?;
        self.0.set_surroundings(sky, ground, background);
        Ok(())
    }

    /// Light the scene by a Radiance .hdr panorama.
    #[wasm_bindgen(js_name = setPanorama)]
    pub fn set_panorama(
        &mut self,
        hdr: &[u8],
        turn_deg: Option<f32>,
        strength: Option<f32>,
    ) -> Result<()> {
        let (turn, strength) = (turn_deg.unwrap_or(0.0), strength.unwrap_or(1.0));
        Ok(self.0.set_panorama(hdr, turn, strength)?)
    }

    /// Put a thing somewhere, relative to what it is under.
    #[wasm_bindgen(js_name = setPosition)]
    pub fn set_position(&mut self, node: usize, x: f32, y: f32, z: f32) -> Result<()> {
        Ok(self.0.set_position(Node(node), [x, y, z])?)
    }

    /// Turn a thing, by degrees about X, Y and Z.
    #[wasm_bindgen(js_name = setRotation)]
    pub fn set_rotation(&mut self, node: usize, x: f32, y: f32, z: f32) -> Result<()> {
        Ok(self.0.set_rotation(Node(node), [x, y, z])?)
    }

    #[wasm_bindgen(js_name = setScale)]
    pub fn set_scale(&mut self, node: usize, x: f32, y: f32, z: f32) -> Result<()> {
        Ok(self.0.set_scale(Node(node), [x, y, z])?)
    }

    /// Turn a thing so that its front, or the way it shines, is towards a
    /// place in the world.
    #[wasm_bindgen(js_name = lookAt)]
    pub fn look_at(&mut self, node: usize, x: f32, y: f32, z: f32) -> Result<()> {
        Ok(self.0.look_at(Node(node), [x, y, z])?)
    }

    /// Put a thing under another, to move with it, or under nothing.
    #[wasm_bindgen(js_name = setParent)]
    pub fn set_parent(&mut self, node: usize, parent: Option<usize>) -> Result<()> {
        Ok(self.0.set_parent(Node(node), parent.map(Node))?)
    }

    #[wasm_bindgen(js_name = setName)]
    pub fn set_name(&mut self, node: usize, name: &str) -> Result<()> {
        Ok(self.0.set_name(Node(node), name)?)
    }

    /// The first thing with a name.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.0.find(name).map(|node| node.0)
    }

    /// The names of the cameras that came with files.
    pub fn cameras(&self) -> Vec<String> {
        self.0.cameras()
    }

    /// One of the cameras that came with files, by its place in the list.
    pub fn camera(&self, index: usize) -> Option<Camera> {
        self.0.camera(index).map(Camera)
    }

    /// A camera that takes in the whole scene.
    #[wasm_bindgen(js_name = framingCamera)]
    pub fn framing_camera(&self, aspect: f32) -> Option<Camera> {
        self.0.framing_camera(aspect).map(Camera)
    }

    /// The smallest and largest corner of the box around everything.
    pub fn bounds(&self) -> Option<Box> {
        let corners = self
            .0
            .bounds()?
            .map(|corner| corner.map(JsValue::from).into_iter().collect::<Array>());
        Some(corners.iter().collect::<Array>().unchecked_into())
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

/// A camera: where it stands, what it looks at, and its lens.
#[wasm_bindgen]
pub struct Camera(crate::Camera);

#[wasm_bindgen]
impl Camera {
    /// A camera at a place looking at another, with a 35 mm lens on a
    /// full-frame sensor.
    #[wasm_bindgen(constructor)]
    pub fn new(x: f32, y: f32, z: f32, target_x: f32, target_y: f32, target_z: f32) -> Self {
        Self(crate::Camera::new(
            [x, y, z],
            [target_x, target_y, target_z],
        ))
    }

    /// Stand somewhere else and look at something else.
    pub fn aim(&mut self, x: f32, y: f32, z: f32, target_x: f32, target_y: f32, target_z: f32) {
        self.0.aim([x, y, z], [target_x, target_y, target_z]);
    }

    /// Change the lens, by its focal length in millimetres.
    #[wasm_bindgen(js_name = setLens)]
    pub fn set_lens(&mut self, focal_length_mm: f64) {
        self.0.set_lens(focal_length_mm);
    }

    /// Change the sensor, by its size in millimetres.
    #[wasm_bindgen(js_name = setSensor)]
    pub fn set_sensor(&mut self, width_mm: f64, height_mm: f64) {
        self.0.set_sensor(width_mm, height_mm);
    }

    /// Open the lens to an f-stop. With no distance, what is looked at is
    /// sharp.
    #[wasm_bindgen(js_name = setFocus)]
    pub fn set_focus(&mut self, f_stop: f64, distance_m: Option<f64>) {
        self.0.set_focus(f_stop, distance_m);
    }

    #[wasm_bindgen(getter)]
    pub fn position(&self) -> Vec<f32> {
        self.0.position().to_vec()
    }

    #[wasm_bindgen(getter)]
    pub fn target(&self) -> Vec<f32> {
        self.0.target().to_vec()
    }
}

/// The shots of a Corrode project, to be drawn at any frame.
#[wasm_bindgen]
pub struct Film(crate::Film);

#[wasm_bindgen]
impl Film {
    /// Read a project from its text.
    pub fn parse(text: &str) -> Result<Film> {
        Ok(Self(crate::Film::parse(text)?))
    }

    /// Read a project and every file it names from the web.
    pub async fn open(url: String) -> Result<Film> {
        let text = fetch(&url).await?;
        let text =
            String::from_utf8(text).map_err(|_| JsError::new(&format!("{url} is not text")))?;
        let mut film = Self::parse(&text)?;
        for name in film.0.files() {
            let bytes = fetch(&beside(&url, &name)).await?;
            film.0.add_file(&name, bytes)?;
        }
        Ok(film)
    }

    /// The files the project needs to be drawn, as it names them.
    pub fn files(&self) -> Vec<String> {
        self.0.files()
    }

    /// Hand over a file the project needs.
    #[wasm_bindgen(js_name = addFile)]
    pub fn add_file(&mut self, name: &str, bytes: Vec<u8>) -> Result<()> {
        Ok(self.0.add_file(name, bytes)?)
    }

    #[wasm_bindgen(getter)]
    pub fn name(&self) -> String {
        self.0.name().to_owned()
    }

    #[wasm_bindgen(getter, js_name = frameRate)]
    pub fn frame_rate(&self) -> f64 {
        self.0.frame_rate()
    }

    /// How many times as wide as high its pictures are.
    #[wasm_bindgen(getter)]
    pub fn aspect(&self) -> f64 {
        self.0.aspect()
    }

    pub fn shots(&self) -> Shots {
        let shots = self.0.shots().into_iter().map(|shot| {
            let object = Object::new();
            for (name, value) in [
                ("id", JsValue::from(shot.id)),
                ("frames", shot.frames.into()),
                ("start", (shot.start as f64).into()),
            ] {
                let _ = Reflect::set(&object, &name.into(), &value);
            }
            object
        });
        shots.collect::<Array>().unchecked_into()
    }
}

/// The address of a file beside another.
fn beside(url: &str, name: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    match path.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{name}"),
        None => name.to_owned(),
    }
}

#[wasm_bindgen(inline_js = "export async function corrode_fetch(url) {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`could not load ${url}: status ${response.status}`);
    return new Uint8Array(await response.arrayBuffer());
}")]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn corrode_fetch(url: &str) -> std::result::Result<JsValue, JsValue>;
}

async fn fetch(url: &str) -> Result<Vec<u8>> {
    let bytes = corrode_fetch(url).await.map_err(|error| {
        let message = field(&error, "message").and_then(|message| message.as_string());
        JsError::new(&message.unwrap_or_else(|| format!("could not load {url}")))
    })?;
    Ok(js_sys::Uint8Array::new(&bytes).to_vec())
}

/// Draws scenes on a canvas. Opening one takes a moment; keep it.
#[wasm_bindgen]
pub struct Renderer {
    renderer: crate::Renderer,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    canvas: HtmlCanvasElement,
}

#[wasm_bindgen]
impl Renderer {
    /// Open a renderer on a canvas. The browser must have WebGPU.
    pub async fn open(canvas: HtmlCanvasElement) -> Result<Renderer> {
        let instance = gpu::instance(None);
        let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))?;
        let gpu = Gpu::new(&instance, Some(&surface)).await?;
        let config = surface
            .get_default_config(&gpu.adapter, canvas.width().max(1), canvas.height().max(1))
            .ok_or_else(|| JsError::new("this browser cannot draw on the canvas"))?;
        surface.configure(&gpu.device, &config);
        Ok(Self {
            renderer: crate::Renderer::on(gpu, config.format),
            surface,
            config,
            canvas,
        })
    }

    /// Put pictures of scenes through a show LUT, the text of a .cube
    /// file, or through none. Films bring their own.
    #[wasm_bindgen(js_name = setLut)]
    pub fn set_lut(&mut self, cube: Option<String>) -> Result<()> {
        let lut = cube.map(|text| Lut::parse(&text).map_err(Error));
        self.renderer.set_lut(lut.transpose()?);
        Ok(())
    }

    /// Draw a scene with the preview renderer, which is quick. The picture
    /// is as large as the canvas's `width` and `height`.
    pub fn draw(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        options: Option<SettingsOptions>,
    ) -> Result<()> {
        let settings = settings(&options.into())?;
        let Some((frame, target)) = self.begin()? else {
            return Ok(());
        };
        let (width, height) = (self.config.width, self.config.height);
        self.renderer
            .draw(&scene.0, &camera.0, &settings, &target, width, height);
        self.renderer.gpu.queue.present(frame);
        Ok(())
    }

    /// Add samples to a picture by the reference renderer and show it.
    /// Call it once a frame with the same things and the picture gets
    /// cleaner; change something and it starts again. Returns how many
    /// samples the picture has.
    pub fn refine(
        &mut self,
        scene: &Scene,
        camera: &Camera,
        samples: Option<u32>,
        options: Option<SettingsOptions>,
    ) -> Result<u32> {
        let settings = settings(&options.into())?;
        let Some((frame, target)) = self.begin()? else {
            return Ok(0);
        };
        let size = (self.config.width, self.config.height);
        let view = camera.0.view(f64::from(size.0) / f64::from(size.1));
        self.renderer.use_lut(None);
        let scene = (scene.0.raw(), scene.0.stamp());
        let count = self
            .renderer
            .refine(scene, &view, samples.unwrap_or(1), size)?;
        self.renderer.develop_to(&settings, &target);
        self.renderer.gpu.queue.present(frame);
        Ok(count)
    }

    /// Draw a frame of a shot with the preview renderer. Give the canvas
    /// the film's `aspect`, or the picture is stretched.
    #[wasm_bindgen(js_name = drawShot)]
    pub fn draw_shot(&mut self, film: &mut Film, shot: &str, frame_number: f64) -> Result<()> {
        // Nothing is shown if the shot cannot be.
        film.0.pose(shot, frame_number)?;
        let Some((frame, target)) = self.begin()? else {
            return Ok(());
        };
        self.renderer.use_lut(Some(film.0.lut()));
        let posed = film.0.pose(shot, frame_number)?;
        let size = (self.config.width, self.config.height);
        let scene = (posed.scene, posed.stamp);
        self.renderer
            .draw_to(scene, &posed.view, &posed.settings, &target, size);
        self.renderer.gpu.queue.present(frame);
        Ok(())
    }

    /// As `refine`, for a frame of a shot.
    #[wasm_bindgen(js_name = refineShot)]
    pub fn refine_shot(
        &mut self,
        film: &mut Film,
        shot: &str,
        frame_number: f64,
        samples: Option<u32>,
    ) -> Result<u32> {
        film.0.pose(shot, frame_number)?;
        let Some((frame, target)) = self.begin()? else {
            return Ok(0);
        };
        self.renderer.use_lut(Some(film.0.lut()));
        let posed = film.0.pose(shot, frame_number)?;
        let size = (self.config.width, self.config.height);
        let scene = (posed.scene, posed.stamp);
        let count = self
            .renderer
            .refine(scene, &posed.view, samples.unwrap_or(1), size)?;
        self.renderer.develop_to(&posed.settings, &target);
        self.renderer.gpu.queue.present(frame);
        Ok(count)
    }
}

impl Renderer {
    /// The canvas's next picture, at the size the canvas now is. `None`
    /// when the browser has none to give, as for a page out of sight.
    fn begin(&mut self) -> Result<Option<(wgpu::SurfaceTexture, wgpu::TextureView)>> {
        use wgpu::CurrentSurfaceTexture as Current;
        let size = (self.canvas.width().max(1), self.canvas.height().max(1));
        if size != (self.config.width, self.config.height) {
            (self.config.width, self.config.height) = size;
            self.surface
                .configure(&self.renderer.gpu.device, &self.config);
        }
        match self.surface.get_current_texture() {
            Current::Success(frame) | Current::Suboptimal(frame) => {
                let view = frame.texture.create_view(&Default::default());
                Ok(Some((frame, view)))
            }
            Current::Outdated | Current::Lost => {
                self.surface
                    .configure(&self.renderer.gpu.device, &self.config);
                Ok(None)
            }
            Current::Timeout | Current::Occluded => Ok(None),
            Current::Validation => Err(JsError::new("the canvas refused a picture")),
        }
    }
}
