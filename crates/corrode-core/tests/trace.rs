//! Traces small scenes with the reference renderer on the real graphics
//! device and checks the light that comes back against calculations and
//! against the preview renderer.
//!
//! These tests need a graphics adapter. Without one they are skipped with a
//! note, unless `CORRODE_REQUIRE_GPU` is set, in which case they fail.

#![cfg(not(target_arch = "wasm32"))]

use std::f32::consts::PI;

use corrode_core::camera::ThinLens;
use corrode_core::frame::Frame;
use corrode_core::glam::Vec3;
use corrode_core::gpu::{self, Gpu};
use corrode_core::render::{PICTURE_FORMAT, RenderSettings, Renderer, ToneMapping};
use corrode_core::scene::{
    AlphaMode, Camera, Environment, Image, Light, LightKind, Material, Projection, Scene, Texture,
    Transform, View, Wrap,
};
use corrode_core::shapes;
use corrode_core::sky::SkyMap;
use corrode_core::trace::{Pass, TraceSettings, Tracer};

fn open_gpu() -> Option<Gpu> {
    let instance = gpu::instance(None);
    match pollster::block_on(Gpu::new(&instance, None)) {
        Ok(gpu) => Some(gpu),
        Err(error) if std::env::var_os("CORRODE_REQUIRE_GPU").is_some() => {
            panic!("CORRODE_REQUIRE_GPU is set but no device could be opened: {error}")
        }
        Err(error) => {
            eprintln!("skipped: {error}");
            None
        }
    }
}

/// A traced picture: red, green, blue and 1 for each pixel, in linear light.
struct Traced {
    width: u32,
    values: Vec<f32>,
}

impl Traced {
    fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        let at = ((y * self.width + x) * 4) as usize;
        self.values[at..at + 4].try_into().unwrap()
    }

    /// The mean of the first value over a square of pixels.
    fn mean(&self, x: u32, y: u32, size: u32) -> f32 {
        let mut sum = 0.0;
        for row in y..y + size {
            for column in x..x + size {
                sum += self.pixel(column, row)[0];
            }
        }
        sum / (size * size) as f32
    }
}

fn camera_view(scene: &Scene) -> View {
    scene
        .view_from(scene.camera_nodes()[0])
        .expect("the scene has a camera")
}

fn trace_view(
    gpu: &Gpu,
    scene: &Scene,
    view: &View,
    settings: TraceSettings,
    samples: u32,
    size: u32,
) -> Traced {
    let tracer = Tracer::new(gpu);
    let uploaded = tracer.upload(scene).expect("the scene fits");
    let mut picture = tracer.begin(size, size).expect("the picture fits");
    tracer.advance(&mut picture, &uploaded, view, &settings, samples);
    assert_eq!(picture.samples(), samples);
    Traced {
        width: size,
        values: tracer.read(&picture).expect("reading succeeds"),
    }
}

fn trace(gpu: &Gpu, scene: &Scene, settings: TraceSettings, samples: u32, size: u32) -> Traced {
    trace_view(gpu, scene, &camera_view(scene), settings, samples, size)
}

/// Only light straight from the lights.
fn direct_only() -> TraceSettings {
    TraceSettings {
        max_bounces: 0,
        ..TraceSettings::default()
    }
}

/// A four-metre square of floor seen from straight above by a camera with
/// no perspective, in a scene with no surrounding light. The picture spans
/// four metres each way, with +X to the right and -Z at the top.
fn floor_scene(material: Material) -> Scene {
    let mut scene = Scene {
        environment: Environment::BLACK,
        ..Scene::default()
    };
    let material = scene.add_material(material);
    scene.add_mesh(
        shapes::plane(4.0, 4.0).with_material(material),
        Transform::IDENTITY,
    );
    scene.add_camera(
        Camera {
            name: None,
            projection: Projection::Orthographic {
                ymag: 2.0,
                znear: 0.1,
                zfar: 20.0,
            },
        },
        Transform::looking_at(Vec3::new(0.0, 10.0, 0.0), Vec3::ZERO, Vec3::NEG_Z),
    );
    scene
}

fn matte(albedo: f32) -> Material {
    Material {
        base_color: [albedo, albedo, albedo, 1.0],
        metallic: 0.0,
        roughness: 1.0,
        ..Material::default()
    }
}

/// What a matte, fully rough surface sends straight back when lit head-on
/// and seen head-on: 96% by the matte layer and 4% as a mirror would,
/// spread by the roughness.
fn head_on(albedo: f32, illuminance: f32) -> f32 {
    (0.96 * albedo + 0.01) * illuminance / PI
}

fn sun(illuminance: f32) -> Light {
    Light {
        profile: None,
        name: None,
        color: [1.0; 3],
        intensity: illuminance,
        kind: LightKind::Directional,
    }
}

fn straight_down() -> Transform {
    Transform::looking_at(Vec3::new(0.0, 5.0, 0.0), Vec3::ZERO, Vec3::NEG_Z)
}

fn assert_near(value: f32, expected: f32, tolerance: f32, what: &str) {
    assert!(
        (value - expected).abs() <= tolerance * expected.abs().max(1e-6),
        "{what}: expected {expected}, got {value}"
    );
}

#[test]
fn directional_light_matches_the_calculation() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    scene.add_light(sun(PI), straight_down());
    let picture = trace(&gpu, &scene, TraceSettings::default(), 4, 32);
    for (x, y) in [(16, 16), (2, 2), (29, 5), (5, 29)] {
        let [r, g, b, a] = picture.pixel(x, y);
        for value in [r, g, b] {
            assert_near(value, head_on(0.5, PI), 0.002, "directional light");
        }
        assert_eq!(a, 1.0);
    }
}

