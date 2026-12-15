//! Renders small scenes on the real graphics device and checks the pixels,
//! both against hand-calculated values and against stored pictures.
//!
//! These tests need a graphics adapter. Without one they are skipped with a
//! note, unless `CORRODE_REQUIRE_GPU` is set, in which case they fail.
//! Set `CORRODE_UPDATE_GOLDEN=1` to rewrite the stored pictures.

#![cfg(not(target_arch = "wasm32"))]

use std::f32::consts::PI;
use std::path::PathBuf;

use corrode_core::camera::{ExposureSettings, Filmback, Focus};
use corrode_core::color::{self, Display};
use corrode_core::frame::Frame;
use corrode_core::glam::{DVec3, Quat, Vec3};
use corrode_core::gpu::{self, Gpu};
use corrode_core::grade::{Encoding, Lut};
use corrode_core::render::{Exposure, PICTURE_FORMAT, RenderSettings, Renderer, ToneMapping};
use corrode_core::scene::{
    Camera, Environment, Image, Light, LightKind, Material, Node, Projection, Scene, Texture,
    Transform, Wrap,
};
use corrode_core::shapes;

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

fn render(gpu: &Gpu, scene: &Scene, settings: RenderSettings, width: u32, height: u32) -> Frame {
    let mut renderer = Renderer::new(gpu, PICTURE_FORMAT);
    let uploaded = renderer.upload(scene);
    let view = scene
        .view_from(scene.camera_nodes()[0])
        .expect("the scene has a camera");
    renderer
        .render_frame(&uploaded, &view, &settings, width, height)
        .expect("rendering succeeds")
}

/// No tone curve, so pixel values can be compared with calculations.
fn measured() -> RenderSettings {
    RenderSettings {
        tone_mapping: ToneMapping::None,
        ..RenderSettings::default()
    }
}

fn srgb(linear: f32) -> f32 {
    let encoded = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    encoded.clamp(0.0, 1.0) * 255.0
}

/// A four-metre square of matte floor seen from straight above by a camera
/// with no perspective, in a scene with no surrounding light. The picture
/// spans four metres each way, with +X to the right and -Z at the top.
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

/// What a matte, fully rough surface of the given albedo sends straight back
/// when lit head-on with `illuminance` lux and seen head-on.
///
/// With the light, the view and the surface normal all aligned, the surface
/// reflects 4% as a mirror would (spread by the roughness to 0.01 of the
/// illuminance over pi) and passes the other 96% to the matte layer.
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

fn assert_grey(pixel: [u8; 4], expected: f32, tolerance: f32, what: &str) {
    for channel in &pixel[..3] {
        assert!(
            (f32::from(*channel) - expected).abs() <= tolerance,
            "{what}: expected about {expected:.1}, got {pixel:?}"
        );
    }
    assert_eq!(pixel[3], 255, "{what}: the picture should be opaque");
}

#[test]
fn directional_light_matches_the_calculation() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    scene.add_light(sun(PI), straight_down());

    let frame = render(&gpu, &scene, measured(), 64, 64);
    let expected = srgb(head_on(0.5, PI));
    for (x, y) in [(32, 32), (5, 5), (58, 10), (10, 58)] {
        assert_grey(frame.pixel(x, y), expected, 1.5, "directional light");
    }
}

#[test]
fn meshes_without_texture_coordinates_are_lit() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    // A mesh with no texture coordinates gets the same one at every corner.
    // Some drivers mishandle that when sampling, which once left such meshes
    // black.
    for vertex in &mut scene.meshes[0].primitives[0].vertices {
        vertex.uv = [0.0, 0.0];
    }
    scene.add_light(sun(PI), straight_down());
    let frame = render(&gpu, &scene, measured(), 32, 32);
    assert_grey(
        frame.pixel(16, 16),
        srgb(head_on(0.5, PI)),
        1.5,
        "no texture coordinates",
    );
}

