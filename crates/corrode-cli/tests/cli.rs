//! Runs the `corrode` program as an agent would and checks what it prints.
//!
//! Tests that render need a graphics adapter. Without one they are skipped
//! with a note, unless `CORRODE_REQUIRE_GPU` is set, in which case they fail.

use std::path::PathBuf;
use std::process::{Command, Output};

use corrode_core::frame::Frame;
use serde_json::Value;

fn corrode(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_corrode"))
        .args(arguments)
        .output()
        .expect("the corrode program runs")
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "expected JSON, got {error}: {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

/// A fresh folder for one test's files.
fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("corrode-cli-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn can_render() -> bool {
    let output = corrode(&["doctor", "--json"]);
    if json(&output)["can_render"] == true {
        return true;
    }
    assert!(
        std::env::var_os("CORRODE_REQUIRE_GPU").is_none(),
        "CORRODE_REQUIRE_GPU is set but this machine cannot render"
    );
    eprintln!("skipped: this machine cannot render");
    false
}

/// A file holding one triangle, a named camera and nothing else.
fn triangle_glb() -> Vec<u8> {
    let mut json = br#"{
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [
            { "mesh": 0 },
            { "name": "wide", "camera": 0, "translation": [0.3, 0.3, 3] }
        ],
        "cameras": [{ "type": "perspective", "perspective": { "yfov": 0.6, "znear": 0.1 } }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
        "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                        "min": [0, 0, 0], "max": [1, 1, 0] }],
        "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }],
        "buffers": [{ "byteLength": 36 }]
    }"#
    .to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut binary = Vec::new();
    for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        binary.extend(value.to_le_bytes());
    }

    let total = 12 + 8 + json.len() + 8 + binary.len();
    let mut file = Vec::with_capacity(total);
    file.extend(b"glTF");
    file.extend(2u32.to_le_bytes());
    file.extend((total as u32).to_le_bytes());
    file.extend((json.len() as u32).to_le_bytes());
    file.extend(b"JSON");
    file.extend(json);
    file.extend((binary.len() as u32).to_le_bytes());
    file.extend(b"BIN\0");
    file.extend(binary);
    file
}