#[test]
fn point_and_spot_lights_match_the_calculation() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    // 100 candela two metres up gives 25 lux straight below.
    scene.add_light(
        Light {
            profile: None,
            name: None,
            color: [1.0; 3],
            intensity: 100.0,
            kind: LightKind::Point { range: None },
        },
        Transform::from_translation(Vec3::new(0.0, 2.0, 0.0)),
    );
    let picture = trace(&gpu, &scene, direct_only(), 64, 64);
    assert_near(picture.mean(31, 31, 2), head_on(0.5, 25.0), 0.01, "point");

    let mut scene = floor_scene(matte(0.5));
    scene.add_light(
        Light {
            profile: None,
            name: None,
            color: [1.0; 3],
            intensity: 100.0,
            kind: LightKind::Spot {
                range: None,
                inner_cone: 0.2,
                outer_cone: 0.3,
            },
        },
        Transform::looking_at(Vec3::new(0.0, 2.0, 0.0), Vec3::ZERO, Vec3::NEG_Z),
    );
    let picture = trace(&gpu, &scene, direct_only(), 64, 64);
    assert_near(picture.mean(31, 31, 2), head_on(0.5, 25.0), 0.01, "spot");
    // Outside the cone, which is 0.62 m across on the floor, it is dark.
    assert_eq!(picture.pixel(56, 32)[0], 0.0);
}

#[test]
fn a_measured_light_falls_away_from_its_axis_as_its_file_says() {
    let Some(gpu) = open_gpu() else { return };
    // 1000 cd straight down, falling evenly to nothing at 60 degrees.
    let text = "TILT=NONE\n1 -1 1 3 1 1 2 0 0 0\n1 1 0\n0 60 90\n0\n1000 0 0\n";
    let (peak, profile) = corrode_core::ies::Photometry::parse(text)
        .unwrap()
        .profile()
        .unwrap();
    let mut scene = floor_scene(matte(0.5));
    scene.add_light(
        Light {
            name: None,
            color: [1.0; 3],
            intensity: peak as f32,
            kind: LightKind::Point { range: None },
            profile: Some(profile),
        },
        // 0.8 m up, shining straight down.
        Transform::looking_at(Vec3::new(0.0, 0.8, 0.0), Vec3::ZERO, Vec3::Z),
    );
    let traced = trace(&gpu, &scene, direct_only(), 16, 64);
    let developed = develop(&gpu, &scene, direct_only(), 16, 64);
    let previewed = preview(&gpu, &scene, 64);
    // Straight below, 30 degrees off the axis, and outside the light.
    for (angle, share) in [(0.0_f32, 1.0_f32), (30.0, 0.5), (62.0, 0.0)] {
        let angle = angle.to_radians();
        let distance = 0.8 / angle.cos();
        let illuminance = 1000.0 * share / (distance * distance) * angle.cos();
        // The floor is four metres across the 64 pixels.
        let x = ((0.8 * angle.tan() + 2.0) / 4.0 * 64.0) as u32;
        let expected = head_on(0.5, illuminance);
        assert_near(
            traced.mean(x, 31, 1),
            expected,
            0.06 * expected + 1e-3,
            "measured light",
        );
        let at = ((31 * 64 + x) * 4) as usize;
        let (seen, wanted) = (linear(previewed.rgba[at]), linear(developed.rgba[at]));
        assert!(
            (seen - wanted).abs() < 0.03 * wanted + 0.004,
            "the preview shows {seen} where the tracer shows {wanted}"
        );
    }
    // Without the profile the light is as strong everywhere.
    scene.lights[0].profile = None;
    let even = trace(&gpu, &scene, direct_only(), 16, 64);
    assert!(even.mean(56, 31, 1) > 10.0 * traced.mean(56, 31, 1) + 1.0);
}

#[test]
fn a_glowing_panel_lights_the_floor_as_calculated() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    // A two-metre square giving off 10 units of light, one metre up. It is
    // black, so no light bounces back off it.
    let panel = scene.add_material(Material {
        emissive: [10.0; 3],
        ..matte(0.0)
    });
    scene.add_mesh(
        shapes::plane(2.0, 2.0).with_material(panel),
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    // Look from just below the panel, at a small patch of floor under its
    // middle.
    scene.nodes[1].transform =
        Transform::looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::ZERO, Vec3::NEG_Z);
    scene.cameras[0].projection = Projection::Orthographic {
        ymag: 0.05,
        znear: 0.1,
        zfar: 20.0,
    };

    // Add up, over the panel, the light each part of it sends to the
    // camera by way of the floor below its middle.
    let steps = 400;
    let mut expected = 0.0_f64;
    for i in 0..steps {
        for j in 0..steps {
            let x = (f64::from(i) + 0.5) / f64::from(steps) * 2.0 - 1.0;
            let z = (f64::from(j) + 0.5) / f64::from(steps) * 2.0 - 1.0;
            let distance = (x * x + z * z + 1.0).sqrt();
            // The floor and the panel both face along the vertical, so the
            // light meets each at the same angle.
            let cosine = 1.0 / distance;
            let solid_angle = (2.0 / f64::from(steps)).powi(2) * cosine / (distance * distance);
            // The surface model, for a fully rough surface seen from
            // straight above: the direction halfway between the light and
            // the view is at half the light's angle.
            let v_dot_h = ((1.0 + cosine) / 2.0).sqrt();
            let fresnel = 0.04 + 0.96 * (1.0 - v_dot_h).powi(5);
            let mirror = fresnel * (1.0 / std::f64::consts::PI) * 0.5 / (cosine + 1.0);
            let matte = (1.0 - fresnel) * 0.5 / std::f64::consts::PI;
            expected += (matte + mirror) * cosine * 10.0 * solid_angle;
        }
    }
    // Roughly: the light arriving below the middle of a square is
    // 4 L/2 2 (a/p) atan(a/p) with a half its side and p the distance to
    // the side, and a matte surface returns about half its albedo of it.
    let p = 2.0_f64.sqrt();
    let rough = 0.5 * 4.0 * 10.0 / p * (1.0 / p).atan() / std::f64::consts::PI;
    assert!((expected / rough - 1.0).abs() < 0.05, "{expected} {rough}");

    // Counting the panel only when a path picks it, and sharing the count
    // with paths that run into it, must come to the same.
    for settings in [direct_only(), TraceSettings::default()] {
        let picture = trace(&gpu, &scene, settings, 256, 16);
        let value = picture.mean(0, 0, 16);
        assert_near(value, expected as f32, 0.01, "under the panel");
    }
}

