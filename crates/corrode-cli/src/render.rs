//! `corrode render`: a still picture of a scene.

use std::time::Instant;

use corrode_core::camera::{ExposureSettings, Filmback, Focus, shutter_seconds};
use corrode_core::color::Display;
use corrode_core::gpu::{self, Gpu};
use corrode_core::import;
use corrode_core::render::{Exposure, PICTURE_FORMAT, RenderSettings, Renderer, ToneMapping};
use corrode_core::scene::{Projection, Scene, View};
use serde::Serialize;

use crate::doctor::Adapter;
use crate::inspect::{self, Stats};
use crate::reference::{self, ReferenceUsed};
use crate::{DisplayArg, RenderArgs, Report, ToneMappingArg};

#[derive(Serialize)]
struct CameraUsed {
    /// `scene` for a camera from the scene, `auto` for a view that was
    /// chosen to fit the whole scene.
    source: &'static str,
    index: Option<usize>,
    name: Option<String>,
    position: [f32; 3],
    /// The lens, for cameras that have one (not orthographic views).
    lens: Option<Lens>,
    /// What is in focus. Absent when everything is sharp.
    focus: Option<FocusUsed>,
}

#[derive(Serialize)]
struct Lens {
    filmback_mm: [f64; 2],
    /// The part of the filmback the picture uses, after cropping to its
    /// shape.
    picture_area_mm: [f64; 2],
    focal_length_mm: f64,
    horizontal_fov_degrees: f64,
    vertical_fov_degrees: f64,
}

#[derive(Serialize)]
struct FocusUsed {
    distance_m: f64,
    /// The object focused on, if one was named.
    on: Option<String>,
    f_stop: f64,
    /// The blur that still counts as sharp: the filmback's diagonal / 1500.
    circle_of_confusion_mm: f64,
    hyperfocal_m: f64,
    /// Nearest distance that is acceptably sharp.
    near_m: f64,
    /// Farthest distance that is acceptably sharp; null means infinity.
    far_m: Option<f64>,
    lens_samples: u32,
}

#[derive(Serialize)]
struct ExposureUsed {
    /// `physical` when set from the stop, shutter and ISO; `relative` when
    /// scene values are used as they are.
    mode: &'static str,
    t_stop: Option<f64>,
    shutter_seconds: Option<f64>,
    iso: Option<f64>,
    /// Exposure value at ISO 100.
    ev100: Option<f64>,
    /// Extra adjustment in stops.
    compensation_stops: f32,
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
    exposure: ExposureUsed,
    tone_mapping: &'static str,
    display: &'static str,
    adapter: Adapter,
    /// `preview` or `reference`.
    renderer: &'static str,
    /// What the reference renderer did, when it made the picture.
    reference: Option<ReferenceUsed>,
    /// Samples taken per pixel to smooth edges by the preview renderer.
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

    fn pictures(&self) -> Vec<std::path::PathBuf> {
        let path = std::path::PathBuf::from(&self.output);
        if reference::is_exr(&path) {
            Vec::new()
        } else {
            vec![path]
        }
    }
}

/// Pick the camera asked for, or a sensible default.
fn choose_camera(
    scene: &Scene,
    wanted: Option<&str>,
    aspect: f32,
    // Field of view to frame the scene with when it has no camera.
    auto_yfov: Option<f32>,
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
                lens: None,
                focus: None,
            },
        ));
    }

    let framed = match auto_yfov {
        Some(yfov) => scene.framing_view_with(aspect, yfov),
        None => scene.framing_view(aspect),
    };
    let view = framed
        .ok_or("the scene holds no cameras and no geometry, so there is nothing to render")?;
    warnings.push("the scene has no camera; the whole scene was framed automatically".into());
    Ok((
        view,
        CameraUsed {
            source: "auto",
            index: None,
            name: None,
            position: view.position.to_array(),
            lens: None,
            focus: None,
        },
    ))
}

/// How far in front of the camera the named object is, measured along the
/// direction the camera looks, which is how focus distance is measured.
fn distance_to(scene: &Scene, view: &View, name: &str) -> Result<f64, String> {
    let world = scene.world_matrices();
    let index = scene
        .nodes
        .iter()
        .position(|node| node.name.as_deref() == Some(name))
        .ok_or_else(|| {
            let mut names: Vec<&str> = scene
                .nodes
                .iter()
                .filter_map(|node| node.name.as_deref())
                .collect();
            names.truncate(20);
            if names.is_empty() {
                format!("there is nothing named \"{name}\" to focus on: nothing in the scene has a name. Use --focus-distance.")
            } else {
                format!(
                    "there is nothing named \"{name}\" to focus on. Names in the scene include: {}.",
                    names.join(", ")
                )
            }
        })?;
    let position = world[index].w_axis.truncate();
    let forward = view.rotation * -corrode_core::glam::Vec3::Z;
    let distance = f64::from((position - view.position).dot(forward));
    if distance <= 0.0 {
        return Err(format!(
            "\"{name}\" is behind the camera, so it cannot be focused on"
        ));
    }
    Ok(distance)
}