#[test]
fn light_at_an_angle_falls_off_with_the_cosine() {
    let Some(gpu) = open_gpu() else { return };
    // Matte only, so the comparison is not disturbed by a highlight.
    let mut scene = floor_scene(matte(0.5));
    // Sixty degrees from straight down halves the light on the floor.
    scene.add_light(
        sun(PI),
        Transform::looking_at(Vec3::new(3.0_f32.sqrt(), 1.0, 0.0), Vec3::ZERO, Vec3::Y),
    );
    let frame = render(&gpu, &scene, measured(), 64, 64);

    let mut upright = floor_scene(matte(0.5));
    upright.add_light(sun(PI * 0.5), straight_down());
    let reference = render(&gpu, &upright, measured(), 64, 64);

    // The matte layers match; the small mirror-like part differs with angle,
    // so allow a little more room.
    let angled = f32::from(frame.pixel(32, 32)[0]);
    let straight = f32::from(reference.pixel(32, 32)[0]);
    assert!((angled - straight).abs() < 6.0, "{angled} vs {straight}");
}

#[test]
fn point_light_falls_off_with_the_square_of_distance() {
    let Some(gpu) = open_gpu() else { return };
    let expected = srgb(head_on(0.5, PI));
    // Candela over distance squared gives lux: both of these put pi lux on
    // the floor directly below the light.
    for (height, candela) in [(1.0, PI), (2.0, PI * 4.0)] {
        let mut scene = floor_scene(matte(0.5));
        scene.add_light(
            Light {
                profile: None,
                name: None,
                color: [1.0; 3],
                intensity: candela,
                kind: LightKind::Point { range: None },
            },
            Transform::from_translation(Vec3::new(0.0, height, 0.0)),
        );
        let frame = render(&gpu, &scene, measured(), 65, 65);
        assert_grey(frame.pixel(32, 32), expected, 2.0, "below a point light");
        // Away from the light the floor is dimmer.
        assert!(frame.pixel(2, 2)[0] < frame.pixel(32, 32)[0]);
    }
}

#[test]
fn spot_light_is_dark_outside_its_cone() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    scene.add_light(
        Light {
            profile: None,
            name: None,
            color: [1.0; 3],
            intensity: PI * 4.0,
            kind: LightKind::Spot {
                range: None,
                inner_cone: 0.2,
                outer_cone: 0.3,
            },
        },
        Transform::looking_at(Vec3::new(0.0, 2.0, 0.0), Vec3::ZERO, Vec3::NEG_Z),
    );
    let frame = render(&gpu, &scene, measured(), 65, 65);
    assert_grey(
        frame.pixel(32, 32),
        srgb(head_on(0.5, PI)),
        2.0,
        "centre of a spot light",
    );
    // The cone reaches 2 * tan(0.3), about 0.62 metres, from the centre.
    // The corner of the picture is far outside it.
    assert_grey(frame.pixel(3, 3), 0.0, 0.5, "outside the cone");
}

#[test]
fn each_stop_of_exposure_doubles_the_light() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    scene.add_light(sun(PI / 4.0), straight_down());
    let settings = RenderSettings {
        exposure_stops: 2.0,
        ..measured()
    };
    let frame = render(&gpu, &scene, settings, 16, 16);
    assert_grey(
        frame.pixel(8, 8),
        srgb(head_on(0.5, PI)),
        1.5,
        "two stops up",
    );
}

#[test]
fn surrounding_light_on_a_matte_floor() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    // The same light from every direction, and no lamps.
    scene.environment = Environment {
        sky: [0.4; 3],
        ground: [0.4; 3],
        background: [0.0; 3],
    };
    let frame = render(&gpu, &scene, measured(), 16, 16);
    // In uniform light a matte surface returns its albedo times that light.
    // The mirror-like part adds a few percent on top.
    let value = f32::from(frame.pixel(8, 8)[0]);
    let matte_only = srgb(0.96 * 0.5 * 0.4);
    assert!(
        value >= matte_only - 1.0 && value <= srgb(0.5 * 0.4 + 0.04 * 0.4) + 3.0,
        "got {value}, matte part alone is {matte_only}"
    );
}

#[test]
fn a_sphere_casts_a_shadow_on_the_floor() {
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

    // 64 pixels across 4 metres: 16 pixels to the metre, origin at (32, 32).
    let shadowed = (32 - 16, 32);
    let lit = (32 + 16 + 8, 32);

    let frame = render(&gpu, &scene, measured(), 64, 64);
    assert_grey(
        frame.pixel(shadowed.0, shadowed.1),
        0.0,
        1.0,
        "in the shadow",
    );
    assert!(
        frame.pixel(lit.0, lit.1)[0] > 100,
        "{:?}",
        frame.pixel(lit.0, lit.1)
    );

    let without = RenderSettings {
        shadows: false,
        ..measured()
    };
    let frame = render(&gpu, &scene, without, 64, 64);
    assert!(frame.pixel(shadowed.0, shadowed.1)[0] > 100);
}

