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

/// Write the example project into a scratch folder, after changing it.
fn example_project(name: &str, change: impl Fn(&mut Value)) -> PathBuf {
    let folder = scratch(name);
    let path = folder.join("project.json");
    let output = corrode(&["example", "--output", path.to_str().unwrap(), "--force"]);
    assert!(output.status.success());
    let mut project: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    change(&mut project);
    std::fs::write(&path, project.to_string()).unwrap();
    path
}

#[test]
fn the_example_project_validates_and_lists_its_shots() {
    let path = example_project("validate", |_| {});
    // It will not be written over unless asked.
    let again = corrode(&["example", "--output", path.to_str().unwrap(), "--json"]);
    assert!(!again.status.success());
    assert!(json(&again)["error"].as_str().unwrap().contains("--force"));

    let output = corrode(&["validate", path.to_str().unwrap(), "--json"]);
    assert!(output.status.success());
    let report = json(&output);
    assert_eq!(report["ok"], true);
    assert_eq!(report["frames"], 372);
    let shots = report["shots"].as_array().unwrap();
    assert_eq!(shots.len(), 6);
    assert_eq!(shots[2]["id"], "1C");
    assert_eq!(shots[2]["timecode"], "01:00:05:12");
    assert_eq!(shots[2]["size"], "medium-close-up");
    assert!(shots[2]["notes"][0].as_str().unwrap().contains("mm lens"));
}

#[test]
fn validate_names_what_is_wrong_and_fails() {
    let path = example_project("invalid", |project| {
        project["sequences"][0]["scenes"][0]["shots"][1]["subject"] = "MARIA".into();
        project["sets"]["diner"]["objects"][3]["size"] = serde_json::json!([4]);
    });
    let output = corrode(&["validate", path.to_str().unwrap(), "--json"]);
    assert!(!output.status.success());
    let report = json(&output);
    assert_eq!(report["ok"], false);
    let problems: Vec<&str> = report["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| problem.as_str().unwrap())
        .collect();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("shot \"1B\"") && p.contains("MARIA"))
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("\"counter\"") && p.contains("[width, height, depth]"))
    );

    // A wall put between the camera and its subject is found by the solver.
    let path = example_project("blocked", |project| {
        project["sets"]["diner"]["objects"].as_array_mut().unwrap().push(serde_json::json!(
            {"id": "screen", "type": "wall", "length": 3, "height": 2.5, "position": [0, 0, 2.5]}
        ));
    });
    let output = corrode(&["validate", path.to_str().unwrap(), "--json"]);
    assert!(!output.status.success());
    let report = json(&output);
    let problem = report["shots"][1]["problems"][0].as_str().unwrap();
    assert!(
        problem.contains("\"screen\" is between the camera and \"MARA\""),
        "{problem}"
    );
}