/// Apply the lens and focus asked for to the view, and describe them.
fn set_up_lens(
    args: &RenderArgs,
    scene: &Scene,
    filmback: Filmback,
    view: &mut View,
    warnings: &mut Vec<String>,
) -> Result<(Option<Lens>, Option<FocusUsed>), String> {
    let aspect = f64::from(args.width) / f64::from(args.height);
    let Projection::Perspective { yfov, .. } = &mut view.projection else {
        if args.focal_length.is_some() || args.focus_distance.is_some() || args.focus_on.is_some() {
            return Err("the camera is orthographic, which has no lens: leave out the focal length and focus".into());
        }
        return Ok((None, None));
    };
    if let Some(focal_length) = args.focal_length {
        *yfov = filmback.picture_vertical_fov(focal_length, aspect) as f32;
    }
    let focal_length_mm = args
        .focal_length
        .unwrap_or_else(|| filmback.focal_length_for(f64::from(*yfov), aspect));
    let area = filmback.framed(aspect);
    let lens = Lens {
        filmback_mm: [filmback.width_mm, filmback.height_mm],
        picture_area_mm: [area.width_mm, area.height_mm],
        focal_length_mm,
        horizontal_fov_degrees: area.horizontal_fov_deg(focal_length_mm),
        vertical_fov_degrees: area.vertical_fov_deg(focal_length_mm),
    };

    let distance = match (&args.focus_on, args.focus_distance) {
        (Some(name), _) => Some(distance_to(scene, view, name)?),
        (None, distance) => distance,
    };
    let stop = args.f_stop.or(args.t_stop);
    let focus = match (distance, stop) {
        (Some(distance_m), Some(f_stop)) => {
            if distance_m <= focal_length_mm / 1000.0 {
                return Err(format!(
                    "a {focal_length_mm:.0} mm lens cannot focus as close as {distance_m} m"
                ));
            }
            let focus = Focus {
                focal_length_mm,
                f_stop,
                distance_m,
            };
            view.lens = Some(focus.thin_lens());
            let circle = filmback.circle_of_confusion_mm();
            let (near_m, far_m) = focus.limits_m(circle);
            Some(FocusUsed {
                distance_m,
                on: args.focus_on.clone(),
                f_stop,
                circle_of_confusion_mm: circle,
                hyperfocal_m: focus.hyperfocal_m(circle),
                near_m,
                far_m,
                lens_samples: args.dof_samples,
            })
        }
        (Some(_), None) => {
            warnings.push(
                "a focus was given without --f-stop or --t-stop, so everything is sharp".into(),
            );
            None
        }
        (None, Some(_)) if args.f_stop.is_some() => {
            warnings.push(
                "--f-stop was given without --focus-distance or --focus-on, so everything is sharp"
                    .into(),
            );
            None
        }
        _ => None,
    };
    Ok((Some(lens), focus))
}