#[test]
fn a_glowing_surface_is_seen_at_its_own_brightness() {
    let Some(gpu) = open_gpu() else { return };
    let scene = floor_scene(Material {
        emissive: [0.25, 0.5, 2.0],
        ..matte(0.0)
    });
    let picture = trace(&gpu, &scene, TraceSettings::default(), 2, 8);
    let [r, g, b, _] = picture.pixel(4, 4);
    // Colours are given in Rec.709 and traced in ACEScg.
    let expected = corrode_core::color::acescg_from_rec709([0.25, 0.5, 2.0]);
    for (value, expected) in [r, g, b].into_iter().zip(expected) {
        assert_near(value, expected, 0.001, "glow");
    }
}

#[test]
fn surrounding_light_on_a_matte_floor() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    scene.environment = Environment {
        sky: [0.4; 3],
        ground: [0.4; 3],
        background: [0.0; 3],
    };
    let picture = trace(&gpu, &scene, TraceSettings::default(), 256, 16);
    // In uniform light a matte surface returns its albedo times that
    // light. The mirror-like part adds a few percent on top.
    let value = picture.mean(4, 4, 8);
    assert!(
        value > 0.96 * 0.5 * 0.4 && value < (0.5 + 0.04) * 0.4,
        "got {value}"
    );

    // A sky brighter than the ground lights a floor facing up by the
    // average plus two thirds of half the difference.
    scene.environment = Environment {
        sky: [0.6; 3],
        ground: [0.0; 3],
        background: [0.0; 3],
    };
    let picture = trace(&gpu, &scene, TraceSettings::default(), 256, 16);
    let arriving = 0.3 + 0.3 * 2.0 / 3.0;
    let value = picture.mean(4, 4, 8);
    assert!(
        value > 0.96 * 0.5 * arriving && value < (0.5 + 0.04) * arriving,
        "got {value}"
    );
}

#[test]
fn a_sphere_casts_a_shadow_and_bounced_light_fills_it() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    scene.add_mesh(
        shapes::sphere(0.5, 32),
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    // Light travelling down and towards -X at 45 degrees throws the shadow
    // of a sphere one metre up onto the floor one metre towards -X.
    scene.add_light(
        sun(PI),
        Transform::looking_at(Vec3::new(1.0, 1.0, 0.0), Vec3::ZERO, Vec3::Y),
    );
    // 64 pixels across 4 metres: 16 pixels to the metre.
    let direct = trace(&gpu, &scene, direct_only(), 16, 64);
    assert_eq!(direct.pixel(16, 32)[0], 0.0, "in the shadow");
    let lit = head_on(0.5, PI) * 0.5_f32.sqrt();
    assert!(direct.pixel(8, 8)[0] > lit * 0.9, "in the open");

    // With bounces, light off the underside of the sphere reaches the
    // shadow, and what is in the open gets no darker.
    let bounced = trace(&gpu, &scene, TraceSettings::default(), 64, 64);
    let shadow = bounced.mean(14, 30, 4);
    assert!(shadow > 0.002 && shadow < lit * 0.2, "got {shadow}");
    assert!(bounced.mean(4, 4, 8) >= direct.mean(4, 4, 8) * 0.999);
}

/// A panorama that is dark but for a disc straight overhead, `radius`
/// radians across, of a brightness that gives a level surface `lux`.
fn overhead_lamp(radius: f32, lux: f32) -> SkyMap {
    let (width, height) = (256u32, 128u32);
    // Light L from a cap of half-angle a falls as L pi sin^2 a. The cap
    // is made of whole rows of pixels.
    let rows = (radius / PI * height as f32).round();
    let radius = rows / height as f32 * PI;
    let brightness = lux / (PI * radius.sin().powi(2));
    let pixels = (0..width * height)
        .map(|index| {
            let polar = ((index / width) as f32 + 0.5) / height as f32 * PI;
            if polar < radius {
                [brightness; 3]
            } else {
                [0.0; 3]
            }
        })
        .collect();
    SkyMap::from_rec709(width, height, pixels)
}

