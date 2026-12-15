//! What the viewer shows, drawn without a window.
//!
//! These need a graphics device. Without one they are skipped with a
//! note, unless `CORRODE_REQUIRE_GPU` is set, in which case they fail.

use std::collections::HashMap;

use corrode_core::frame::Frame;
use corrode_core::gpu::{self, Gpu};
use corrode_core::scene::Scene;
use corrode_film::project::{EXAMPLE, Project};
use corrode_view::hud::Layout;
use corrode_view::player::{Action, Files, Player};
use corrode_view::screen::snapshot;

fn open_gpu() -> Option<Gpu> {
    let instance = gpu::instance(None);
    match pollster::block_on(Gpu::new(&instance, None)) {
        Ok(gpu) => Some(gpu),
        Err(error) if std::env::var_os("CORRODE_REQUIRE_GPU").is_some() => {
            panic!("CORRODE_REQUIRE_GPU is set but no device could be opened: {error}")
        }
        Err(error) => {
            eprintln!("skipped: no graphics device ({error})");
            None
        }
    }
}

/// The example film with a red picture attached to shot 1B and a stub
/// with a green panel after the last shot.
fn film() -> Player {
    let mut value: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
    let shots = &mut value["sequences"][0]["scenes"][0]["shots"];
    shots[1]["references"] = serde_json::json!([{ "file": "red.png" }]);
    shots
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({ "id": "2A", "references": [{ "file": "green.png" }] }));
    let png = |color| Frame::filled(48, 20, color).to_png().unwrap();
    let files = HashMap::from([
        ("red.png".to_owned(), png([255, 0, 0])),
        ("green.png".to_owned(), png([0, 255, 0])),
    ]);
    Player::film(
        Project::from_json(&value.to_string()).unwrap(),
        Files::Held(files),
    )
}

/// Mean red, green and blue over a part of a picture.
fn mean(frame: &Frame, x: u32, y: u32, width: u32, height: u32) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for py in y..y + height {
        for px in x..x + width {
            let pixel = frame.pixel(px, py);
            for channel in 0..3 {
                sum[channel] += f64::from(pixel[channel]);
            }
        }
    }
    sum.map(|total| total / f64::from(width * height))
}

fn how_different(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let total: u64 = a
        .rgba
        .iter()
        .zip(&b.rgba)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    total as f64 / a.rgba.len() as f64
}

#[test]
fn shows_the_shot_between_the_bars() {
    let Some(gpu) = open_gpu() else { return };
    let mut player = film();
    let (width, height) = (960, 540);
    let shown = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    assert_eq!((shown.width, shown.height), (width, height));
    let layout = Layout::new(width, height, player.aspect(), true, true);
    let picture = layout.picture;

    // The picture is of something: lit, and not all one colour.
    let inside = shown.cropped(picture.x, picture.y, picture.width, picture.height);
    let [r, g, b] = mean(&inside, 0, 0, inside.width, inside.height);
    assert!(r + g + b > 60.0, "{r} {g} {b}");
    let (mut low, mut high) = (255, 0);
    for pixel in inside.rgba.as_chunks::<4>().0 {
        low = low.min(pixel[0]);
        high = high.max(pixel[0]);
    }
    assert!(high - low > 40, "{low}..{high}");

    // It is exactly what the bars-free viewer shows in a window the size
    // of the picture: the bars take room and change nothing else.
    player.hud = false;
    let alone = snapshot(&gpu, &mut player, picture.width, picture.height, 0).unwrap();
    assert_eq!(alone.rgba, inside.rgba);
    player.hud = true;

    // Above and below are the bars, and the playhead is at the start.
    assert_eq!(shown.pixel(4, 2), [24, 25, 28, 255]);
    assert_eq!(shown.pixel(4, height - 2), [24, 25, 28, 255]);
    let bar = layout.timeline.unwrap();
    assert_eq!(
        shown.pixel(bar.x, bar.y + bar.height - 1),
        [255, 255, 255, 255]
    );
    // Beside a picture narrower than its room there is black.
    let tall = snapshot(&gpu, &mut player, 400, 900, 0).unwrap();
    let narrow = Layout::new(400, 900, player.aspect(), true, true);
    assert_eq!(tall.pixel(200, narrow.picture.y - 5), [0, 0, 0, 255]);

    // Moving along the film moves the playhead and changes the picture.
    player.act(Action::NextShot);
    let next = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    assert_ne!(
        next.pixel(bar.x, bar.y + bar.height - 1),
        [255, 255, 255, 255]
    );
    let next_inside = next.cropped(picture.x, picture.y, picture.width, picture.height);
    assert!(how_different(&inside, &next_inside) > 2.0);
}