#[test]
fn base_colour_textures_tint_the_surface() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(Material {
        base_color_texture: Some(0),
        ..matte(1.0)
    });
    // Left half red, right half blue.
    scene.images.push(Image {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
    });
    scene.textures.push(Texture {
        image: 0,
        wrap_u: Wrap::ClampToEdge,
        wrap_v: Wrap::ClampToEdge,
        smooth: false,
    });
    scene.add_light(sun(PI), straight_down());

    let frame = render(&gpu, &scene, measured(), 64, 64);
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
fn see_through_surfaces_blend_over_what_is_behind() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.0));
    scene.environment.background = [0.0; 3];
    // A half-transparent white sheet above a black floor.
    let glass = scene.add_material(Material {
        base_color: [1.0, 1.0, 1.0, 0.5],
        alpha_mode: corrode_core::scene::AlphaMode::Blend,
        ..matte(1.0)
    });
    scene.add_mesh(
        shapes::plane(1.0, 1.0).with_material(glass),
        Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    scene.add_light(sun(PI), straight_down());

    let settings = RenderSettings {
        shadows: false,
        ..measured()
    };
    let frame = render(&gpu, &scene, settings, 64, 64);
    let floor = head_on(0.0, PI);
    let sheet = head_on(1.0, PI);
    assert_grey(
        frame.pixel(32, 32),
        srgb(sheet * 0.5 + floor * 0.5),
        2.0,
        "through the sheet",
    );
    assert_grey(frame.pixel(4, 4), srgb(floor), 1.5, "beside the sheet");
}

#[test]
fn pictures_that_are_too_large_are_refused() {
    let Some(gpu) = open_gpu() else { return };
    let scene = Scene::demo();
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let uploaded = renderer.upload(&scene);
    let view = scene.view_from(scene.camera_nodes()[0]).unwrap();
    let too_large = renderer.max_size() + 1;
    let error = renderer
        .render_frame(&uploaded, &view, &RenderSettings::default(), too_large, 8)
        .unwrap_err();
    assert!(error.to_string().contains("too large"), "{error}");
    assert!(
        renderer
            .render_frame(&uploaded, &view, &RenderSettings::default(), 0, 8)
            .is_err()
    );
}

