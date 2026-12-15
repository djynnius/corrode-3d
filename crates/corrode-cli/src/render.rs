//! `corrode render`: a still picture of a scene.

use std::time::Instant;

use corrode_core::gltf_import;
use corrode_core::gpu::{self, Gpu};
use corrode_core::render::{RenderSettings, Renderer, ToneMapping};
use corrode_core::scene::{Scene, View};
use corrode_core::wgpu;
use serde::Serialize;

use crate::doctor::Adapter;
use crate::inspect::{self, Stats};
use crate::{RenderArgs, Report, ToneMappingArg};

#[derive(Serialize)]
struct CameraUsed {
    /// `scene` for a camera from the scene, `auto` for a view that was
    /// chosen to fit the whole scene.
    source: &'static str,
    index: Option<usize>,
    name: Option<String>,
    position: [f32; 3],
}

/// How long each step took, in seconds.
#[derive(Serialize)]
struct Seconds {
    load: f64,
    prepare: f64,
    render: f64,
    write: f64,
}

#[derive(Serialize)]
pub struct Rendered {
    output: String,
    width: u32,
    height: u32,
    camera: CameraUsed,
    adapter: Adapter,
    /// Samples taken per pixel to smooth edges.
    samples_per_pixel: u32,
    stats: Stats,
    seconds: Seconds,
    warnings: Vec<String>,
}

impl Report for Rendered {
    fn print_text(&self) {
        println!(
            "Wrote {} ({}x{}) in {:.2} s on {}.",
            self.output,
            self.width,
            self.height,
            self.seconds.load + self.seconds.prepare + self.seconds.render + self.seconds.write,
            self.adapter.name
        );
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
    }
}

/// Pick the camera asked for, or a sensible default.
fn choose_camera(
    scene: &Scene,
    wanted: Option<&str>,
    aspect: f32,
    warnings: &mut Vec<String>,
) -> Result<(View, CameraUsed), String> {
    let cameras = inspect::cameras(scene);
    let nodes = scene.camera_nodes();

    let chosen = match wanted {
        Some(wanted) => {
            let found = cameras
                .iter()
                .find(|camera| camera.name.as_deref() == Some(wanted))
                .or_else(|| {
                    let index: usize = wanted.parse().ok()?;
                    cameras.get(index)
                });
            match found {
                Some(camera) => Some(camera),
                None if cameras.is_empty() => {
                    return Err(format!(
                        "there is no camera \"{wanted}\": the scene has no cameras. \
                         Leave out --camera to frame the whole scene."
                    ));
                }
                None => {
                    let available: Vec<String> = cameras
                        .iter()
                        .map(|camera| match &camera.name {
                            Some(name) => format!("{} (\"{name}\")", camera.index),
                            None => camera.index.to_string(),
                        })
                        .collect();
                    return Err(format!(
                        "there is no camera \"{wanted}\". Available: {}.",
                        available.join(", ")
                    ));
                }
            }
        }
        None => cameras.first(),
    };

    if let Some(camera) = chosen {
        let view = scene
            .view_from(nodes[camera.index])
            .ok_or("the chosen camera could not be resolved")?;
        return Ok((
            view,
            CameraUsed {
                source: "scene",
                index: Some(camera.index),
                name: camera.name.clone(),
                position: view.position.to_array(),
            },
        ));
    }

    let view = scene
        .framing_view(aspect)
        .ok_or("the scene holds no cameras and no geometry, so there is nothing to render")?;
    warnings.push("the scene has no camera; the whole scene was framed automatically".into());
    Ok((
        view,
        CameraUsed {
            source: "auto",
            index: None,
            name: None,
            position: view.position.to_array(),
        },
    ))
}

pub fn run(args: &RenderArgs) -> Result<Rendered, String> {
    let started = Instant::now();
    let (mut scene, mut warnings) = match &args.input {
        Some(input) => {
            let imported = gltf_import::load(input).map_err(|error| error.to_string())?;
            (imported.scene, imported.warnings)
        }
        None => (Scene::demo(), Vec::new()),
    };
    if scene.add_default_light_if_unlit() {
        warnings.push("the scene has no lights; a default key light was added".into());
    }
    let load = started.elapsed().as_secs_f64();

    let aspect = args.width as f32 / args.height as f32;
    let (view, camera) = choose_camera(&scene, args.camera.as_deref(), aspect, &mut warnings)?;

    let started = Instant::now();
    let instance = gpu::instance(None);
    let gpu = pollster::block_on(Gpu::new(&instance, None)).map_err(|error| {
        format!("{error}. Run `corrode doctor` to see what this machine offers.")
    })?;
    let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let uploaded = renderer.upload(&scene);
    if uploaded.lights_dropped > 0 {
        warnings.push(format!(
            "the scene has more lights than the renderer supports; {} were left out",
            uploaded.lights_dropped
        ));
    }
    let prepare = started.elapsed().as_secs_f64();

    let settings = RenderSettings {
        exposure_stops: args.exposure,
        tone_mapping: match args.tone_mapping {
            ToneMappingArg::Neutral => ToneMapping::Neutral,
            ToneMappingArg::None => ToneMapping::None,
        },
        shadows: !args.no_shadows,
    };
    let started = Instant::now();
    let frame = renderer
        .render_frame(&uploaded, &view, &settings, args.width, args.height)
        .map_err(|error| error.to_string())?;
    let render = started.elapsed().as_secs_f64();

    let started = Instant::now();
    let png = frame.to_png().map_err(|error| error.to_string())?;
    std::fs::write(&args.output, png)
        .map_err(|error| format!("could not write {}: {error}", args.output.display()))?;
    let write = started.elapsed().as_secs_f64();

    Ok(Rendered {
        output: args.output.display().to_string(),
        width: frame.width,
        height: frame.height,
        camera,
        adapter: gpu.summary().into(),
        samples_per_pixel: renderer.sample_count(),
        stats: inspect::stats(&scene),
        seconds: Seconds {
            load,
            prepare,
            render,
            write,
        },
        warnings,
    })
}