#[test]
fn a_panorama_lights_the_floor_as_calculated() {
    let Some(gpu) = open_gpu() else { return };
    // The same light from everywhere: a matte floor sends back its
    // albedo times that light.
    let mut scene = floor_scene(matte(0.5));
    scene.sky_map = Some(SkyMap::from_rec709(64, 32, vec![[0.4; 3]; 64 * 32]));
    let even = trace(&gpu, &scene, direct_only(), 64, 16);
    let value = even.mean(4, 4, 8);
    assert!(
        value > 0.96 * 0.5 * 0.4 * 0.97 && value < (0.5 * 0.4 + 0.04 * 0.4) * 1.03,
        "{value}"
    );

    // A small bright patch overhead, as a sun or a soft box would be: it
    // is found by picking directions for their brightness, so a few
    // samples are enough.
    scene.sky_map = Some(overhead_lamp(0.12, PI));
    let lamp = trace(&gpu, &scene, direct_only(), 64, 16);
    assert_near(
        lamp.mean(4, 4, 8),
        head_on(0.5, PI),
        0.04,
        "under the patch",
    );
    // Stronger, and turned, it is the same light from the same place.
    let map = scene.sky_map.as_mut().unwrap();
    (map.strength, map.turn) = (2.0, 1.3);
    let stronger = trace(&gpu, &scene, direct_only(), 64, 16);
    assert_near(
        stronger.mean(4, 4, 8),
        head_on(0.5, PI) * 2.0,
        0.04,
        "at twice the strength",
    );

    // With bounces allowed the answer is the same: light that paths find
    // by chance is not counted on top of light that was picked.
    let bounced = trace(&gpu, &scene, TraceSettings::default(), 64, 16);
    assert_near(
        bounced.mean(4, 4, 8),
        head_on(0.5, PI) * 2.0,
        0.04,
        "with bounces",
    );

    // A ball under the patch throws a shadow straight down.
    scene.add_mesh(
        shapes::sphere(0.5, 32),
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    let shaded = trace(&gpu, &scene, direct_only(), 32, 64);
    // The camera looks down on the ball; beside it the floor is lit, and
    // just outside its edge the floor is in its shadow.
    assert!(shaded.mean(2, 2, 6) > head_on(0.5, PI) * 2.0 * 0.9);
}

#[test]
fn the_camera_sees_the_panorama_behind_the_scene() {
    let Some(gpu) = open_gpu() else { return };
    // Blue above, green below, and red in a band round the horizon ahead.
    let (width, height) = (64u32, 32u32);
    let pixels = (0..width * height)
        .map(|index| {
            let (x, y) = (index % width, index / width);
            if (14..18).contains(&y) && (28..36).contains(&x) {
                [1.0, 0.0, 0.0]
            } else if y < 16 {
                [0.0, 0.0, 1.0]
            } else {
                [0.0, 1.0, 0.0]
            }
        })
        .collect();
    let mut scene = Scene {
        environment: Environment::BLACK,
        sky_map: Some(SkyMap::from_rec709(width, height, pixels)),
        ..Scene::default()
    };
    // Something small in the middle, so that there is a scene to trace.
    scene.add_mesh(
        shapes::sphere(0.05, 8),
        Transform::from_translation(Vec3::new(0.0, -5.0, 0.0)),
    );
    let view = |target: Vec3| View {
        position: Vec3::ZERO,
        rotation: Transform::looking_at(Vec3::ZERO, target, Vec3::Y).rotation,
        projection: Projection::Perspective {
            yfov: 0.3,
            znear: 0.1,
        },
        lens: None,
    };
    let strongest = |pixel: [f32; 4]| {
        (0..3)
            .max_by(|a, b| pixel[*a].total_cmp(&pixel[*b]))
            .unwrap()
    };
    let look = |scene: &Scene, target: Vec3| {
        trace_view(&gpu, scene, &view(target), direct_only(), 4, 16).pixel(8, 8)
    };
    assert_eq!(strongest(look(&scene, Vec3::NEG_Z)), 0, "red is ahead");
    assert_eq!(
        strongest(look(&scene, Vec3::new(0.0, 1.0, -0.2))),
        2,
        "blue is above"
    );
    assert_eq!(
        strongest(look(&scene, Vec3::new(0.0, -1.0, -0.2))),
        1,
        "green is below"
    );
    assert_eq!(
        strongest(look(&scene, Vec3::new(1.0, 0.1, 0.0))),
        2,
        "the band is only ahead"
    );
    // Turned a quarter to the left, the band is found to the left.
    scene.sky_map.as_mut().unwrap().turn = std::f32::consts::FRAC_PI_2;
    assert_eq!(strongest(look(&scene, Vec3::NEG_X)), 0, "red has gone left");

    // The preview renderer shows the same thing in the same places.
    let seen = |scene: &Scene, target: Vec3| {
        let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
        let uploaded = renderer.upload(scene);
        let pixel = renderer
            .render_frame(&uploaded, &view(target), &measured(), 16, 16)
            .unwrap()
            .pixel(8, 8);
        (0..3).max_by_key(|channel| pixel[*channel]).unwrap()
    };
    assert_eq!(seen(&scene, Vec3::NEG_X), 0);
    assert_eq!(seen(&scene, Vec3::new(0.0, 1.0, -0.2)), 2);
    assert_eq!(seen(&scene, Vec3::new(0.0, -1.0, -0.2)), 1);
    // Unless it is told to keep the plain background.
    scene.sky_map.as_mut().unwrap().backdrop = false;
    assert_eq!(look(&scene, Vec3::NEG_X)[0], 0.0);
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let uploaded = renderer.upload(&scene);
    let plain = renderer
        .render_frame(&uploaded, &view(Vec3::NEG_X), &measured(), 16, 16)
        .unwrap();
    assert_eq!(plain.pixel(8, 8)[0], 0);
}

#[test]
fn the_preview_lights_from_a_panorama_much_as_the_reference_does() {
    let Some(gpu) = open_gpu() else { return };
    // Bright above and dim below, on a matte floor.
    let pixels = (0..64 * 32)
        .map(|index| if index / 64 < 16 { [0.8; 3] } else { [0.1; 3] })
        .collect();
    let mut scene = floor_scene(matte(0.5));
    scene.sky_map = Some(SkyMap::from_rec709(64, 32, pixels));
    let traced = trace(&gpu, &scene, direct_only(), 64, 16).mean(4, 4, 8);
    // The floor faces the bright half and sees none of the dim one.
    assert_near(traced, head_on(0.5, 0.8 * PI), 0.04, "traced");
    let shown = linear(preview(&gpu, &scene, 16).pixel(8, 8)[0]) as f32;
    // Nine harmonics hold a step from bright to dim only roughly.
    assert!(
        (shown - traced).abs() < traced * 0.12,
        "{shown} against {traced}"
    );
}

#[test]
fn pictures_by_each_light_alone_add_up_to_the_whole() {
    let Some(gpu) = open_gpu() else { return };
    // A floor under a sun, a lamp off to one side, a glowing panel and a
    // soft sky.
    let mut scene = floor_scene(matte(0.5));
    scene.environment = Environment {
        sky: [0.2; 3],
        ground: [0.05; 3],
        background: [0.1; 3],
    };
    scene.add_light(sun(1.0), straight_down());
    scene.add_light(
        Light {
            profile: None,
            name: Some("lamp".into()),
            color: [1.0, 0.5, 0.25],
            intensity: 4.0,
            kind: LightKind::Point { range: None },
        },
        Transform::from_translation(Vec3::new(1.5, 1.0, 0.0)),
    );
    let glow = scene.add_material(Material {
        emissive: [2.0; 3],
        ..matte(0.0)
    });
    scene.add_mesh(
        shapes::plane(0.5, 0.5).with_material(glow),
        Transform::looking_at(
            Vec3::new(-1.5, 0.5, 0.0),
            Vec3::new(-1.5, 0.0, 0.0),
            Vec3::Z,
        ),
    );

    let tracer = Tracer::new(&gpu);
    let uploaded = tracer.upload(&scene).unwrap();
    assert_eq!(uploaded.light_names(), ["light 0", "lamp"]);
    let view = camera_view(&scene);
    let picture = |scene: &corrode_core::trace::TraceScene| {
        let mut picture = tracer.begin(32, 32).unwrap();
        tracer.advance(&mut picture, scene, &view, &TraceSettings::default(), 96);
        tracer.read(&picture).unwrap()
    };
    let whole = picture(&uploaded);
    let parts = [Some(0), Some(1), None].map(|light| picture(&uploaded.lit_only_by(light)));
    let mean = |values: &[f32], channel: usize| {
        values.iter().skip(channel).step_by(4).sum::<f32>() / (32.0 * 32.0)
    };
    for channel in 0..3 {
        let sum: f32 = parts.iter().map(|part| mean(part, channel)).sum();
        let all = mean(&whole, channel);
        assert!(
            (sum - all).abs() < all * 0.02,
            "channel {channel}: {sum} against {all}"
        );
    }
    // The sun's picture is grey, the lamp's warm, and each is its own.
    let (sun_r, sun_b) = (mean(&parts[0], 0), mean(&parts[0], 2));
    assert!((sun_r - sun_b).abs() < sun_r * 0.01 && sun_r > 0.1);
    assert!(mean(&parts[1], 0) > mean(&parts[1], 2) * 2.0);
    // Only the last sees the panel itself and the sky's light.
    assert!(mean(&parts[2], 0) > 0.03);
}

#[test]
fn the_same_seed_gives_the_same_picture() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = Scene::demo();
    scene.add_default_light_if_unlit();
    let seeded = |seed| TraceSettings {
        seed,
        ..TraceSettings::default()
    };
    let first = trace(&gpu, &scene, seeded(7), 8, 48);
    let again = trace(&gpu, &scene, seeded(7), 8, 48);
    assert!(first.values == again.values, "the same seed should repeat");
    let other = trace(&gpu, &scene, seeded(8), 8, 48);
    assert!(first.values != other.values, "another seed should differ");
    assert!(first.values.iter().all(|value| value.is_finite()));
}