/// ACEScg colours and what the ACES 1.3 "SDR Video" view shows for them on
/// an sRGB display and on a Rec.709 video display, as encoded values from 0
/// to 1.
///
/// These come from OpenColorIO 2.6 with its built-in ACES 1.3 configuration
/// (cg-config-v2.2.0_aces-v1.3_ocio-v2.4), clamped to the display's range as
/// the Academy's reference transform does.
const ACES_REFERENCE: &[([f32; 3], [f32; 3], [f32; 3])] = &[
    (
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.000213, 0.000213, 0.000213],
    ),
    (
        [0.001, 0.001, 0.001],
        [0.0, 0.0, 0.0],
        [0.000213, 0.000213, 0.000213],
    ),
    (
        [0.01, 0.01, 0.01],
        [0.012837, 0.012837, 0.012837],
        [0.056078, 0.056078, 0.056078],
    ),
    (
        [0.05, 0.05, 0.05],
        [0.12452, 0.12452, 0.12452],
        [0.170161, 0.170161, 0.170161],
    ),
    (
        [0.18, 0.18, 0.18],
        [0.355952, 0.355953, 0.355953],
        [0.389528, 0.389529, 0.389528],
    ),
    (
        [0.5, 0.5, 0.5],
        [0.647203, 0.647203, 0.647203],
        [0.665595, 0.665595, 0.665595],
    ),
    (
        [1.0, 1.0, 1.0],
        [0.811975, 0.811975, 0.811975],
        [0.821777, 0.821777, 0.821777],
    ),
    (
        [2.0, 2.0, 2.0],
        [0.903731, 0.903731, 0.903731],
        [0.90875, 0.90875, 0.90875],
    ),
    (
        [4.0, 4.0, 4.0],
        [0.955285, 0.955285, 0.955285],
        [0.957616, 0.957616, 0.957616],
    ),
    (
        [16.0, 16.0, 16.0],
        [0.999741, 0.999741, 0.999741],
        [0.999755, 0.999755, 0.999755],
    ),
    (
        [0.18, 0.02, 0.02],
        [0.400946, 0.0, 0.041214],
        [0.432176, 0.0, 0.091198],
    ),
    (
        [0.02, 0.18, 0.02],
        [0.0, 0.371857, 0.0],
        [0.0, 0.404604, 0.0],
    ),
    (
        [0.02, 0.02, 0.18],
        [0.0, 0.033814, 0.367377],
        [0.0, 0.083956, 0.400358],
    ),
    ([1.0, 0.0, 0.0], [0.959399, 0.0, 0.0], [0.961516, 0.0, 0.0]),
    ([0.0, 1.0, 0.0], [0.0, 0.849945, 0.0], [0.0, 0.857767, 0.0]),
    ([0.0, 0.0, 1.0], [0.0, 0.0, 0.852412], [0.0, 0.0, 0.860106]),
    (
        [4.0, 0.5, 0.1],
        [1.0, 0.646242, 0.229361],
        [1.0, 0.664684, 0.269537],
    ),
    (
        [0.1, 0.5, 4.0],
        [0.0, 0.672765, 0.980765],
        [0.0, 0.689824, 0.981768],
    ),
    (
        [0.4, 0.25, 0.18],
        [0.628707, 0.433075, 0.351374],
        [0.648064, 0.46263, 0.385189],
    ),
    (
        [0.118, 0.087, 0.059],
        [0.285567, 0.199348, 0.143026],
        [0.322813, 0.241088, 0.187702],
    ),
    (
        [0.6, 0.5, 0.1],
        [0.741889, 0.643461, 0.177027],
        [0.755345, 0.662048, 0.219931],
    ),
    (
        [0.05, 0.2, 0.3],
        [0.0, 0.397728, 0.502916],
        [0.0, 0.429126, 0.52883],
    ),
    (
        [0.3, 0.05, 0.25],
        [0.597251, 0.0, 0.456009],
        [0.618247, 0.0, 0.484369],
    ),
    (
        [2.0, 2.0, 0.2],
        [0.926331, 0.90574, 0.397617],
        [0.930171, 0.910654, 0.429021],
    ),
    (
        [0.01, 0.002, 0.03],
        [0.015568, 0.0, 0.079676],
        [0.060771, 0.0, 0.127655],
    ),
    (
        [0.9, 0.3, 0.0],
        [0.900891, 0.465577, 0.0],
        [0.906058, 0.493438, 0.0],
    ),
];

#[test]
fn aces_output_matches_the_reference() {
    let Some(gpu) = open_gpu() else { return };
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let rec709_from_acescg = color::rgb_from_rgb(&color::REC709, &color::AP1);

    let mut worst = 0.0_f32;
    for (acescg, srgb, rec709) in ACES_REFERENCE {
        // A surface that reflects nothing and glows with exactly this
        // colour. Materials are authored in Rec.709, so convert it back.
        let emissive = (rec709_from_acescg * DVec3::from(acescg.map(f64::from)))
            .to_array()
            .map(|value| value as f32);
        let scene = floor_scene(Material {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive,
            ..matte(0.0)
        });
        let uploaded = renderer.upload(&scene);
        let view = scene.view_from(scene.camera_nodes()[0]).unwrap();

        for (display, expected) in [(Display::Srgb, srgb), (Display::Rec709, rec709)] {
            let settings = RenderSettings {
                tone_mapping: ToneMapping::Aces,
                display,
                ..RenderSettings::default()
            };
            let frame = renderer
                .render_frame(&uploaded, &view, &settings, 8, 8)
                .unwrap();
            let pixel = frame.pixel(4, 4);
            for channel in 0..3 {
                let difference = (f32::from(pixel[channel]) - expected[channel] * 255.0).abs();
                worst = worst.max(difference);
                // Half a step of rounding plus one step of tolerance.
                assert!(
                    difference <= 1.5,
                    "{acescg:?} on {display:?}: expected {:?}, got {pixel:?}",
                    expected.map(|value| value * 255.0)
                );
            }
        }
    }
    eprintln!("largest difference from the reference: {worst:.2} of 255");
}