#[test]
fn lays_the_reference_over_the_shot_as_strongly_as_asked() {
    let Some(gpu) = open_gpu() else { return };
    let mut player = film();
    player.hud = false;
    player.seek_shot("1B").unwrap();
    let (width, height) = (478, 200);
    let plain = snapshot(&gpu, &mut player, width, height, 0).unwrap();

    // The red picture is the shape of the shot, so it covers all of it.
    player.set_overlay(1.0);
    let solid = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    assert_eq!(solid.pixel(10, 10), [255, 0, 0, 255]);
    assert_eq!(solid.pixel(width - 10, height - 10), [255, 0, 0, 255]);

    // Half way is half way between the two, pixel for pixel.
    player.set_overlay(0.5);
    let half = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    for (x, y) in [(10, 10), (240, 100), (400, 150)] {
        let (under, over, got) = (plain.pixel(x, y), solid.pixel(x, y), half.pixel(x, y));
        for channel in 0..3 {
            let wanted = (i32::from(under[channel]) + i32::from(over[channel])) / 2;
            assert!(
                (i32::from(got[channel]) - wanted).abs() <= 1,
                "{under:?} {got:?}"
            );
        }
    }

    // Off again, and on a shot with no reference, the picture is plain.
    player.set_overlay(0.0);
    assert_eq!(
        snapshot(&gpu, &mut player, width, height, 0).unwrap().rgba,
        plain.rgba
    );
    player.set_overlay(1.0);
    player.seek_shot("1A").unwrap();
    let other = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    assert_ne!(other.pixel(10, 10), [255, 0, 0, 255]);
}

#[test]
fn a_stub_shows_its_panel_and_looking_around_changes_the_view() {
    let Some(gpu) = open_gpu() else { return };
    let mut player = film();
    player.hud = false;
    let (width, height) = (478, 200);

    player.seek_shot("2A").unwrap();
    let panel = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    assert_eq!(panel.pixel(width / 2, height / 2), [0, 255, 0, 255]);

    player.seek_shot("1C").unwrap();
    let through = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    // Leaving the camera without moving shows the same thing.
    player.act(Action::Camera);
    let left = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    assert!(how_different(&through, &left) < 1.0);
    player.orbit().unwrap().turn(0.3, -0.1);
    let around = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    assert!(how_different(&through, &around) > 3.0);
    // And back.
    player.act(Action::Camera);
    let back = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    assert_eq!(back.rgba, through.rgba);
}

#[test]
fn the_reference_renderer_builds_up_much_the_same_picture() {
    let Some(gpu) = open_gpu() else { return };
    let mut player = film();
    player.hud = false;
    player.seek_shot("1B").unwrap();
    let (width, height) = (239, 100);
    let preview = snapshot(&gpu, &mut player, width, height, 0).unwrap();
    let traced = match snapshot(&gpu, &mut player, width, height, 24) {
        Ok(traced) => traced,
        Err(error) => {
            eprintln!("skipped: {error}");
            return;
        }
    };
    // Not the same picture, but plainly of the same thing.
    assert_ne!(traced.rgba, preview.rgba);
    assert!(how_different(&preview, &traced) < 40.0);
    let [r, g, b] = mean(&traced, 0, 0, width, height);
    assert!(r + g + b > 60.0);
    // The same samples give the same picture again.
    let again = snapshot(&gpu, &mut player, width, height, 24).unwrap();
    assert_eq!(again.rgba, traced.rgba);
}

#[test]
fn a_single_scene_fills_the_room_it_has() {
    let Some(gpu) = open_gpu() else { return };
    let mut player = Player::scene(Scene::demo());
    let shown = snapshot(&gpu, &mut player, 640, 480, 0).unwrap();
    let layout = Layout::new(640, 480, None, false, true);
    assert_eq!(layout.picture.width, 640);
    // No timeline, two buttons, and a picture with something in it.
    assert!(layout.timeline.is_none());
    let inside = shown.cropped(0, layout.picture.y, 640, layout.picture.height);
    let (mut low, mut high) = (255, 0);
    for pixel in inside.rgba.as_chunks::<4>().0 {
        low = low.min(pixel[1]);
        high = high.max(pixel[1]);
    }
    assert!(high - low > 40, "{low}..{high}");
    // Nothing at all to show is an empty card, not a failure.
    let mut empty = Player::scene(Scene::default());
    let card = snapshot(&gpu, &mut empty, 320, 240, 0).unwrap();
    assert_eq!(card.pixel(160, 100), [40, 40, 44, 255]);
}
