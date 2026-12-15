//! Pictures from the reference renderer, for `render` and `shot`.

use std::path::Path;
use std::time::Instant;

use corrode_core::color::AP1;
use corrode_core::exr::{Channel, Image, Precision};
use corrode_core::gpu::Gpu;
use corrode_core::render::{RenderSettings, Renderer};
use corrode_core::scene::{Scene, View};
use corrode_core::trace::{Pass, TraceScene, TraceSettings, Tracer};
use serde::Serialize;

use crate::{ExrBitsArg, ReferenceArgs, RendererArg};

/// The depth stored where a pixel sees nothing.
const NOTHING_DEPTH: f32 = 1.0e10;

/// What the reference renderer did.
#[derive(Serialize)]
pub struct ReferenceUsed {
    /// Paths of light followed through each pixel.
    pub samples: u32,
    /// How many were asked for; more than `samples` when time ran out.
    pub samples_asked: u32,
    pub bounces: u32,
    pub seed: u32,
    pub triangles: usize,
    /// Triangles that give off light.
    pub glowing_triangles: usize,
    /// Moments across the open shutter that were traced; 1 without
    /// motion blur.
    pub shutter_steps: usize,
    /// Channels of the file, for an EXR.
    pub channels: Vec<String>,
    /// For an EXR: the colour space of its colour channels.
    pub color_space: Option<&'static str>,
}

pub fn is_exr(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exr"))
}

/// Whether the reference renderer is to be used, after checking that what
/// was asked for goes together.
pub fn wanted(args: &ReferenceArgs, output: &Path) -> Result<bool, String> {
    let reference = args.renderer == RendererArg::Reference;
    if is_exr(output) && !reference {
        return Err(
            "EXR files hold scene light, which the reference renderer gathers: add --renderer reference"
                .into(),
        );
    }
    if args.light_passes && !is_exr(output) {
        return Err(
            "--light-passes are stored in an EXR file: give an output ending in .exr".into(),
        );
    }
    if args.passes && !is_exr(output) {
        return Err("--passes are stored in an EXR file: give an output ending in .exr".into());
    }
    Ok(reference)
}

/// A light's name as part of a channel name: letters, digits, dashes and
/// underscores only, since dots divide layers.
fn layer_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' {
                letter
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "light".into()
    } else {
        name
    }
}