#[test]
fn physical_exposure_puts_a_metered_grey_card_where_it_should_be() {
    let Some(gpu) = open_gpu() else { return };
    let camera = ExposureSettings {
        t_stop: 2.8,
        shutter_seconds: 1.0 / 48.0,
        iso: 800.0,
    };
    // An 18% grey card under exactly the light a meter asks for.
    let lux = camera.metered_lux() as f32;
    let mut scene = floor_scene(matte(0.18));
    scene.add_light(sun(lux), straight_down());

    let settings = RenderSettings {
        exposure: Exposure::Physical(camera),
        ..measured()
    };
    let frame = render(&gpu, &scene, settings, 16, 16);
    let expected = head_on(0.18, lux) * camera.multiplier() as f32;
    // About 12% of the sensor's range, the standard place for middle grey:
    // 250 / 120 of the card's reflectance over pi, plus its faint sheen.
    assert!((expected - 0.1212).abs() < 0.001, "{expected}");
    assert_grey(frame.pixel(8, 8), srgb(expected), 1.5, "metered grey card");

    // One stop more sensitivity doubles what is recorded.
    let faster = RenderSettings {
        exposure: Exposure::Physical(ExposureSettings {
            iso: 1600.0,
            ..camera
        }),
        ..measured()
    };
    let frame = render(&gpu, &scene, faster, 16, 16);
    assert_grey(
        frame.pixel(8, 8),
        srgb(expected * 2.0),
        1.5,
        "one stop faster",
    );
}

#[test]
fn log_encodings_and_a_show_lut_match_the_calculation() {
    let Some(gpu) = open_gpu() else { return };
    // A matte floor sending out 0.18 of white: a grey card.
    let mut scene = floor_scene(matte(0.18));
    scene.add_light(sun(PI), straight_down());
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let uploaded = renderer.upload(&scene);
    let view = scene.view_from(scene.camera_nodes()[0]).unwrap();
    let shoot = |renderer: &mut Renderer, encoding| {
        let settings = RenderSettings {
            encoding,
            ..RenderSettings::default()
        };
        renderer
            .render_frame(&uploaded, &view, &settings, 16, 16)
            .unwrap()
            .pixel(8, 8)
    };
    for encoding in Encoding::ALL {
        if encoding == Encoding::Display {
            continue;
        }
        let expected = (encoding.encode(0.18) * 255.0) as f32;
        assert_grey(
            shoot(&mut renderer, encoding),
            expected,
            1.0,
            encoding.name(),
        );
    }

    // A show LUT that turns LogC3 grey to a chosen colour, and swaps red
    // and blue everywhere, read from a cube file's text.
    let mut text = String::from("LUT_3D_SIZE 9\n");
    for b in 0..9 {
        for g in 0..9 {
            for r in 0..9 {
                let [r, g, b] = [r, g, b].map(|step| step as f32 / 8.0);
                text += &format!("{} {} {}\n", b * 0.5, g, r * 0.25 + 0.5);
            }
        }
    }
    let lut = Lut::parse(&text).unwrap();
    renderer.set_lut(Some(&lut));
    let grey = Encoding::LogC3.encode(0.18) as f32;
    let expected = lut.apply([grey; 3]);
    let pixel = shoot(&mut renderer, Encoding::LogC3);
    for channel in 0..3 {
        let wanted = expected[channel] * 255.0;
        assert!(
            (f32::from(pixel[channel]) - wanted).abs() < 1.5,
            "channel {channel}: {pixel:?} against {expected:?}"
        );
    }
    assert!(pixel[2] > pixel[1] && pixel[1] > pixel[0], "{pixel:?}");
    // It applies to pictures for the display too, and can be taken off.
    let shown = shoot(&mut renderer, Encoding::Display);
    assert!(shown[2] > shown[0], "{shown:?}");
    renderer.set_lut(None);
    let plain = shoot(&mut renderer, Encoding::Display);
    assert_eq!(plain[0], plain[2], "{plain:?}");
}