pub fn run(args: &RenderArgs) -> Result<Rendered, String> {
    let use_reference = reference::wanted(&args.reference, &args.output)?;
    let started = Instant::now();
    let (mut scene, mut warnings) = match &args.input {
        Some(input) => {
            let imported = import::load(input).map_err(|error| error.to_string())?;
            (imported.scene, imported.warnings)
        }
        None => (Scene::demo(), Vec::new()),
    };
    if let Some(file) = &args.hdri {
        let bytes = std::fs::read(file)
            .map_err(|error| format!("could not read the panorama {}: {error}", file.display()))?;
        let mut map = corrode_core::sky::SkyMap::from_hdr(&bytes)
            .map_err(|problem| format!("the panorama {}: {problem}", file.display()))?;
        if !(args.hdri_strength > 0.0 && args.hdri_strength.is_finite()) {
            return Err("--hdri-strength must be greater than 0".into());
        }
        map.turn = args.hdri_turn.to_radians();
        map.strength = args.hdri_strength;
        scene.sky_map = Some(map);
    } else if scene.sky_map.is_none() && scene.add_default_light_if_unlit() {
        // A panorama is light enough on its own.
        warnings.push("the scene has no lights; a default key light was added".into());
    }
    let load = started.elapsed().as_secs_f64();

    let filmback = corrode_film::filmbacks::parse(&args.filmback).map_err(|e| e.to_string())?;
    let aspect = args.width as f32 / args.height as f32;
    let auto_yfov = args
        .focal_length
        .map(|focal| filmback.picture_vertical_fov(focal, f64::from(aspect)) as f32);
    let (mut view, mut camera) = choose_camera(
        &scene,
        args.camera.as_deref(),
        aspect,
        auto_yfov,
        &mut warnings,
    )?;
    (camera.lens, camera.focus) = set_up_lens(args, &scene, filmback, &mut view, &mut warnings)?;

    let exposure = match args.iso {
        Some(iso) => {
            let t_stop = args.t_stop.or(args.f_stop).ok_or(
                "--iso sets exposure from the camera, which also needs --t-stop (or --f-stop)",
            )?;
            Some(ExposureSettings {
                t_stop,
                shutter_seconds: shutter_seconds(args.shutter_angle, args.fps),
                iso,
            })
        }
        None => None,
    };

    let started = Instant::now();
    let instance = gpu::instance(None);
    let gpu = pollster::block_on(Gpu::new(&instance, None)).map_err(|error| {
        format!("{error}. Run `corrode doctor` to see what this machine offers.")
    })?;
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let uploaded = renderer.upload(&scene);
    if uploaded.lights_dropped > 0 {
        warnings.push(format!(
            "the scene has more lights than the renderer supports; {} were left out",
            uploaded.lights_dropped
        ));
    }
    let prepare = started.elapsed().as_secs_f64();

    let settings = RenderSettings {
        exposure: exposure.map_or(Exposure::Relative, Exposure::Physical),
        exposure_stops: args.exposure,
        tone_mapping: match args.tone_mapping {
            ToneMappingArg::Aces => ToneMapping::Aces,
            ToneMappingArg::Neutral => ToneMapping::Neutral,
            ToneMappingArg::None => ToneMapping::None,
        },
        display: match args.display {
            DisplayArg::Srgb => Display::Srgb,
            DisplayArg::Rec709 => Display::Rec709,
        },
        encoding: args.encoding.encoding(),
        shadows: !args.no_shadows,
        lens_samples: args.dof_samples,
    };
    if let Some(lut) = &args.lut {
        renderer.set_lut(Some(&crate::read_lut(lut)?));
    }
    let started = Instant::now();
    let traced = if use_reference {
        Some(reference::render(
            &gpu,
            &renderer,
            std::slice::from_ref(&scene),
            &[(0, view)],
            None,
            &args.reference,
            &settings,
            (args.width, args.height),
            &args.output,
            &mut warnings,
        )?)
    } else {
        None
    };
    let frame = match &traced {
        Some(_) => None,
        None => Some(
            renderer
                .render_frame(&uploaded, &view, &settings, args.width, args.height)
                .map_err(|error| error.to_string())?,
        ),
    };
    let render = started.elapsed().as_secs_f64();

    let started = Instant::now();
    if let Some(frame) = &frame {
        let png = frame.to_png().map_err(|error| error.to_string())?;
        std::fs::write(&args.output, png)
            .map_err(|error| format!("could not write {}: {error}", args.output.display()))?;
    }
    let write = started.elapsed().as_secs_f64();

    Ok(Rendered {
        output: args.output.display().to_string(),
        width: args.width,
        height: args.height,
        camera,
        exposure: ExposureUsed {
            mode: if exposure.is_some() {
                "physical"
            } else {
                "relative"
            },
            t_stop: exposure.map(|e| e.t_stop),
            shutter_seconds: exposure.map(|e| e.shutter_seconds),
            iso: exposure.map(|e| e.iso),
            ev100: exposure.map(|e| e.ev100()),
            compensation_stops: args.exposure,
        },
        tone_mapping: match args.tone_mapping {
            ToneMappingArg::Aces => "aces",
            ToneMappingArg::Neutral => "neutral",
            ToneMappingArg::None => "none",
        },
        display: match args.display {
            DisplayArg::Srgb => "srgb",
            DisplayArg::Rec709 => "rec709",
        },
        adapter: gpu.summary().into(),
        renderer: if use_reference {
            "reference"
        } else {
            "preview"
        },
        reference: traced,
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