#[test]
fn info_reports_the_version() {
    let output = corrode(&["info", "--json"]);
    assert!(output.status.success());
    assert_eq!(json(&output)["version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn inspect_describes_a_file() {
    let folder = scratch("inspect");
    let file = folder.join("triangle.glb");
    std::fs::write(&file, triangle_glb()).unwrap();

    let output = corrode(&["inspect", file.to_str().unwrap(), "--json"]);
    assert!(output.status.success());
    let report = json(&output);
    assert_eq!(report["stats"]["triangles"], 1);
    assert_eq!(report["bounds"]["size"], serde_json::json!([1.0, 1.0, 0.0]));
    assert_eq!(report["cameras"][0]["name"], "wide");
    assert_eq!(report["cameras"][0]["index"], 0);
    assert_eq!(report["lights"], serde_json::json!([]));
}

#[test]
fn a_missing_file_is_reported_as_json() {
    let output = corrode(&["inspect", "/nowhere/missing.glb", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let error = json(&output)["error"].as_str().unwrap().to_owned();
    assert!(error.contains("/nowhere/missing.glb"), "{error}");
}

#[test]
fn renders_the_built_in_scene() {
    if !can_render() {
        return;
    }
    let folder = scratch("demo");
    let picture = folder.join("demo.png");
    let output = corrode(&[
        "render",
        "--demo",
        "--output",
        picture.to_str().unwrap(),
        "--width",
        "160",
        "--height",
        "90",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    assert_eq!(report["width"], 160);
    assert_eq!(report["height"], 90);
    assert_eq!(report["camera"]["source"], "scene");
    assert_eq!(report["warnings"], serde_json::json!([]));

    let frame = Frame::from_png(&std::fs::read(&picture).unwrap()).unwrap();
    assert_eq!((frame.width, frame.height), (160, 90));
    // The picture is not one flat colour.
    assert!(
        frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| *pixel != frame.pixel(0, 0))
    );
}

#[test]
fn renders_a_file_and_says_what_it_assumed() {
    if !can_render() {
        return;
    }
    let folder = scratch("file");
    let file = folder.join("triangle.glb");
    let picture = folder.join("triangle.png");
    std::fs::write(&file, triangle_glb()).unwrap();

    let output = corrode(&[
        "render",
        file.to_str().unwrap(),
        "-o",
        picture.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--camera",
        "wide",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    assert_eq!(report["camera"]["name"], "wide");
    assert_eq!(
        report["warnings"],
        serde_json::json!(["the scene has no lights; a default key light was added"])
    );
    assert!(picture.exists());
}

#[test]
fn an_unknown_camera_lists_the_ones_there_are() {
    let folder = scratch("camera");
    let file = folder.join("triangle.glb");
    std::fs::write(&file, triangle_glb()).unwrap();

    let output = corrode(&[
        "render",
        file.to_str().unwrap(),
        "-o",
        folder.join("never.png").to_str().unwrap(),
        "--camera",
        "tele",
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let error = json(&output)["error"].as_str().unwrap().to_owned();
    assert!(error.contains("tele") && error.contains("wide"), "{error}");
    assert!(!folder.join("never.png").exists());
}

#[test]
fn lists_filmbacks() {
    let output = corrode(&["filmbacks", "--json"]);
    assert!(output.status.success());
    let report = json(&output);
    let filmbacks = report["filmbacks"].as_array().unwrap();
    let full_frame = filmbacks
        .iter()
        .find(|entry| entry["name"] == "full-frame")
        .unwrap();
    assert_eq!(full_frame["width_mm"], 36.0);
    assert_eq!(full_frame["height_mm"], 24.0);
    assert_eq!(full_frame["default"], true);
}

#[test]
fn reports_the_lens_focus_and_exposure_it_used() {
    if !can_render() {
        return;
    }
    let folder = scratch("camera");
    let picture = folder.join("camera.png");
    let output = corrode(&[
        "render",
        "--demo",
        "--output",
        picture.to_str().unwrap(),
        "--width",
        "192",
        "--height",
        "80",
        "--filmback",
        "full-frame",
        "--focal-length",
        "50",
        "--f-stop",
        "2.8",
        "--focus-distance",
        "3",
        "--iso",
        "100",
        "--fps",
        "25",
        "--dof-samples",
        "8",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    let close = |value: &Value, expected: f64| (value.as_f64().unwrap() - expected).abs() < 1e-3;

    // A 2.4:1 picture uses the full width of the sensor and 15 mm of height.
    let lens = &report["camera"]["lens"];
    assert!(close(&lens["picture_area_mm"][1], 15.0));
    assert!(close(&lens["horizontal_fov_degrees"], 39.5978));

    // Depth of field for the circle of confusion it reports (diagonal / 1500).
    let focus = &report["camera"]["focus"];
    assert!(close(&focus["circle_of_confusion_mm"], 0.028844));
    assert!(close(&focus["near_m"], 2.7390));
    assert!(close(&focus["far_m"], 3.3166));
    assert_eq!(focus["lens_samples"], 8);

    // f/2.8 at 1/50 s and ISO 100.
    let exposure = &report["exposure"];
    assert_eq!(exposure["mode"], "physical");
    assert!(close(&exposure["shutter_seconds"], 0.02));
    assert!(close(&exposure["ev100"], (2.8_f64 * 2.8 * 50.0).log2()));
    assert_eq!(report["tone_mapping"], "aces");
    assert_eq!(report["display"], "srgb");
}

#[test]
fn camera_settings_that_do_not_add_up_are_refused() {
    let folder = scratch("refused");
    let picture = folder.join("refused.png");
    let picture = picture.to_str().unwrap();
    for (arguments, expected) in [
        (vec!["--iso", "800"], "--t-stop"),
        (vec!["--filmback", "imaxx"], "super-35"),
        (
            vec![
                "--focal-length",
                "50",
                "--f-stop",
                "2",
                "--focus-distance",
                "0.04",
            ],
            "cannot focus as close",
        ),
    ] {
        let mut all = vec!["render", "--demo", "--output", picture, "--json"];
        all.extend(arguments);
        let output = corrode(&all);
        assert!(!output.status.success());
        let error = json(&output)["error"].as_str().unwrap().to_owned();
        assert!(error.contains(expected), "{error}");
    }
    assert!(!std::path::Path::new(picture).exists());
}