fn develop(gpu: &Gpu, scene: &Scene, settings: TraceSettings, samples: u32, size: u32) -> Frame {
    let tracer = Tracer::new(gpu);
    let uploaded = tracer.upload(scene).expect("the scene fits");
    let mut picture = tracer.begin(size, size).expect("the picture fits");
    tracer.advance(
        &mut picture,
        &uploaded,
        &camera_view(scene),
        &settings,
        samples,
    );
    Renderer::new(gpu, PICTURE_FORMAT)
        .develop_frame(picture.average(), &measured(), size, size)
        .expect("developing succeeds")
}

fn measured() -> RenderSettings {
    RenderSettings {
        tone_mapping: ToneMapping::None,
        ..RenderSettings::default()
    }
}

fn preview(gpu: &Gpu, scene: &Scene, size: u32) -> Frame {
    let mut renderer = Renderer::new(gpu, PICTURE_FORMAT);
    let uploaded = renderer.upload(scene);
    renderer
        .render_frame(&uploaded, &camera_view(scene), &measured(), size, size)
        .expect("rendering succeeds")
}

fn linear(value: u8) -> f64 {
    let encoded = f64::from(value) / 255.0;
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

fn mean_luminance(frame: &Frame) -> f64 {
    let mut sum = 0.0;
    for pixel in frame.rgba.as_chunks::<4>().0 {
        sum += 0.2126 * linear(pixel[0]) + 0.7152 * linear(pixel[1]) + 0.0722 * linear(pixel[2]);
    }
    sum / f64::from(frame.width * frame.height)
}

/// A room corner with things in it, lit by the sun alone.
fn directly_lit_scene() -> Scene {
    let mut scene = Scene {
        environment: Environment::BLACK,
        ..Scene::default()
    };
    let floor = scene.add_material(Material {
        base_color: [0.5, 0.45, 0.4, 1.0],
        roughness: 0.9,
        ..Material::default()
    });
    let red = scene.add_material(Material {
        base_color: [0.7, 0.1, 0.1, 1.0],
        roughness: 0.4,
        ..Material::default()
    });
    let steel = scene.add_material(Material {
        base_color: [0.6, 0.6, 0.65, 1.0],
        metallic: 1.0,
        roughness: 0.5,
        ..Material::default()
    });
    scene.add_mesh(
        shapes::plane(12.0, 12.0).with_material(floor),
        Transform::IDENTITY,
    );
    scene.add_mesh(
        shapes::sphere(0.6, 48).with_material(red),
        Transform::from_translation(Vec3::new(-0.8, 0.6, 0.0)),
    );
    scene.add_mesh(
        shapes::cuboid(1.0, 1.4, 1.0).with_material(steel),
        Transform::from_translation(Vec3::new(1.0, 0.7, -0.5)),
    );
    scene.add_light(
        sun(2.5),
        Transform::looking_at(Vec3::new(2.0, 4.0, 3.0), Vec3::ZERO, Vec3::Y),
    );
    scene.add_camera(
        Camera {
            name: None,
            projection: Projection::Perspective {
                yfov: 0.7,
                znear: 0.1,
            },
        },
        Transform::looking_at(Vec3::new(0.5, 2.2, 5.0), Vec3::new(0.0, 0.5, 0.0), Vec3::Y),
    );
    scene
}

#[test]
fn agrees_with_the_preview_renderer_on_direct_light() {
    let Some(gpu) = open_gpu() else { return };
    let scene = directly_lit_scene();
    let preview = preview(&gpu, &scene, 128);
    let traced = develop(&gpu, &scene, direct_only(), 32, 128);
    let (preview_mean, traced_mean) = (mean_luminance(&preview), mean_luminance(&traced));
    assert!(
        preview_mean > 0.05,
        "the scene should be lit: {preview_mean}"
    );
    let difference = (traced_mean / preview_mean - 1.0).abs();
    assert!(
        difference < 0.05,
        "preview {preview_mean}, reference {traced_mean}"
    );
    // And pixel by pixel, apart from edges, where the two soften
    // differently.
    let mut far_off = 0;
    for (a, b) in preview
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(traced.rgba.as_chunks::<4>().0)
    {
        if (0..3).any(|channel| (i32::from(a[channel]) - i32::from(b[channel])).abs() > 12) {
            far_off += 1;
        }
    }
    assert!(far_off < 128 * 128 / 25, "{far_off} pixels differ");
}

#[test]
fn base_colour_textures_tint_the_surface() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(Material {
        base_color_texture: Some(0),
        ..matte(1.0)
    });
    // Left half red, right half blue; and a second, larger image, so that
    // the first has to be resized to sit alongside it.
    scene.images.push(Image {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
    });
    scene.images.push(Image {
        width: 8,
        height: 8,
        rgba: vec![255; 8 * 8 * 4],
    });
    scene.textures.push(Texture {
        image: 0,
        wrap_u: Wrap::ClampToEdge,
        wrap_v: Wrap::ClampToEdge,
        smooth: false,
    });
    scene.add_light(sun(PI), straight_down());
    let frame = develop(&gpu, &scene, direct_only(), 4, 64);
    let [r, g, b, _] = frame.pixel(8, 32);
    assert!(
        r > 240 && g < 40 && b < 40,
        "left should be red: {r} {g} {b}"
    );
    let [r, g, b, _] = frame.pixel(56, 32);
    assert!(
        b > 240 && g < 40 && r < 40,
        "right should be blue: {r} {g} {b}"
    );
}