/// Trace a picture and write it.
///
/// `steps` are moments across the time the shutter is open, each a scene
/// from `scenes` and where the camera is. Samples are shared among them.
/// `later` is the scene and the camera one frame on, for motion vectors.
#[allow(clippy::too_many_arguments)]
pub fn render(
    gpu: &Gpu,
    renderer: &Renderer,
    scenes: &[Scene],
    steps: &[(usize, View)],
    later: Option<(&Scene, &View)>,
    args: &ReferenceArgs,
    settings: &RenderSettings,
    (width, height): (u32, u32),
    output: &Path,
    warnings: &mut Vec<String>,
) -> Result<ReferenceUsed, String> {
    if !Tracer::supported(gpu) {
        return Err(
            "this graphics device cannot render to floating-point pictures, which the reference renderer needs. Run `corrode doctor` to see what this machine offers."
                .into(),
        );
    }
    let tracer = Tracer::new(gpu);
    let uploaded: Vec<TraceScene> = scenes
        .iter()
        .map(|scene| tracer.upload(scene))
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    let stats = uploaded[steps[0].0].stats();
    if stats.lights_dropped > 0 {
        warnings.push(format!(
            "the scene has more lights than the renderer supports; {} were left out",
            stats.lights_dropped
        ));
    }
    if stats.images_dropped > 0 {
        warnings.push(format!(
            "the scene has more images than the reference renderer supports; {} were left out",
            stats.images_dropped
        ));
    }

    let trace_settings = TraceSettings {
        seed: args.seed,
        max_bounces: args.bounces,
    };
    let steps = &steps[..steps.len().min(args.samples as usize)];
    // A picture of the scenes as given, or as `lit` relights them.
    let expose = |lit: &dyn Fn(&TraceScene) -> TraceScene| -> Result<_, String> {
        let started = Instant::now();
        let scenes: Vec<TraceScene> = uploaded.iter().map(lit).collect();
        let mut picture = tracer
            .begin(width, height)
            .map_err(|error| error.to_string())?;
        'samples: for round in 0..args.samples.div_ceil(steps.len() as u32) {
            for (scene, view) in steps {
                if picture.samples() == args.samples {
                    break 'samples;
                }
                tracer.advance(&mut picture, &scenes[*scene], view, &trace_settings, 1);
            }
            // Check the clock between whole rounds, so that every moment
            // of the shutter has had the same number of samples.
            if let Some(limit) = args.max_seconds
                && (round % 4 == 3 || steps.len() > 1)
            {
                tracer.finish().map_err(|error| error.to_string())?;
                if started.elapsed().as_secs_f64() >= limit {
                    break;
                }
            }
        }
        Ok(picture)
    };
    let picture = expose(&|scene| scene.clone())?;
    if picture.samples() < args.samples {
        warnings.push(format!(
            "time ran out after {} of {} samples; the picture is noisier than asked for",
            picture.samples(),
            args.samples
        ));
    }

    let mut used = ReferenceUsed {
        samples: picture.samples(),
        samples_asked: args.samples,
        bounces: args.bounces,
        seed: args.seed,
        triangles: stats.triangles,
        glowing_triangles: stats.emitters,
        shutter_steps: steps.len(),
        channels: Vec::new(),
        color_space: None,
    };

    let bytes = if is_exr(output) {
        let light = tracer.read(&picture).map_err(|error| error.to_string())?;
        // The file holds the light as the camera was exposed to it, before
        // any tone curve.
        let exposure =
            (settings.exposure.multiplier() * f64::from(settings.exposure_stops).exp2()) as f32;
        let colour_precision = match args.exr_bits {
            ExrBitsArg::Half => Precision::Half,
            ExrBitsArg::Float => Precision::Float,
        };
        let channel = |name: &str, precision, values: &[f32], offset: usize, scale: f32| Channel {
            name: name.into(),
            precision,
            samples: values
                .iter()
                .skip(offset)
                .step_by(4)
                .map(|value| value * scale)
                .collect(),
        };
        let mut channels = vec![
            channel("R", colour_precision, &light, 0, exposure),
            channel("G", colour_precision, &light, 1, exposure),
            channel("B", colour_precision, &light, 2, exposure),
        ];
        if args.light_passes {
            // Each light on its own, then everything that is not a light.
            let names = uploaded[steps[0].0].light_names().to_vec();
            let mut taken: Vec<String> = Vec::new();
            for light in (0..names.len()).map(Some).chain([None]) {
                let mut name = match light {
                    Some(index) => layer_name(&names[index]),
                    None => "surroundings".to_owned(),
                };
                while taken.contains(&name) {
                    name.push('_');
                }
                let alone = expose(&|scene| scene.lit_only_by(light))?;
                let values = tracer.read(&alone).map_err(|error| error.to_string())?;
                for (letter, offset) in [("R", 0), ("G", 1), ("B", 2)] {
                    channels.push(channel(
                        &format!("light.{name}.{letter}"),
                        colour_precision,
                        &values,
                        offset,
                        exposure,
                    ));
                }
                taken.push(name);
            }
        }
        if args.passes {
            // What the camera sees at the first moment of the shutter.
            let (scene, view) = &steps[0];
            let pass = |pass| {
                tracer
                    .pass(&uploaded[*scene], view, pass, width, height)
                    .map_err(|error| error.to_string())
            };
            let geometry = pass(Pass::NormalAndDepth)?;
            let albedo = pass(Pass::Albedo)?;
            let ids = pass(Pass::Ids)?;
            channels.extend([
                channel("N.X", Precision::Half, &geometry, 0, 1.0),
                channel("N.Y", Precision::Half, &geometry, 1, 1.0),
                channel("N.Z", Precision::Half, &geometry, 2, 1.0),
                channel("albedo.R", Precision::Half, &albedo, 0, 1.0),
                channel("albedo.G", Precision::Half, &albedo, 1, 1.0),
                channel("albedo.B", Precision::Half, &albedo, 2, 1.0),
                channel("id.object", Precision::Float, &ids, 0, 1.0),
                channel("id.material", Precision::Float, &ids, 1, 1.0),
            ]);
            if let Some(later) = later {
                // How far each pixel's surface moves by the next frame, in
                // pixels: across to the right, and down.
                let moved = corrode_core::motion::vectors(
                    &geometry,
                    &ids,
                    (width, height),
                    (&scenes[*scene], view),
                    later,
                );
                for (name, offset) in [("motion.X", 0), ("motion.Y", 1)] {
                    channels.push(Channel {
                        name: name.into(),
                        precision: Precision::Float,
                        samples: moved.iter().skip(offset).step_by(2).copied().collect(),
                    });
                }
            }
            let mut depth = channel("Z", Precision::Float, &geometry, 3, 1.0);
            for (depth, object) in depth.samples.iter_mut().zip(ids.iter().step_by(4)) {
                if *object < 0.0 {
                    *depth = NOTHING_DEPTH;
                }
            }
            channels.push(depth);
        }
        used.channels = channels
            .iter()
            .map(|channel| channel.name.clone())
            .collect();
        used.channels.sort();
        used.color_space = Some("ACEScg (AP1 primaries, linear)");
        Image {
            width,
            height,
            channels,
            chromaticities: Some(AP1),
        }
        .to_bytes()
    } else {
        renderer
            .develop_frame(picture.average(), settings, width, height)
            .map_err(|error| error.to_string())?
            .to_png()
            .map_err(|error| error.to_string())?
    };
    std::fs::write(output, bytes)
        .map_err(|error| format!("could not write {}: {error}", output.display()))?;
    Ok(used)
}