fn srgb_to_linear(value: u8) -> f64 {
    let v = f64::from(value) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Where along a row of values the brightness first reaches `level`, in
/// pixels, found by joining neighbouring pixels with straight lines.
fn crossing(row: &[f64], level: f64) -> f64 {
    let index = row
        .windows(2)
        .position(|pair| pair[0] < level && pair[1] >= level)
        .expect("the row crosses the level");
    index as f64 + (level - row[index]) / (row[index + 1] - row[index])
}

/// The share of a disc of radius 1 that lies to the left of the line x = t.
fn disc_share(t: f64) -> f64 {
    0.5 + (t * (1.0 - t * t).sqrt() + t.asin()) / std::f64::consts::PI
}

#[test]
fn out_of_focus_blur_matches_the_thin_lens_formula() {
    let Some(gpu) = open_gpu() else { return };

    let filmback = Filmback::FULL_FRAME;
    let (width, height) = (1024_u32, 64_u32);
    let aspect = f64::from(width) / f64::from(height);

    for (focal_length_mm, f_stop, focus_m, subject_m) in [
        (100.0, 2.0, 1.0, 3.0),
        (100.0, 4.0, 1.0, 3.0),
        (50.0, 1.4, 4.0, 1.5),
        (85.0, 2.8, 2.0, 10.0),
    ] {
        let focus = Focus {
            focal_length_mm,
            f_stop,
            distance_m: focus_m,
        };

        // A glowing white sheet that fills the right half of the picture,
        // `subject_m` metres from the lens, against black. Its edge runs
        // down the middle.
        let mut scene = Scene {
            environment: Environment::BLACK,
            ..Scene::default()
        };
        let glow = scene.add_material(Material {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive: [1.0; 3],
            ..matte(0.0)
        });
        scene.add_mesh(
            shapes::plane(100.0, 100.0).with_material(glow),
            Transform {
                translation: Vec3::new(50.0, 0.0, -subject_m as f32),
                // Stand the sheet up to face the camera.
                rotation: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                scale: Vec3::ONE,
            },
        );
        scene.add_camera(
            Camera {
                name: None,
                projection: Projection::Perspective {
                    yfov: filmback.picture_vertical_fov(focal_length_mm, aspect) as f32,
                    znear: 0.05,
                },
            },
            Transform::IDENTITY,
        );

        let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
        let uploaded = renderer.upload(&scene);
        let mut view = scene.view_from(scene.camera_nodes()[0]).unwrap();
        view.lens = Some(focus.thin_lens());
        let settings = RenderSettings {
            lens_samples: 256,
            ..measured()
        };
        let frame = renderer
            .render_frame(&uploaded, &view, &settings, width, height)
            .unwrap();

        let row: Vec<f64> = (0..width)
            .map(|x| srgb_to_linear(frame.pixel(x, height / 2)[0]))
            .collect();
        assert!(row[0] < 0.01 && row[width as usize - 1] > 0.99, "edges");

        // Across a blurred edge, brightness follows the share of the lens
        // opening that can see the sheet. For a round opening the middle
        // half of that rise spans a known fraction of the blur's width.
        let quarter = {
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..60 {
                let middle = (low + high) * 0.5;
                if disc_share(middle) < 0.75 {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            low
        };
        let measured_px = (crossing(&row, 0.75) - crossing(&row, 0.25)) / quarter;

        let expected_px = focus.blur_mm(subject_m) / filmback.width_mm * f64::from(width);
        let error = (measured_px - expected_px).abs() / expected_px;
        eprintln!(
            "{focal_length_mm} mm f/{f_stop} focused at {focus_m} m, subject at {subject_m} m: \
             expected {expected_px:.2} px of blur, measured {measured_px:.2} px ({:.2}% off)",
            error * 100.0
        );
        assert!(error < 0.02, "blur is {:.1}% off", error * 100.0);

        // The edge itself does not move: half brightness stays in the middle.
        assert!((crossing(&row, 0.5) + 0.5 - f64::from(width) / 2.0).abs() < 1.0);
    }
}

#[test]
fn things_at_the_focus_distance_stay_sharp() {
    let Some(gpu) = open_gpu() else { return };
    let mut scene = floor_scene(matte(0.5));
    scene.add_light(sun(PI), straight_down());
    // A small dark square lying on the floor.
    let dark = scene.add_material(matte(0.0));
    scene.add_mesh(
        shapes::plane(1.0, 1.0).with_material(dark),
        Transform::from_translation(Vec3::new(0.0, 0.01, 0.0)),
    );
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let uploaded = renderer.upload(&scene);
    let view = scene.view_from(scene.camera_nodes()[0]).unwrap();
    let sharp = renderer
        .render_frame(&uploaded, &view, &measured(), 64, 64)
        .unwrap();

    // The camera is ten metres above the floor; focus there with a very
    // wide opening. The picture should not change.
    let mut focused = view;
    focused.lens = Some(corrode_core::camera::ThinLens {
        aperture_radius_m: 0.5,
        focus_distance_m: 9.99,
        squeeze: 1.0,
    });
    let with_lens = renderer
        .render_frame(&uploaded, &focused, &measured(), 64, 64)
        .unwrap();
    let worst = sharp
        .rgba
        .iter()
        .zip(&with_lens.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(worst <= 3, "in-focus picture changed by {worst}");

    // Focused far too close, the square's edges smear.
    let mut defocused = view;
    defocused.lens = Some(corrode_core::camera::ThinLens {
        aperture_radius_m: 0.5,
        focus_distance_m: 2.0,
        squeeze: 1.0,
    });
    let blurred = renderer
        .render_frame(&uploaded, &defocused, &measured(), 64, 64)
        .unwrap();
    assert!(blurred.pixel(32, 32)[0] > sharp.pixel(32, 32)[0] + 20);
}

/// Compare a frame with a stored picture, allowing for the small differences
/// between graphics drivers.
fn assert_matches_golden(frame: &Frame, name: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"));
    if std::env::var_os("CORRODE_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, frame.to_png().unwrap()).unwrap();
        eprintln!("wrote {}", path.display());
        return;
    }
    let bytes = std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "could not read {}: {error}. Run with CORRODE_UPDATE_GOLDEN=1 to create it.",
            path.display()
        )
    });
    let golden = Frame::from_png(&bytes).unwrap();
    assert_eq!(
        (golden.width, golden.height),
        (frame.width, frame.height),
        "{name}: size changed"
    );

    let mut total = 0u64;
    let mut far_off = 0usize;
    for (ours, theirs) in frame.rgba.iter().zip(&golden.rgba) {
        let difference = ours.abs_diff(*theirs);
        total += u64::from(difference);
        if difference > 24 {
            far_off += 1;
        }
    }
    let mean = total as f64 / frame.rgba.len() as f64;
    let far_off = far_off as f64 / frame.rgba.len() as f64;
    if mean > 1.0 || far_off > 0.01 {
        let actual =
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("corrode-{name}-actual.png"));
        std::fs::write(&actual, frame.to_png().unwrap()).unwrap();
        panic!(
            "{name} differs from the stored picture: mean difference {mean:.2} of 255, \
             {:.2}% of values far off. The new render is at {}.",
            far_off * 100.0,
            actual.display()
        );
    }
}