#[test]
fn describes_a_shot_without_rendering_it() {
    let path = example_project("describe", |_| {});
    let output = corrode(&[
        "shot",
        path.to_str().unwrap(),
        "1E",
        "--frame",
        "71",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    assert_eq!(report["shot"], "1E");
    assert_eq!(report["frame"], 71);
    assert_eq!(report["timecode"], "01:00:13:11");
    assert_eq!(report["camera"]["focal_length_mm"], 50.0);
    assert_eq!(report["subject"]["id"], "MARA");
    assert_eq!(report["subject"]["in_focus"], true);
    assert_eq!(report["exposure"]["key"], "key");
    assert!(report["picture"].is_null());
    // By the last frame the push-in has brought the camera 0.4 m closer.
    let first = json(&corrode(&["shot", path.to_str().unwrap(), "1E", "--json"]));
    let travelled = first["subject"]["distance_m"].as_f64().unwrap()
        - report["subject"]["distance_m"].as_f64().unwrap();
    assert!((travelled - 0.4).abs() < 0.01, "{travelled}");
    // MARA is in the picture and not hidden.
    let mara = report["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["id"] == "MARA")
        .unwrap();
    assert!(mara["in_picture"].as_f64().unwrap() > 0.1);

    let missing = corrode(&["shot", path.to_str().unwrap(), "9Z", "--json"]);
    assert!(
        json(&missing)["error"]
            .as_str()
            .unwrap()
            .contains("Shots: 1A, 1B")
    );
    let late = corrode(&[
        "shot",
        path.to_str().unwrap(),
        "1F",
        "--frame",
        "48",
        "--json",
    ]);
    assert!(
        json(&late)["error"]
            .as_str()
            .unwrap()
            .contains("no frame 48")
    );
}

#[test]
fn renders_a_shot_and_an_animatic() {
    if !can_render() {
        return;
    }
    let path = example_project("film", |project| {
        // Two short shots: one where a person walks, one that holds still.
        let shots = project["sequences"][0]["scenes"][0]["shots"]
            .as_array_mut()
            .unwrap();
        shots.truncate(2);
        for shot in shots {
            shot.as_object_mut().unwrap().remove("seconds");
            shot["frames"] = 3.into();
        }
    });
    let folder = path.parent().unwrap();
    let still = folder.join("still.png");
    let output = corrode(&[
        "shot",
        path.to_str().unwrap(),
        "1B",
        "--output",
        still.to_str().unwrap(),
        "--height",
        "67",
        "--dof-samples",
        "4",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    // The width keeps the project's 1920 x 804 shape.
    assert_eq!(report["picture"]["width"], 160);
    assert_eq!(report["picture"]["lens_samples"], 4);
    let frame = Frame::from_png(&std::fs::read(&still).unwrap()).unwrap();
    assert_eq!((frame.width, frame.height), (160, 67));

    let frames = folder.join("frames");
    let output = corrode(&[
        "animatic",
        path.to_str().unwrap(),
        "--output",
        frames.to_str().unwrap(),
        "--height",
        "180",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    assert_eq!(report["frames"], 6);
    assert_eq!(
        (report["width"].as_u64(), report["height"].as_u64()),
        (Some(430), Some(180))
    );
    // The walk is rendered every frame; the held shot once.
    assert_eq!(report["shots"][0]["rendered"], 3);
    assert_eq!(report["shots"][1]["rendered"], 1);
    let read = |number: u32| {
        let file = frames.join(format!("frame_{number:06}.png"));
        Frame::from_png(&std::fs::read(file).unwrap()).unwrap()
    };
    assert!(!frames.join("frame_000006.png").exists());
    // The walk changes the picture from frame to frame.
    assert!(read(0).rgba != read(2).rgba);
    // The held shot differs only where the timecode is written.
    let (a, b) = (read(3), read(5));
    let differing = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(index, _)| (index as u32 % a.width, index as u32 / a.width))
        .collect::<Vec<_>>();
    assert!(!differing.is_empty());
    assert!(
        differing.iter().all(|(x, y)| *x > 300 && *y > 165),
        "{differing:?}"
    );
}

#[test]
fn prints_the_schema() {
    let output = corrode(&["schema"]);
    assert!(output.status.success());
    let schema = json(&output);
    assert_eq!(schema["title"], "Project");
    assert!(schema["properties"]["sequences"].is_object());
}

#[test]
fn the_reference_renderer_gives_the_same_picture_for_the_same_seed() {
    if !can_render() {
        return;
    }
    let folder = scratch("reference");
    let trace = |name: &str, seed: &str| {
        let path = folder.join(name);
        let output = corrode(&[
            "render",
            "--demo",
            "-o",
            path.to_str().unwrap(),
            "--width",
            "96",
            "--height",
            "54",
            "--renderer",
            "reference",
            "--samples",
            "8",
            "--seed",
            seed,
            "--json",
        ]);
        assert!(output.status.success(), "{output:?}");
        (json(&output), std::fs::read(path).unwrap())
    };
    let (report, first) = trace("a.png", "3");
    assert_eq!(report["renderer"], "reference");
    assert_eq!(report["reference"]["samples"], 8);
    assert_eq!(report["reference"]["bounces"], 8);
    assert_eq!(report["reference"]["seed"], 3);
    assert_eq!(report["reference"]["shutter_steps"], 1);
    assert!(report["reference"]["triangles"].as_u64().unwrap() > 100);
    let frame = Frame::from_png(&first).unwrap();
    assert_eq!((frame.width, frame.height), (96, 54));
    // Something is in the picture: it is not all one colour.
    let corner = frame.pixel(0, 0);
    assert!((0..96).any(|x| frame.pixel(x, 30) != corner));

    let (_, again) = trace("b.png", "3");
    assert!(first == again, "the same seed should give the same file");
    let (_, other) = trace("c.png", "4");
    assert!(first != other, "another seed should give other noise");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn writes_scene_light_and_passes_as_exr() {
    if !can_render() {
        return;
    }
    let folder = scratch("exr");
    let path = folder.join("demo.exr");
    let render = |extra: &[&str]| {
        let mut arguments = vec![
            "render",
            "--demo",
            "-o",
            path.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "36",
            "--renderer",
            "reference",
            "--samples",
            "4",
            "--json",
        ];
        arguments.extend_from_slice(extra);
        let output = corrode(&arguments);
        assert!(output.status.success(), "{output:?}");
        (json(&output), std::fs::read(&path).unwrap())
    };
    let (report, colour_only) = render(&[]);
    // Every OpenEXR file starts with these four bytes.
    assert_eq!(colour_only[..4], [0x76, 0x2f, 0x31, 0x01]);
    assert_eq!(
        report["reference"]["channels"],
        serde_json::json!(["B", "G", "R"])
    );
    assert_eq!(
        report["reference"]["color_space"],
        "ACEScg (AP1 primaries, linear)"
    );
    let holds = |bytes: &[u8], text: &str| {
        bytes
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    };
    assert!(holds(&colour_only, "chromaticities"));
    assert!(!holds(&colour_only, "id.object"));

    let (report, with_passes) = render(&["--passes", "--exr-bits", "32"]);
    let channels: Vec<&str> = report["reference"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|channel| channel.as_str().unwrap())
        .collect();
    assert_eq!(
        channels,
        [
            "B",
            "G",
            "N.X",
            "N.Y",
            "N.Z",
            "R",
            "Z",
            "albedo.B",
            "albedo.G",
            "albedo.R",
            "id.material",
            "id.object"
        ]
    );
    assert!(holds(&with_passes, "id.object"));
    assert!(with_passes.len() > colour_only.len());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn reference_options_that_do_not_go_together_are_refused() {
    let refused = |arguments: &[&str], expected: &str| {
        let output = corrode(arguments);
        assert!(!output.status.success());
        let message = String::from_utf8_lossy(&output.stderr).into_owned()
            + &String::from_utf8_lossy(&output.stdout);
        assert!(message.contains(expected), "{message}");
    };
    refused(
        &["render", "--demo", "-o", "picture.exr"],
        "--renderer reference",
    );
    refused(
        &[
            "render",
            "--demo",
            "-o",
            "picture.png",
            "--renderer",
            "reference",
            "--passes",
        ],
        ".exr",
    );
    let project = example_project("refused", |_| {});
    refused(
        &[
            "shot",
            project.to_str().unwrap(),
            "1A",
            "-o",
            "picture.png",
            "--motion-blur",
        ],
        "--renderer reference",
    );
    std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
}

#[test]
fn traces_a_shot_with_and_without_motion_blur() {
    if !can_render() {
        return;
    }
    let project = example_project("traced-shot", |_| {});
    let folder = project.parent().unwrap().to_owned();
    // In shot 1A someone walks across the picture.
    let trace = |name: &str, samples: &str, extra: &[&str]| {
        let path = folder.join(name);
        let mut arguments = vec![
            "shot",
            project.to_str().unwrap(),
            "1A",
            "--frame",
            "30",
            "-o",
            path.to_str().unwrap(),
            "--height",
            "54",
            "--renderer",
            "reference",
            "--samples",
            samples,
            "--json",
        ];
        arguments.extend_from_slice(extra);
        let output = corrode(&arguments);
        assert!(output.status.success(), "{output:?}");
        let frame = Frame::from_png(&std::fs::read(path).unwrap()).unwrap();
        (json(&output), frame)
    };
    let (report, still) = trace("still.png", "32", &[]);
    assert_eq!(report["picture"]["renderer"], "reference");
    assert_eq!(report["picture"]["reference"]["shutter_steps"], 1);
    assert_eq!(report["picture"]["reference"]["samples"], 32);
    let (report, blurred) = trace("blurred.png", "32", &["--motion-blur"]);
    assert_eq!(report["picture"]["reference"]["shutter_steps"], 16);
    assert_eq!(report["picture"]["reference"]["samples"], 32);
    assert_eq!((still.width, still.height), (blurred.width, blurred.height));
    assert!(still.rgba != blurred.rgba);

    // Out of time: what there is so far is kept, and the report says so.
    let (report, _) = trace("hurried.png", "100000", &["--max-seconds", "0.001"]);
    let reference = &report["picture"]["reference"];
    assert_eq!(reference["samples_asked"], 100_000);
    assert!(reference["samples"].as_u64().unwrap() < 100_000);
    assert!(
        report["warnings"][0]
            .as_str()
            .unwrap()
            .contains("time ran out")
    );
    std::fs::remove_dir_all(folder).unwrap();
}