#[test]
fn see_through_surfaces_let_light_through_in_proportion() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.0));
    // A half-transparent white sheet above a black floor.
    let glass = scene.add_material(Material {
        base_color: [1.0, 1.0, 1.0, 0.5],
        alpha_mode: AlphaMode::Blend,
        ..matte(1.0)
    });
    scene.add_mesh(
        shapes::plane(1.0, 1.0).with_material(glass),
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    scene.add_light(sun(PI), straight_down());
    let picture = trace(&gpu, &scene, direct_only(), 1024, 32);
    // Half the paths stop at the sheet. The rest reach the floor, where
    // half the sun gets through the sheet in its turn.
    let (floor, sheet) = (head_on(0.0, PI), head_on(1.0, PI));
    assert_near(
        picture.mean(14, 14, 4),
        sheet * 0.5 + floor * 0.25,
        0.03,
        "through the sheet",
    );
    assert_near(picture.pixel(2, 2)[0], floor, 0.002, "beside the sheet");

    // A cut-out is all or nothing.
    scene.materials[1].alpha_mode = AlphaMode::Mask { cutoff: 0.6 };
    let picture = trace(&gpu, &scene, direct_only(), 4, 32);
    assert_near(picture.pixel(16, 16)[0], floor, 0.002, "cut away");
    scene.materials[1].alpha_mode = AlphaMode::Mask { cutoff: 0.4 };
    let picture = trace(&gpu, &scene, direct_only(), 4, 32);
    assert_near(picture.pixel(16, 16)[0], sheet, 0.002, "kept");
}