#[test]
fn demo_scene_matches_the_stored_picture() {
    let Some(gpu) = open_gpu() else { return };
    let scene = Scene::demo();
    let frame = render(&gpu, &scene, RenderSettings::default(), 320, 180);
    assert_matches_golden(&frame, "demo");
}

#[test]
fn moving_things_looks_the_same_as_sending_the_scene_again() {
    let Some(gpu) = open_gpu() else { return };
    let mut renderer = Renderer::new(&gpu, PICTURE_FORMAT);
    let mut scene = Scene::demo();
    // Two more of the first mesh, one of them inside out.
    let mesh = scene.nodes.iter().find_map(|node| node.mesh);
    for (x, size) in [(-1.5, 0.3), (1.5, -0.3)] {
        scene.add_node(Node {
            mesh,
            transform: Transform {
                scale: Vec3::new(size, 0.3, 0.3),
                ..Transform::from_translation(Vec3::new(x, 1.5, 0.0))
            },
            ..Node::default()
        });
    }
    let view = scene.view_from(scene.camera_nodes()[0]).unwrap();
    let settings = RenderSettings::default();
    let mut moved = renderer.upload(&scene);
    let before = renderer
        .render_frame(&moved, &view, &settings, 160, 90)
        .unwrap();

    let last = scene.nodes.len() - 1;
    scene.nodes[last].transform.translation.y = 0.8;
    scene.nodes[last].transform.scale.x = 0.5;
    scene.nodes[last - 1].transform.rotation = Quat::from_rotation_z(0.7);
    scene.lights[0].intensity *= 0.5;
    scene.environment.sky = [0.1, 0.2, 0.6];
    assert!(renderer.update(&mut moved, &scene));
    let after = renderer
        .render_frame(&moved, &view, &settings, 160, 90)
        .unwrap();
    let again = renderer.upload(&scene);
    let fresh = renderer
        .render_frame(&again, &view, &settings, 160, 90)
        .unwrap();
    assert!(after.rgba == fresh.rgba, "moved and sent again differ");
    assert!(after.rgba != before.rgba, "nothing moved");

    scene.add_node(Node::default());
    assert!(!renderer.update(&mut moved, &scene));
}