#[test]
fn a_wide_lens_blurs_what_is_out_of_focus_as_the_preview_does() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.0));
    let white = scene.add_material(matte(1.0));
    scene.add_mesh(
        shapes::plane(1.0, 1.0).with_material(white),
        Transform::from_translation(Vec3::new(0.0, 0.01, 0.0)),
    );
    scene.add_light(sun(2.0), straight_down());
    let mut view = View {
        position: Vec3::new(0.0, 6.0, 0.0),
        projection: Projection::Perspective {
            yfov: 0.5,
            znear: 0.1,
        },
        ..camera_view(&scene)
    };

    let tracer = Tracer::new(&gpu);
    let uploaded = tracer.upload(&scene).unwrap();
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let preview_scene = renderer.upload(&scene);
    let mut pictures = Vec::new();
    for lens in [
        None,
        Some(ThinLens {
            aperture_radius_m: 0.15,
            focus_distance_m: 2.0,
            squeeze: 1.0,
        }),
        Some(ThinLens {
            aperture_radius_m: 0.15,
            focus_distance_m: 6.0,
            squeeze: 1.0,
        }),
    ] {
        view.lens = lens;
        let mut picture = tracer.begin(64, 64).unwrap();
        tracer.advance(&mut picture, &uploaded, &view, &direct_only(), 256);
        let traced = renderer
            .develop_frame(picture.average(), &measured(), 64, 64)
            .unwrap();
        let settings = RenderSettings {
            lens_samples: 256,
            ..measured()
        };
        let previewed = renderer
            .render_frame(&preview_scene, &view, &settings, 64, 64)
            .unwrap();
        pictures.push((traced, previewed));
    }
    let difference = |a: &Frame, b: &Frame| {
        let total: i64 = a
            .rgba
            .iter()
            .zip(&b.rgba)
            .map(|(a, b)| (i64::from(*a) - i64::from(*b)).abs())
            .sum();
        total as f64 / a.rgba.len() as f64
    };
    let (sharp, blurred, focused) = (&pictures[0], &pictures[1], &pictures[2]);
    // Out of focus, the picture is far from the sharp one, and the two
    // renderers agree on how.
    let blur = difference(&sharp.0, &blurred.0);
    assert!(
        blur > 5.0,
        "blur {blur} apart {}",
        difference(&blurred.0, &blurred.1)
    );
    let apart = difference(&blurred.0, &blurred.1);
    assert!(apart < 2.5, "renderers differ by {apart}");
    // Focused on the floor, it is as good as sharp.
    assert!(difference(&sharp.0, &focused.0) < 1.5);
}

#[test]
fn an_anamorphic_lens_blurs_into_upright_ovals_in_both_renderers() {
    let Some(gpu) = open_gpu() else { return };
    // A small white square on a black floor, well out of focus.
    let mut scene = floor_scene(matte(0.0));
    let white = scene.add_material(matte(1.0));
    scene.add_mesh(
        shapes::plane(0.3, 0.3).with_material(white),
        Transform::from_translation(Vec3::new(0.0, 0.01, 0.0)),
    );
    scene.add_light(sun(2.0), straight_down());
    let mut view = View {
        position: Vec3::new(0.0, 6.0, 0.0),
        projection: Projection::Perspective {
            yfov: 0.5,
            znear: 0.1,
        },
        ..camera_view(&scene)
    };
    // How far the lit patch spreads across and up the picture.
    let spread = |frame: &Frame| {
        let (mut total, mut across, mut up) = (0.0, 0.0, 0.0);
        // What the floor alone comes to, taken from a corner.
        let floor = linear(frame.rgba[(2 * 64 + 2) * 4 + 1]) + 0.004;
        for y in 0..64 {
            for x in 0..64 {
                let weight = (linear(frame.rgba[(y * 64 + x) * 4 + 1]) - floor).max(0.0);
                total += weight;
                across += weight * (x as f64 - 31.5).powi(2);
                up += weight * (y as f64 - 31.5).powi(2);
            }
        }
        ((across / total).sqrt(), (up / total).sqrt())
    };

    let tracer = Tracer::new(&gpu);
    let uploaded = tracer.upload(&scene).unwrap();
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let preview_scene = renderer.upload(&scene);
    for squeeze in [1.0, 2.0] {
        view.lens = Some(ThinLens {
            aperture_radius_m: 0.2,
            focus_distance_m: 2.0,
            squeeze,
        });
        let mut picture = tracer.begin(64, 64).unwrap();
        tracer.advance(&mut picture, &uploaded, &view, &direct_only(), 256);
        let traced = renderer
            .develop_frame(picture.average(), &measured(), 64, 64)
            .unwrap();
        let settings = RenderSettings {
            lens_samples: 256,
            ..measured()
        };
        let previewed = renderer
            .render_frame(&preview_scene, &view, &settings, 64, 64)
            .unwrap();
        for (name, frame) in [("traced", &traced), ("previewed", &previewed)] {
            let (across, up) = spread(frame);
            if squeeze == 1.0 {
                assert!(
                    (across / up - 1.0).abs() < 0.08,
                    "{name}: round, but {across} by {up}"
                );
            } else {
                // The blur is half as wide as it is tall; the square
                // itself keeps the patch from being quite that narrow.
                assert!(
                    across / up > 0.5 && across / up < 0.68,
                    "{name}: oval, but {across} by {up}"
                );
            }
        }
    }
}

#[test]
fn passes_describe_what_each_pixel_sees() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    let red = scene.add_material(Material {
        base_color: [1.0, 0.0, 0.0, 1.0],
        ..matte(1.0)
    });
    // A one-metre cube in the middle, and the floor seen only around it;
    // the camera is ten metres up and sees four metres each way.
    let cube = scene.add_mesh(
        shapes::cuboid(1.0, 1.0, 1.0).with_material(red),
        Transform::from_translation(Vec3::new(0.0, 0.5, 0.0)),
    );
    scene.nodes[0].transform = Transform {
        scale: Vec3::new(0.5, 1.0, 1.0),
        ..Transform::IDENTITY
    };
    let tracer = Tracer::new(&gpu);
    let uploaded = tracer.upload(&scene).unwrap();
    assert_eq!(uploaded.stats().triangles, 2 + 12);
    let view = camera_view(&scene);
    let pass = |pass| Traced {
        width: 32,
        values: tracer.pass(&uploaded, &view, pass, 32, 32).unwrap(),
    };

    let geometry = pass(Pass::NormalAndDepth);
    let [x, y, z, depth] = geometry.pixel(16, 16);
    assert!(Vec3::new(x, y, z).distance(Vec3::Y) < 1e-5);
    assert!((depth - 9.0).abs() < 1e-4, "{depth}");
    let [x, y, z, depth] = geometry.pixel(10, 5);
    assert!(Vec3::new(x, y, z).distance(Vec3::Y) < 1e-5);
    assert!((depth - 10.0).abs() < 1e-4, "{depth}");
    // The floor is two metres wide, so there is nothing at the sides.
    assert_eq!(geometry.pixel(2, 16), [0.0; 4]);

    let ids = pass(Pass::Ids);
    assert_eq!(ids.pixel(16, 16)[..2], [cube as f32, 2.0]);
    assert_eq!(ids.pixel(10, 5)[..2], [0.0, 1.0]);
    assert_eq!(ids.pixel(2, 16), [-1.0, -1.0, -1.0, 0.0]);

    let albedo = pass(Pass::Albedo);
    let expected = corrode_core::color::acescg_from_rec709([1.0, 0.0, 0.0]);
    for (value, expected) in albedo.pixel(16, 16).into_iter().zip(expected) {
        assert!((value - expected).abs() < 1e-5);
    }
    for value in &albedo.pixel(10, 5)[..3] {
        assert!((value - 0.5).abs() < 1e-5);
    }
}

#[test]
fn pictures_that_are_too_large_are_refused() {
    let Some(gpu) = open_gpu() else { return };
    let tracer = Tracer::new(&gpu);
    assert!(tracer.begin(0, 16).is_err());
    assert!(tracer.begin(16, 1 << 20).is_err());
    // An empty scene is fine, and shows the background.
    let mut scene = Scene::default();
    scene.environment.background = [0.25; 3];
    let uploaded = tracer.upload(&scene).unwrap();
    let mut picture = tracer.begin(4, 4).unwrap();
    let view = View {
        position: Vec3::ZERO,
        rotation: corrode_core::glam::Quat::IDENTITY,
        projection: Projection::Perspective {
            yfov: 0.7,
            znear: 0.1,
        },
        lens: None,
    };
    tracer.advance(&mut picture, &uploaded, &view, &TraceSettings::default(), 2);
    let values = tracer.read(&picture).unwrap();
    assert!((values[0] - 0.25).abs() < 1e-4, "{}", values[0]);
}

#[test]
fn the_devices_own_ray_tracing_gives_the_same_picture() {
    let Some(gpu) = open_gpu() else { return };
    if !gpu.ray_tracing() {
        eprintln!("skipped: opened without ray tracing (see CORRODE_RAY_TRACING)");
        return;
    }
    let mut scene = Scene::demo();
    // Something see-through, which needs hits beyond the first.
    let glass = scene.add_material(Material {
        base_color: [0.2, 0.6, 0.9, 0.4],
        alpha_mode: corrode_core::scene::AlphaMode::Blend,
        ..matte(0.5)
    });
    scene.add_mesh(
        shapes::cuboid(0.6, 0.6, 0.6).with_material(glass),
        Transform::from_translation(Vec3::new(0.0, 0.8, 1.2)),
    );
    let view = scene.view_from(scene.camera_nodes()[0]).unwrap();
    let picture = |tracer: Tracer| {
        let uploaded = tracer.upload(&scene).unwrap();
        let mut picture = tracer.begin(96, 54).unwrap();
        tracer.advance(
            &mut picture,
            &uploaded,
            &view,
            &TraceSettings::default(),
            32,
        );
        tracer.read(&picture).unwrap()
    };
    let own = picture(Tracer::new(&gpu));
    let ours = picture(Tracer::in_software(&gpu));
    // The same random numbers follow the same paths, bar the odd ray that
    // grazes an edge.
    let (mut differing, mut total, mut gap) = (0, 0.0, 0.0);
    for (a, b) in own.as_chunks::<4>().0.iter().zip(ours.as_chunks::<4>().0) {
        let off: f32 = (0..3).map(|channel| (a[channel] - b[channel]).abs()).sum();
        let light: f32 = b[..3].iter().sum();
        differing += usize::from(off > light * 0.1 + 1e-3);
        gap += a[..3].iter().sum::<f32>() - light;
        total += light;
    }
    assert!(differing < 96 * 54 / 50, "{differing} pixels differ");
    assert!((gap / total).abs() < 0.005, "{gap} of {total}");
}
