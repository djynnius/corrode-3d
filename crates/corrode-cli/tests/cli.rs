//! Runs the `corrode` program as an agent would and checks what it prints.
//!
//! Tests that render need a graphics adapter. Without one they are skipped
//! with a note, unless `CORRODE_REQUIRE_GPU` is set, in which case they fail.

use std::path::{Path, PathBuf};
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
    // A close-up takes in her head and shoulders: a small part of her.
    let share = mara["in_picture"].as_f64().unwrap();
    assert!(share > 0.05 && share < 0.3, "{share}");
    assert_eq!(mara["hidden"], 0.0);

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

    // As an EXR it can hold each light's own picture and, with the other
    // passes, how far each pixel moves by the next frame.
    let layered = folder.join("layered.exr");
    let output = corrode(&[
        "shot",
        project.to_str().unwrap(),
        "1A",
        "--frame",
        "30",
        "-o",
        layered.to_str().unwrap(),
        "--height",
        "54",
        "--renderer",
        "reference",
        "--samples",
        "4",
        "--passes",
        "--light-passes",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    let channels: Vec<&str> = report["picture"]["reference"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|channel| channel.as_str().unwrap())
        .collect();
    for wanted in [
        "R",
        "Z",
        "motion.X",
        "motion.Y",
        "light.key.R",
        "light.pendant.G",
        "light.window.B",
        "light.surroundings.R",
    ] {
        assert!(
            channels.contains(&wanted),
            "{wanted} is not in {channels:?}"
        );
    }
    // Three colours, the nine passes, two of motion, and four lights' worth.
    assert_eq!(channels.len(), 3 + 9 + 2 + 4 * 3);
    let refused = corrode(&[
        "shot",
        project.to_str().unwrap(),
        "1A",
        "-o",
        folder.join("no.png").to_str().unwrap(),
        "--renderer",
        "reference",
        "--light-passes",
    ]);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("--light-passes are stored in an EXR")
    );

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

#[test]
fn the_preview_blurs_what_moves_by_the_shutter_angle() {
    if !can_render() {
        return;
    }
    // A white post crosses a dark room at four metres a second, seen
    // side on from five metres away.
    let make = |name: &str, shutter: f64| {
        let folder = scratch(name);
        let project = folder.join("film.json");
        let text = serde_json::json!({
            "corrode": 1, "name": "Blur", "frame_rate": "24",
            "picture": {"width": 480, "height": 270},
            "camera": {"filmback": "super-35", "lens_mm": 35, "shutter_angle": shutter},
            "sets": {"room": {
                "surroundings": {"sky": [0, 0, 0], "ground": [0, 0, 0], "background": [0, 0, 0]},
                "objects": [
                    {"id": "floor", "type": "floor", "size": [20, 20], "color": [0.02, 0.02, 0.02]},
                    {"id": "post", "type": "box", "size": [0.2, 2, 0.2], "color": [0.9, 0.9, 0.9]}
                ],
                "lights": [{"id": "sun", "type": "sun", "position": [0, 4, 6], "lux": 3}]
            }},
            "sequences": [{"name": "a", "scenes": [{"name": "1", "set": "room", "shots": [
                {"id": "1", "seconds": 1,
                 "camera": {"position": [0, 1, 5], "look_at": [0, 1, 0]},
                 "action": [{"object": "post", "position": {"keys": [
                     {"frame": 0, "value": [-2, 0, 0]}, {"frame": 24, "value": [2, 0, 0]}]}}]},
                {"id": "2", "seconds": 1,
                 "camera": {"position": [0, 1, 5], "look_at": [0, 1, 0]}}
            ]}]}]
        });
        std::fs::write(&project, text.to_string()).unwrap();
        (folder, project)
    };
    let render = |project: &Path, shot: &str, extra: &[&str]| {
        let path = project.with_file_name(format!("{shot}{}.png", extra.len()));
        let mut arguments = vec![
            "shot",
            project.to_str().unwrap(),
            shot,
            "--frame",
            "12",
            "-o",
            path.to_str().unwrap(),
            "--json",
        ];
        arguments.extend_from_slice(extra);
        let output = corrode(&arguments);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(json(&output)["picture"]["renderer"], "preview");
        Frame::from_png(&std::fs::read(path).unwrap()).unwrap()
    };
    // How many pixels across the middle row the post lights at all, and
    // how bright the brightest of them is.
    let streak = |frame: &Frame| {
        let row = (frame.height / 2) as usize * frame.width as usize;
        let values: Vec<u8> = (0..frame.width as usize)
            .map(|x| frame.rgba[(row + x) * 4])
            .collect();
        let lit = values.iter().filter(|value| **value > 12).count();
        (lit, *values.iter().max().unwrap())
    };

    let (folder, project) = make("preview-blur", 180.0);
    let (sharp_width, sharp_peak) = streak(&render(&project, "1", &[]));
    let (blur_width, blur_peak) = streak(&render(&project, "1", &["--motion-blur"]));
    // At 180 degrees the shutter is open for 1/48 s, in which the post
    // goes a twelfth of a metre: 12 pixels of this picture, on top of
    // its own 27.
    assert!((26..=29).contains(&sharp_width), "{sharp_width}");
    assert!(
        (37..=42).contains(&blur_width),
        "{blur_width} against {sharp_width}"
    );
    // Its middle is covered the whole time, so it is as bright as ever.
    assert!(
        blur_peak.abs_diff(sharp_peak) <= 2,
        "{blur_peak} {sharp_peak}"
    );
    // Nothing moves in shot 2, so asking for blur changes nothing.
    assert!(render(&project, "2", &[]).rgba == render(&project, "2", &["--motion-blur"]).rgba);
    std::fs::remove_dir_all(folder).unwrap();

    // A narrower shutter blurs less: 45 degrees is a quarter of the time.
    let (folder, project) = make("preview-blur-45", 45.0);
    let (narrow_width, _) = streak(&render(&project, "1", &["--motion-blur"]));
    assert!(
        (29..=33).contains(&narrow_width),
        "{narrow_width} against {sharp_width}"
    );

    // An animatic can be blurred too.
    let frames = folder.join("frames");
    let output = corrode(&[
        "animatic",
        project.to_str().unwrap(),
        "-o",
        frames.to_str().unwrap(),
        "--height",
        "90",
        "--motion-blur",
        "--no-burn-in",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["shots"][0]["rendered"], 24);
    assert_eq!(report["shots"][1]["rendered"], 1);
    // One shot can be made again on its own; the rest is left alone.
    let kept = std::fs::read(frames.join("frame_000012.png")).unwrap();
    std::fs::remove_file(frames.join("frame_000030.png")).unwrap();
    let output = corrode(&[
        "animatic",
        project.to_str().unwrap(),
        "-o",
        frames.to_str().unwrap(),
        "--height",
        "90",
        "--no-burn-in",
        "--shot",
        "2",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let again = json(&output);
    assert_eq!(again["shots"].as_array().unwrap().len(), 1);
    assert_eq!(again["shots"][0]["id"], "2");
    assert!(frames.join("frame_000030.png").exists());
    assert_eq!(
        std::fs::read(frames.join("frame_000012.png")).unwrap(),
        kept
    );
    let blurred =
        Frame::from_png(&std::fs::read(frames.join("frame_000012.png")).unwrap()).unwrap();
    let (width, _) = streak(&blurred);
    assert!((9..=12).contains(&width), "{width}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn daylight_a_measured_lamp_an_anamorphic_lens_and_a_rig_work_together() {
    // Where the sun is needs no graphics.
    let output = corrode(&[
        "sun",
        "--latitude",
        "34.05",
        "--longitude=-118.25",
        "--date",
        "2026-09-15",
        "--time",
        "17:40",
        "--utc-offset=-7",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let sun = json(&output);
    let (bearing, up) = (
        sun["azimuth_deg"].as_f64().unwrap(),
        sun["elevation_deg"].as_f64().unwrap(),
    );
    assert!(
        (255.0..270.0).contains(&bearing) && (10.0..20.0).contains(&up),
        "{sun}"
    );
    assert!(sun["sun_lux"].as_f64().unwrap() > 30_000.0);
    assert_eq!(sun["surroundings"]["sun"]["utc_offset"], -7.0);

    let project = example_project("depth", |project| {
        project["camera"]["squeeze"] = 2.into();
        project["camera"]["iso"] = 100.into();
        project["camera"]["t_stop"] = 8.into();
        project["sets"]["diner"]["surroundings"] = sun["surroundings"].clone();
        project["sets"]["diner"]["lights"][1] = serde_json::json!({
            "id": "pendant", "type": "point", "position": [0, 2.4, 0.5], "ies": "lamp.ies",
        });
        let shots = &mut project["sequences"][0]["scenes"][0]["shots"];
        // 1E pushes in 0.4 m: fine on a dolly, not on sticks.
        shots[4]["rig"] = serde_json::json!({ "type": "dolly" });
        shots[5]["rig"] = serde_json::json!({ "type": "handheld" });
    });
    let folder = project.parent().unwrap().to_owned();
    std::fs::write(
        folder.join("lamp.ies"),
        "IESNA:LM-63-2002\nTILT=NONE\n1 -1 1 3 1 1 2 0 0 0\n1 1 0\n0 60 90\n0\n900 0 0\n",
    )
    .unwrap();
    // A shot with problems is still described, and fails.
    let describe = |shot: &str, fine: bool| {
        let output = corrode(&["shot", project.to_str().unwrap(), shot, "--json"]);
        assert_eq!(output.status.success(), fine, "{output:?}");
        json(&output)
    };
    let pushed = describe("1E", true);
    assert_eq!(pushed["camera"]["squeeze"], 2.0);
    assert_eq!(pushed["problems"], serde_json::json!([]));
    let notes = pushed["notes"].to_string();
    assert!(notes.contains("on a dolly: 0.40 m of track"), "{notes}");
    // The sun is there to be metered, low in the west behind the side
    // wall, which shades her from it.
    let sunlight = pushed["exposure"]["lights"]
        .as_array()
        .unwrap()
        .iter()
        .find(|light| light["id"] == "sun")
        .unwrap_or_else(|| panic!("{}", pushed["exposure"]));
    assert_eq!(sunlight["lux"], 0.0);
    assert!(pushed["exposure"]["ambient_lux"].as_f64().unwrap() > 1000.0);

    // The same push on a tripod is a problem, and validate says so too.
    let mut text: Value =
        serde_json::from_str(&std::fs::read_to_string(&project).unwrap()).unwrap();
    text["sequences"][0]["scenes"][0]["shots"][4]["rig"]["type"] = "tripod".into();
    std::fs::write(&project, text.to_string()).unwrap();
    let problems = describe("1E", false)["problems"].to_string();
    assert!(
        problems.contains("a tripod stays where it is"),
        "{problems}"
    );

    if can_render() {
        let picture = folder.join("1F.png");
        let output = corrode(&[
            "shot",
            project.to_str().unwrap(),
            "1F",
            "-o",
            picture.to_str().unwrap(),
            "--height",
            "90",
            "--json",
        ]);
        assert!(output.status.success(), "{output:?}");
        let frame = Frame::from_png(&std::fs::read(picture).unwrap()).unwrap();
        // The picture keeps its shape: the squeeze is the lens's, not
        // the picture's.
        assert_eq!((frame.width, frame.height), (215, 90));
    }
    // A lamp file that is missing is named.
    std::fs::remove_file(folder.join("lamp.ies")).unwrap();
    let output = corrode(&["shot", project.to_str().unwrap(), "1F", "--json"]);
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("light \\\"pendant\\\": lamp.ies: cannot be read"),
        "{message}"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn patches_a_project_and_says_which_shots_changed() {
    let project = example_project("patched", |_| {});
    let folder = project.parent().unwrap().to_owned();
    let patch = |arguments: &[&str]| {
        let mut all = vec!["patch", project.to_str().unwrap()];
        all.extend_from_slice(arguments);
        all.push("--json");
        corrode(&all)
    };
    let before = std::fs::read_to_string(&project).unwrap();

    // A dry run says what would happen and writes nothing.
    let ops = r#"[{"op": "replace", "path": "/sequences/0/scenes/0/shots/@1C/size", "value": "close-up"}]"#;
    let output = patch(&["--ops", ops, "--dry-run"]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["changed"], serde_json::json!(["1C"]));
    assert_eq!(report["saved"], false);
    assert_eq!(std::fs::read_to_string(&project).unwrap(), before);

    // From a file, for real, with a still of what changed.
    let file = folder.join("change.json");
    std::fs::write(
        &file,
        r#"[
            {"op": "replace", "path": "/sequences/0/scenes/0/shots/@1C/size", "value": "close-up"},
            {"op": "replace", "path": "/sequences/0/scenes/0/shots/@1E/seconds", "value": 5},
            {"op": "add", "path": "/sequences/0/scenes/0/shots/-", "value":
                {"id": "1G", "subject": "cup", "size": "insert", "seconds": 2}}
        ]"#,
    )
    .unwrap();
    let stills = folder.join("stills");
    let mut arguments = vec![file.to_str().unwrap().to_owned()];
    if can_render() {
        arguments.extend(["--render".to_owned(), stills.to_str().unwrap().to_owned()]);
        arguments.extend(["--height".to_owned(), "90".to_owned()]);
    }
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let output = patch(&arguments);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["operations"], 3);
    assert_eq!(report["changed"], serde_json::json!(["1C", "1E"]));
    assert_eq!(report["added"], serde_json::json!(["1G"]));
    assert_eq!(report["retimed"], true);
    assert_eq!(report["saved"], true);
    assert_eq!(report["problems"], serde_json::json!([]));
    if can_render() {
        let rendered: Vec<&str> = report["rendered"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| file.as_str().unwrap())
            .collect();
        assert_eq!(rendered.len(), 3);
        for (file, id) in rendered.iter().zip(["1C", "1E", "1G"]) {
            assert!(file.ends_with(&format!("{id}.png")), "{file}");
            let frame = Frame::from_png(&std::fs::read(file).unwrap()).unwrap();
            assert_eq!(frame.height, 90);
        }
    }
    // The file holds the change, in the order it was written in.
    let after: Value = serde_json::from_str(&std::fs::read_to_string(&project).unwrap()).unwrap();
    let shots = &after["sequences"][0]["scenes"][0]["shots"];
    assert_eq!(shots[2]["size"], "close-up");
    assert_eq!(shots[6]["id"], "1G");
    let was: Value = serde_json::from_str(&before).unwrap();
    assert_eq!(
        after.as_object().unwrap().keys().collect::<Vec<_>>(),
        was.as_object().unwrap().keys().collect::<Vec<_>>()
    );
    assert!(
        corrode(&["validate", project.to_str().unwrap()])
            .status
            .success()
    );

    // A change that makes a shot impossible is saved, and said.
    let ops = r#"[{"op": "replace", "path": "/sets/diner/objects/@counter/position", "value": [0, 0, 2.5]},
                 {"op": "replace", "path": "/sets/diner/objects/@counter/size", "value": [4, 3, 3]}]"#;
    let report = json(&patch(&["--ops", ops, "--dry-run"]));
    let problems = report["problems"].to_string();
    assert!(problems.contains("counter"), "{problems}");

    // A patch that does not apply, or leaves no sound project, changes
    // nothing.
    let saved = std::fs::read_to_string(&project).unwrap();
    for (ops, expected) in [
        (
            r#"[{"op": "remove", "path": "/sets/diner/objects/@mug"}]"#,
            "has nothing called \\\"mug\\\"",
        ),
        (
            r#"[{"op": "remove", "path": "/sets/diner/objects/@MARA"}]"#,
            "the project would not be sound",
        ),
        ("[{", "the patch is not JSON"),
    ] {
        let output = patch(&["--ops", ops]);
        assert!(!output.status.success());
        let message = String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr);
        assert!(message.contains(expected), "{message}");
        assert_eq!(std::fs::read_to_string(&project).unwrap(), saved);
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn writes_pictures_as_camera_log_and_through_a_show_lut() {
    let project = example_project("grade", |_| {});
    let folder = project.parent().unwrap().to_owned();
    let shoot = |name: &str, more: &[&str]| {
        let picture = folder.join(name);
        let mut args = vec![
            "shot",
            project.to_str().unwrap(),
            "1B",
            "--height",
            "90",
            "-o",
        ];
        args.push(picture.to_str().unwrap());
        args.extend(more);
        let output = corrode(&args);
        assert!(output.status.success(), "{output:?}");
        Frame::from_png(&std::fs::read(&picture).unwrap()).unwrap()
    };
    let mean = |picture: &Frame| {
        let mut sum = [0.0f64; 3];
        for pixel in picture.rgba.as_chunks::<4>().0 {
            for channel in 0..3 {
                sum[channel] += f64::from(pixel[channel]);
            }
        }
        sum.map(|total| total / f64::from(picture.width * picture.height))
    };
    let spread = |picture: &Frame| {
        let (mut low, mut high) = (255u8, 0u8);
        for pixel in picture.rgba.as_chunks::<4>().0 {
            low = low.min(pixel[1]);
            high = high.max(pixel[1]);
        }
        high - low
    };
    // Log is flat: black sits well up from zero and nothing nears white.
    let plain = shoot("plain.png", &[]);
    let log = shoot("log.png", &["--encoding", "logc3"]);
    assert!(
        spread(&log) < spread(&plain),
        "{} {}",
        spread(&log),
        spread(&plain)
    );
    let darkest = log
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[1])
        .min()
        .unwrap();
    assert!(
        darkest >= 23,
        "LogC3 black is 0.0928, or 23 of 255; got {darkest}"
    );

    // A show LUT that keeps only red, written beside the project.
    let mut cube = String::from("TITLE \"red only\"\nLUT_3D_SIZE 2\n");
    for index in 0..8 {
        cube += &format!("{} 0 0\n", index & 1);
    }
    std::fs::write(folder.join("show.cube"), &cube).unwrap();
    let red = shoot(
        "red.png",
        &["--lut", folder.join("show.cube").to_str().unwrap()],
    );
    let [r, g, b] = mean(&red);
    assert!(r > 10.0 && g == 0.0 && b == 0.0, "{r} {g} {b}");
    assert!((r - mean(&plain)[0]).abs() < 1.0);

    // The project can say both, and the command line overrides it.
    let text = std::fs::read_to_string(&project).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    value["look"] = serde_json::json!({ "encoding": "logc3", "lut": "show.cube" });
    std::fs::write(&project, value.to_string()).unwrap();
    let both = shoot("both.png", &[]);
    let [r, g, b] = mean(&both);
    assert!(
        (r - mean(&log)[0]).abs() < 1.0 && g == 0.0 && b == 0.0,
        "{r} {g} {b}"
    );
    let shown = shoot("shown.png", &["--encoding", "display"]);
    assert!((mean(&shown)[0] - mean(&red)[0]).abs() < 1.0);

    // A table that cannot be read, and an encoding nobody makes.
    std::fs::write(folder.join("show.cube"), "LUT_1D_SIZE 4\n").unwrap();
    let output = corrode(&[
        "shot",
        project.to_str().unwrap(),
        "1B",
        "-o",
        folder.join("x.png").to_str().unwrap(),
    ]);
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        said.contains("show.cube") && said.contains("only 3D tables"),
        "{said}"
    );
    value["look"] = serde_json::json!({ "encoding": "cineon" });
    std::fs::write(&project, value.to_string()).unwrap();
    let output = corrode(&["validate", project.to_str().unwrap()]);
    let said = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(
        said.contains("look.encoding: \"cineon\" is not one of display, acescct, logc3"),
        "{said}"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn lights_a_scene_and_a_set_by_a_panorama() {
    let folder = scratch("hdri");
    // Warm and bright to the left (-X), dark elsewhere.
    let (width, height) = (64u32, 32u32);
    let pixels: Vec<[f32; 3]> = (0..width * height)
        .map(|index| {
            if (8..24).contains(&(index % width)) {
                [6.0, 3.0, 1.0]
            } else {
                [0.02; 3]
            }
        })
        .collect();
    let panorama = folder.join("left.hdr");
    std::fs::write(
        &panorama,
        corrode_core::sky::write_hdr(width, height, &pixels),
    )
    .unwrap();

    // The demo scene by that light alone: no default lamp is added, and
    // the picture is warm.
    let picture = folder.join("demo.png");
    let output = corrode(&[
        "render",
        "--demo",
        "-o",
        picture.to_str().unwrap(),
        "--width",
        "96",
        "--height",
        "64",
        "--hdri",
        panorama.to_str().unwrap(),
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    assert!(json(&output)["warnings"].as_array().unwrap().is_empty());
    let mean = |path: &Path| {
        let frame = Frame::from_png(&std::fs::read(path).unwrap()).unwrap();
        let mut sum = [0.0f64; 3];
        for pixel in frame.rgba.as_chunks::<4>().0 {
            for channel in 0..3 {
                sum[channel] += f64::from(pixel[channel]);
            }
        }
        sum.map(|total| total / f64::from(frame.width * frame.height))
    };
    let [r, _, b] = mean(&picture);
    assert!(r > b * 1.3 && r > 20.0, "{r} {b}");
    // The reference renderer agrees on how bright and how warm.
    let traced = folder.join("traced.png");
    let output = corrode(&[
        "render",
        "--demo",
        "-o",
        traced.to_str().unwrap(),
        "--width",
        "96",
        "--height",
        "64",
        "--hdri",
        panorama.to_str().unwrap(),
        "--renderer",
        "reference",
        "--samples",
        "48",
    ]);
    assert!(output.status.success(), "{output:?}");
    let [tr, _, tb] = mean(&traced);
    assert!(tr > tb * 1.3, "{tr} {tb}");
    assert!((tr - r).abs() < r * 0.35, "preview {r}, reference {tr}");

    // In a project it belongs to a set's surroundings, and the meter
    // reads it: Mara, facing the bright side, gets more than Joe.
    let project = example_project("hdri-film", |_| {});
    let beside = project.parent().unwrap();
    std::fs::copy(&panorama, beside.join("left.hdr")).unwrap();
    let text = std::fs::read_to_string(&project).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    value["sets"]["diner"]["surroundings"] =
        serde_json::json!({ "hdri": { "file": "left.hdr", "strength": 0.5 } });
    value["sets"]["diner"]["lights"] = serde_json::json!([]);
    std::fs::write(&project, value.to_string()).unwrap();
    let still = beside.join("1B.png");
    let output = corrode(&[
        "shot",
        project.to_str().unwrap(),
        "1B",
        "--height",
        "90",
        "-o",
        still.to_str().unwrap(),
        "--json",
    ]);
    let report = json(&output);
    assert!(
        report["exposure"]["ambient_lux"].as_f64().unwrap() > 0.5,
        "{report}"
    );
    let [r, _, b] = mean(&still);
    assert!(r > b, "{r} {b}");

    // A file that is not there is named.
    value["sets"]["diner"]["surroundings"]["hdri"]["file"] = "gone.hdr".into();
    std::fs::write(&project, value.to_string()).unwrap();
    let output = corrode(&["shot", project.to_str().unwrap(), "1B"]);
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        said.contains("surroundings.hdri: could not read gone.hdr"),
        "{said}"
    );
    std::fs::remove_dir_all(beside).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn checks_that_a_scene_cuts_together() {
    // The example film holds to its line.
    let project = example_project("continuity", |_| {});
    let output = corrode(&[
        "continuity",
        project.to_str().unwrap(),
        "--strict",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["issues"], 0);
    let scene = &report["scenes"][0];
    assert_eq!(scene["line"], serde_json::json!(["MARA", "JOE"]));
    assert_eq!(scene["sides"][2]["shot"], "1C");
    assert_eq!(scene["sides"][2]["side"], scene["sides"][3]["side"]);
    assert_eq!(scene["sides"][5]["side"], "on the line");

    // Take the reverse over the wrong shoulder, and leave Mara sitting
    // where the shot before had her standing.
    let text = std::fs::read_to_string(&project).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    let shots = &mut value["sequences"][0]["scenes"][0]["shots"];
    shots[3]["thirds"] = "left".into();
    shots[4]["action"] = serde_json::json!([{ "object": "MARA", "pose": "sitting" }]);
    std::fs::write(&project, value.to_string()).unwrap();
    let output = corrode(&["continuity", project.to_str().unwrap(), "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    let issues = report["scenes"][0]["issues"].as_array().unwrap();
    let kinds: Vec<&str> = issues
        .iter()
        .map(|issue| issue["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"line") && kinds.contains(&"pose"),
        "{kinds:?}"
    );
    assert_eq!(report["issues"], issues.len());
    let line = issues.iter().find(|issue| issue["kind"] == "line").unwrap();
    assert_eq!(line["shots"], serde_json::json!(["1C", "1D"]));
    // Strict makes that a failure; a scene that is not there is named.
    let strict = corrode(&["continuity", project.to_str().unwrap(), "--strict"]);
    assert!(!strict.status.success());
    let text = String::from_utf8_lossy(&strict.stdout).into_owned();
    assert!(text.contains("will not cut together"), "{text}");
    let missing = corrode(&["continuity", project.to_str().unwrap(), "--scene", "9"]);
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("there is no scene \"9\". Scenes: 1.")
    );
    std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
}

/// A storyboard sheet: paper with framed panels in rows, each with a
/// figure drawn in it.
fn storyboard(columns: u32, rows: u32) -> Frame {
    let mut sheet = Frame::filled(1200, 800, [236, 234, 228]);
    let (w, h) = (1000 / columns - 60, 640 / rows - 80);
    for row in 0..rows {
        for column in 0..columns {
            let (x, y) = (100 + column * (1000 / columns), 80 + row * (640 / rows));
            sheet.paste(&Frame::filled(w, h, [30, 30, 30]), x, y);
            sheet.paste(&Frame::filled(w - 8, h - 8, [236, 234, 228]), x + 4, y + 4);
            sheet.paste(
                &Frame::filled(w / 6, h / 2, [110, 110, 110]),
                x + w / 3 + column * 10,
                y + h / 3,
            );
        }
    }
    sheet
}

#[test]
fn turns_a_storyboard_sheet_into_shots_with_their_panels() {
    let folder = scratch("storyboard");
    let sheet = folder.join("board.png");
    std::fs::write(&sheet, storyboard(3, 2).to_png().unwrap()).unwrap();
    let project = folder.join("film.json");

    let output = corrode(&[
        "shotlist",
        "images",
        sheet.to_str().unwrap(),
        "--project",
        project.to_str().unwrap(),
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["scene"], "Scene 1");
    assert_eq!(
        report["shots_added"],
        serde_json::json!(["1", "2", "3", "4", "5", "6"])
    );
    assert_eq!(report["warnings"], serde_json::json!([]));
    let panels = report["sheets"][0]["panels"].as_array().unwrap();
    assert_eq!(report["sheets"][0]["method"], "found");
    assert_eq!(panels.len(), 6);
    // Reading order: the second panel is to the right of the first, the
    // fourth is below it.
    assert!(panels[1]["x"].as_u64() > panels[0]["x"].as_u64());
    assert!(panels[3]["y"].as_u64().unwrap() > panels[0]["y"].as_u64().unwrap() + 100);
    for panel in panels {
        let picture =
            Frame::from_png(&std::fs::read(panel["file"].as_str().unwrap()).unwrap()).unwrap();
        assert!(picture.width.abs_diff(273) < 12 && picture.height.abs_diff(240) < 12);
    }
    assert!(std::path::Path::new(report["sheets"][0]["overview"].as_str().unwrap()).is_file());

    // The project was made, with a stub for each panel that points at it
    // from the project's own folder.
    let written: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    let shots = written["sequences"][0]["scenes"][0]["shots"]
        .as_array()
        .unwrap();
    assert_eq!(shots.len(), 6);
    assert_eq!(
        shots[2],
        serde_json::json!({ "id": "3", "references": [{ "file": "references/board-03.png" }] })
    );
    // It is sound, and says what each stub still needs.
    let checked = json(&corrode(&["validate", project.to_str().unwrap(), "--json"]));
    assert_eq!(checked["shots"].as_array().unwrap().len(), 6);
    assert!(
        checked["problems"][0]
            .as_str()
            .unwrap()
            .contains("needs a \"subject\"")
    );

    // A second sheet carries on from where the first left off, in a
    // scene of its own, divided as told.
    let output = corrode(&[
        "shotlist",
        "images",
        sheet.to_str().unwrap(),
        "--project",
        project.to_str().unwrap(),
        "--scene",
        "Chase",
        "--rows",
        "1",
        "--columns",
        "2",
        "--json",
    ]);
    let report = json(&output);
    assert_eq!(report["shots_added"], serde_json::json!(["7", "8"]));
    assert_eq!(report["sheets"][0]["method"], "grid");
    assert_eq!(report["sheets"][0]["panels"][1]["x"], 600);
    let written: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    assert_eq!(written["sequences"][0]["scenes"][1]["name"], "Chase");

    // A blank sheet has nothing to find, and says what to do about it.
    let blank = folder.join("blank.png");
    std::fs::write(
        &blank,
        Frame::filled(400, 300, [240, 240, 240]).to_png().unwrap(),
    )
    .unwrap();
    let output = corrode(&[
        "shotlist",
        "images",
        blank.to_str().unwrap(),
        "-o",
        folder.join("split").to_str().unwrap(),
        "--json",
    ]);
    let report = json(&output);
    assert_eq!(report["project"], Value::Null);
    assert!(
        report["warnings"][0]
            .as_str()
            .unwrap()
            .contains("--rows and --columns")
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn reads_a_shot_list_table_into_a_project() {
    let project = example_project("shot-list", |_| {});
    let folder = project.parent().unwrap().to_owned();
    let list = folder.join("list.csv");
    std::fs::write(
        &list,
        "Shot,Scene,Size,Angle,Lens,Move,Description,Duration,Character\n\
         2A,1,MCU,Eye level,50mm,Push in,Mara looks up,3s,Mara\n\
         2B,1,Two shot,,35,Handheld,They argue,0:06,\n\
         3A,Street,WS,High,24,Static,\"Outside, later\",4,\n",
    )
    .unwrap();
    let before = std::fs::read(&project).unwrap();
    let output = corrode(&[
        "shotlist",
        "data",
        list.to_str().unwrap(),
        "--project",
        project.to_str().unwrap(),
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["shots_added"], serde_json::json!(["2A", "2B", "3A"]));
    assert_eq!(report["scenes"], serde_json::json!(["1", "Street"]));
    let warnings: Vec<&str> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning.as_str().unwrap())
        .collect();
    assert!(
        warnings.iter().any(|w| w.contains("the size \"Two shot\"")),
        "{warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("the move \"Handheld\"")),
        "{warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("how far the push-in goes")),
        "{warnings:?}"
    );

    let written: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    let scenes = written["sequences"][0]["scenes"].as_array().unwrap();
    // The first two joined the scene that was there; the third made one.
    let shots = scenes[0]["shots"].as_array().unwrap();
    assert_eq!(shots.len(), 8);
    assert_eq!(
        shots[6],
        serde_json::json!({
            "id": "2A",
            "notes": "Mara looks up",
            "size": "medium-close-up",
            "angle": "eye-level",
            "lens_mm": 50.0,
            "move": { "type": "push-in", "distance_m": 0.5 },
            "seconds": 3.0,
            "subject": "MARA",
        })
    );
    assert_eq!(
        shots[7]["notes"],
        "They argue [Size: Two shot] [Move: Handheld]"
    );
    assert_eq!(scenes[1]["name"], "Street");
    assert_eq!(scenes[1]["set"], "diner");
    assert_eq!(scenes[1]["shots"][0]["size"], "wide");
    // What was there is as it was.
    let original: Value = serde_json::from_slice(&before).unwrap();
    assert_eq!(shots[0], original["sequences"][0]["scenes"][0]["shots"][0]);

    // The shot with a subject can be described straight away.
    let described = json(&corrode(&[
        "shot",
        project.to_str().unwrap(),
        "2A",
        "--json",
    ]));
    assert_eq!(described["subject"]["size"], "medium-close-up");
    assert_eq!(described["camera"]["focal_length_mm"], 50.0);

    // Reading the list again would repeat its shots: refused, and the
    // project is left alone.
    let saved = std::fs::read(&project).unwrap();
    let output = corrode(&[
        "shotlist",
        "data",
        list.to_str().unwrap(),
        "--project",
        project.to_str().unwrap(),
        "--json",
    ]);
    assert!(!output.status.success());
    assert!(
        json(&output)["error"]
            .as_str()
            .unwrap()
            .contains("already has a shot \"2A\"")
    );
    assert_eq!(std::fs::read(&project).unwrap(), saved);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn attaches_a_reference_and_compares_a_shot_with_it() {
    let project = example_project("compare", |_| {});
    let folder = project.parent().unwrap().to_owned();
    let panel = folder.join("panel.png");
    std::fs::write(&panel, storyboard(1, 1).to_png().unwrap()).unwrap();

    let attached = json(&corrode(&[
        "attach",
        project.to_str().unwrap(),
        panel.to_str().unwrap(),
        "--shot",
        "1B",
        "--notes",
        "the board",
        "--json",
    ]));
    assert_eq!(attached["to"], "shot 1B");
    assert_eq!(attached["file"], "panel.png");
    assert_eq!(attached["references"], 1);
    let written: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    assert_eq!(
        written["sequences"][0]["scenes"][0]["shots"][1]["references"],
        serde_json::json!([{ "file": "panel.png", "notes": "the board" }])
    );
    // To a scene and to the project as well; and not to what is not there.
    let to_scene = json(&corrode(&[
        "attach",
        project.to_str().unwrap(),
        panel.to_str().unwrap(),
        "--scene",
        "1",
        "--json",
    ]));
    assert_eq!(to_scene["to"], "scene 1");
    let missing = corrode(&[
        "attach",
        project.to_str().unwrap(),
        panel.to_str().unwrap(),
        "--shot",
        "9X",
        "--json",
    ]);
    assert!(
        json(&missing)["error"]
            .as_str()
            .unwrap()
            .contains("no shot \"9X\"")
    );

    // A shot with nothing attached says how to attach something.
    let nothing = corrode(&[
        "compare",
        project.to_str().unwrap(),
        "1A",
        "-o",
        folder.join("none").to_str().unwrap(),
        "--json",
    ]);
    assert!(
        json(&nothing)["error"]
            .as_str()
            .unwrap()
            .contains("corrode attach")
    );

    if !can_render() {
        return;
    }
    let out = folder.join("compared");
    let output = corrode(&[
        "compare",
        project.to_str().unwrap(),
        "1B",
        "-o",
        out.to_str().unwrap(),
        "--height",
        "90",
        "--opacity",
        "0.25",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["shot"]["shot"], "1B");
    assert!(report["reference"].as_str().unwrap().ends_with("panel.png"));
    let read = |name: &str| {
        Frame::from_png(&std::fs::read(report["files"][name].as_str().unwrap()).unwrap()).unwrap()
    };
    let render = read("render");
    assert_eq!(render.height, 90);
    for name in ["reference", "overlay", "difference"] {
        let picture = read(name);
        assert_eq!(
            (picture.width, picture.height),
            (render.width, render.height),
            "{name}"
        );
    }
    assert!(read("side_by_side").width > render.width * 2);
    // A drawing of one box is not much like the shot.
    assert!(report["likeness"]["mean_difference"].as_f64().unwrap() > 0.1);
    assert!(report["likeness"]["outline_match"].as_f64().unwrap() < 0.5);

    // Compared with its own render, a shot matches exactly.
    let itself = json(&corrode(&[
        "compare",
        project.to_str().unwrap(),
        "1B",
        "-o",
        folder.join("itself").to_str().unwrap(),
        "--height",
        "90",
        "--with",
        report["files"]["render"].as_str().unwrap(),
        "--json",
    ]));
    assert_eq!(itself["likeness"]["mean_difference"], 0.0);
    assert!(itself["likeness"]["outline_match"].as_f64().unwrap() > 0.999);
    std::fs::remove_dir_all(folder).unwrap();
}

fn has_ffmpeg() -> bool {
    let found = |tool: &str| Command::new(tool).arg("-version").output().is_ok();
    if found("ffmpeg") && found("ffprobe") {
        return true;
    }
    eprintln!("skipped: ffmpeg is not on this machine");
    false
}

#[test]
fn finds_the_cuts_of_a_film_and_makes_a_shot_for_each() {
    if !has_ffmpeg() {
        return;
    }
    let folder = scratch("film-cuts");
    let film = folder.join("clip.mp4");
    // One second of red, two of blue, one and a half of green.
    let made = Command::new("ffmpeg")
        .args(["-y", "-v", "error"])
        .args(["-f", "lavfi", "-i", "color=c=red:s=160x90:r=24:d=1"])
        .args(["-f", "lavfi", "-i", "color=c=blue:s=160x90:r=24:d=2"])
        .args(["-f", "lavfi", "-i", "color=c=green:s=160x90:r=24:d=1.5"])
        .args([
            "-filter_complex",
            "[0:v][1:v][2:v]concat=n=3",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&film)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");

    let frames = folder.join("frames");
    let output = corrode(&[
        "frames",
        film.to_str().unwrap(),
        "-o",
        frames.to_str().unwrap(),
        "--cuts",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert!((report["duration_s"].as_f64().unwrap() - 4.5).abs() < 0.1);
    let cuts: Vec<f64> = report["cuts_s"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cut| cut.as_f64().unwrap())
        .collect();
    assert_eq!(cuts.len(), 2, "{cuts:?}");
    assert!(
        (cuts[0] - 1.0).abs() < 0.1 && (cuts[1] - 3.0).abs() < 0.1,
        "{cuts:?}"
    );
    let taken = report["frames"].as_array().unwrap();
    assert_eq!(taken.len(), 3);
    assert_eq!(taken[1]["timecode"], "00:00:02:00");
    assert!((taken[1]["shot_seconds"].as_f64().unwrap() - 2.0).abs() < 0.1);
    // The middle of the second shot is blue.
    let frame =
        Frame::from_png(&std::fs::read(taken[1]["file"].as_str().unwrap()).unwrap()).unwrap();
    let [r, g, b, _] = frame.pixel(80, 45);
    assert!(b > 200 && r < 60 && g < 60, "{r} {g} {b}");
    assert!(std::path::Path::new(report["contact_sheet"].as_str().unwrap()).is_file());

    // At a fixed interval instead.
    let output = corrode(&[
        "frames",
        film.to_str().unwrap(),
        "-o",
        frames.to_str().unwrap(),
        "--every",
        "1.5",
        "--json",
    ]);
    let report = json(&output);
    assert_eq!(report["frames"].as_array().unwrap().len(), 3);
    assert_eq!(report["cuts_s"], Value::Null);

    // As shots of a project, each as long as it runs.
    let project = folder.join("film.json");
    let output = corrode(&[
        "shotlist",
        "video",
        film.to_str().unwrap(),
        "--project",
        project.to_str().unwrap(),
        "--scene",
        "Reel",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    let shots = report["shots_added"].as_array().unwrap();
    assert_eq!(shots.len(), 3);
    let written: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    let scene = &written["sequences"][0]["scenes"][0];
    assert_eq!(scene["name"], "Reel");
    let second = &scene["shots"][1];
    assert_eq!(second["id"], "2");
    assert!((second["seconds"].as_f64().unwrap() - 2.0).abs() < 0.1);
    assert_eq!(second["references"][0]["file"], "references/clip-002.png");
    assert_eq!(second["references"][1]["file"], "clip.mp4");
    assert!((second["references"][1]["time_s"].as_f64().unwrap() - 2.0).abs() < 0.1);
    let checked = json(&corrode(&["validate", project.to_str().unwrap(), "--json"]));
    assert_eq!(checked["frames"], 108);

    let missing = corrode(&[
        "frames",
        "no-such-film.mp4",
        "-o",
        frames.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        json(&missing)["error"]
            .as_str()
            .unwrap()
            .contains("no file")
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn serves_its_commands_as_tools_over_mcp() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let project = example_project("mcp", |_| {});
    let mut server = Command::new(env!("CARGO_BIN_EXE_corrode"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut to_server = server.stdin.take().unwrap();
    let mut from_server = BufReader::new(server.stdout.take().unwrap());
    let mut ask = |message: Value| -> Value {
        writeln!(to_server, "{message}").unwrap();
        to_server.flush().unwrap();
        // A notification gets no answer.
        if message.get("id").is_none() {
            return Value::Null;
        }
        let mut line = String::new();
        from_server.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line}"))
    };

    let hello = ask(serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "0" },
        },
    }));
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(hello["result"]["serverInfo"]["name"], "corrode");

    // A notification gets no answer: the next line back is for the
    // question after it.
    ask(serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let listed = ask(serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    assert_eq!(listed["id"], 2);
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    for name in [
        "corrode_validate",
        "corrode_shot",
        "corrode_compare",
        "corrode_shotlist_images",
        "corrode_shotlist_data",
        "corrode_frames",
    ] {
        assert!(names.contains(&name), "{names:?}");
    }

    let mut call = |id: u32, name: &str, arguments: Value| {
        ask(serde_json::json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        }))
    };
    let checked = call(
        3,
        "corrode_validate",
        serde_json::json!({ "project": project }),
    );
    assert_eq!(checked["result"]["isError"], false);
    let report: Value =
        serde_json::from_str(checked["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(report["ok"], true);
    assert_eq!(report["shots"].as_array().unwrap().len(), 6);

    // Describing a shot needs no graphics device.
    let described = call(
        4,
        "corrode_shot",
        serde_json::json!({ "project": project, "shot": "1B", "render": false }),
    );
    assert_eq!(described["result"]["content"].as_array().unwrap().len(), 1);
    let wrong = call(
        5,
        "corrode_shot",
        serde_json::json!({ "project": project, "shot": "7Q" }),
    );
    assert_eq!(wrong["result"]["isError"], true);
    assert!(
        wrong["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("there is no shot")
    );

    if can_render() {
        let rendered = call(
            6,
            "corrode_shot",
            serde_json::json!({ "project": project, "shot": "1B" }),
        );
        assert_eq!(rendered["result"]["isError"], false, "{rendered}");
        let content = rendered["result"]["content"].as_array().unwrap();
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["mimeType"], "image/png");
        // Every PNG starts the same way, and so does its base64.
        assert!(
            content[1]["data"]
                .as_str()
                .unwrap()
                .starts_with("iVBORw0KGgo")
        );
        let report: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(report["picture"]["height"], 540);
    }

    // Closing its input ends the server.
    drop(call);
    drop(ask);
    drop(to_server);
    assert!(server.wait().unwrap().success());
    std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
}

#[test]
fn matches_a_camera_to_marks_on_a_picture() {
    let project = example_project("match", |project| {
        project["sequences"][0]["scenes"][0]["shots"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "id": "M1", "seconds": 1, "size": "wide" }));
    });
    let folder = project.parent().unwrap().to_owned();
    // Where shot 1B's camera is, and so where it sees things.
    let truth = json(&corrode(&[
        "shot",
        project.to_str().unwrap(),
        "1B",
        "--json",
    ]));
    let camera = &truth["camera"];
    let number = |value: &Value| value.as_f64().unwrap();
    let at = [0, 1, 2].map(|i| number(&camera["position"][i]));
    let ahead = [0, 1, 2].map(|i| number(&camera["looks_along"][i]));
    let (width, height) = (1920.0, 804.0);
    let focal = number(&camera["focal_length_mm"]) / number(&camera["picture_area_mm"][0]) * width;
    // The camera is level: right is ahead turned a quarter round.
    let across = (ahead[0] * ahead[0] + ahead[2] * ahead[2]).sqrt();
    let right = [-ahead[2] / across, 0.0, ahead[0] / across];
    let up = [
        right[1] * ahead[2] - right[2] * ahead[1],
        right[2] * ahead[0] - right[0] * ahead[2],
        right[0] * ahead[1] - right[1] * ahead[0],
    ];
    let seen = |world: [f64; 3]| {
        let to = [0, 1, 2].map(|i| world[i] - at[i]);
        let dot = |axis: [f64; 3]| (0..3).map(|i| to[i] * axis[i]).sum::<f64>();
        [
            (width / 2.0 + focal * dot(right) / dot(ahead)).round(),
            (height / 2.0 - focal * dot(up) / dot(ahead)).round(),
        ]
    };
    let marks = serde_json::json!({
        "size": [width, height],
        "points": [
            { "name": "counter left", "image": seen([-2.0, 1.0, -2.2]), "world": [-2, 1, -2.2] },
            { "name": "counter right", "image": seen([2.0, 1.0, -2.2]), "world": [2, 1, -2.2] },
            { "name": "counter foot", "image": seen([2.0, 0.0, -2.2]), "world": [2, 0, -2.2] },
            { "name": "wall top", "image": seen([-4.0, 3.0, -3.0]), "world": [-4, 3, -3] },
            { "name": "cup", "image": seen([0.5, 1.1, -2.4]), "object": "cup", "world": [0, 0.1, 0] },
            { "name": "Joe's feet", "image": seen([0.7, 0.0, 0.5]), "object": "JOE" },
        ],
        "lines": [{
            "name": "wall foot",
            "image": [seen([-3.0, 0.0, -3.0]), seen([1.0, 0.0, -3.0])],
            "world": [{ "world": [-4, 0, -3] }, { "world": [4, 0, -3] }],
        }],
    });
    let check = folder.join("check.png");
    let output = corrode(&[
        "match",
        project.to_str().unwrap(),
        &marks.to_string(),
        "--shot",
        "M1",
        "--apply",
        "-o",
        check.to_str().unwrap(),
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    // Marks rounded to whole pixels still give the camera to the
    // centimetre and the lens to a fraction of a millimetre.
    for axis in 0..3 {
        let found = number(&report["camera"]["position"][axis]);
        assert!((found - at[axis]).abs() < 0.03, "{found} not {}", at[axis]);
    }
    assert!((number(&report["camera"]["lens_mm"]) - 35.0).abs() < 0.4);
    assert!(number(&report["camera"]["dutch_deg"]).abs() < 0.2);
    assert!(number(&report["rms_px"]) < 1.0);
    assert_eq!(report["marks"].as_array().unwrap().len(), 7);
    assert_eq!(report["marks"][4]["name"], "cup");
    assert_eq!(report["marks"][6]["name"], "wall foot");
    assert_eq!(report["applied_to"], "M1");
    let sheet = Frame::from_png(&std::fs::read(&check).unwrap()).unwrap();
    assert_eq!((sheet.width, sheet.height), (1920, 804));

    // The shot now has the camera, and what would have placed one is
    // gone, with a word about it.
    assert!(
        report["warnings"][0]
            .as_str()
            .unwrap()
            .ends_with("matched camera: size")
    );
    let written: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    let shot = &written["sequences"][0]["scenes"][0]["shots"][6];
    assert_eq!(shot["camera"]["position"], report["camera"]["position"]);
    assert_eq!(shot["lens_mm"], report["camera"]["lens_mm"]);
    assert_eq!(shot.get("size"), None);
    // And so it sees what 1B sees.
    let matched = json(&corrode(&[
        "shot",
        project.to_str().unwrap(),
        "M1",
        "--json",
    ]));
    for axis in 0..3 {
        let looks = number(&matched["camera"]["looks_along"][axis]);
        assert!((looks - ahead[axis]).abs() < 0.01);
    }

    // Too few marks, and marks on what is not there, are refused.
    let few = corrode(&[
        "match",
        project.to_str().unwrap(),
        r#"{"size":[100,100],"points":[{"image":[1,2],"world":[0,0,0]}]}"#,
        "--json",
    ]);
    assert!(
        json(&few)["error"]
            .as_str()
            .unwrap()
            .contains("Mark at least 4 points or give the lens")
    );
    let nobody = corrode(&[
        "match",
        project.to_str().unwrap(),
        r#"{"size":[100,100],"points":[{"image":[1,2],"object":"nobody"}]}"#,
        "--json",
    ]);
    assert!(
        json(&nobody)["error"]
            .as_str()
            .unwrap()
            .contains("no object \"nobody\"")
    );
    let unsized_marks = corrode(&[
        "match",
        project.to_str().unwrap(),
        r#"{"points":[]}"#,
        "--json",
    ]);
    assert!(
        json(&unsized_marks)["error"]
            .as_str()
            .unwrap()
            .contains("\"size\"")
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn draws_plans_and_makes_shot_sheets() {
    let project = example_project("sheets", |project| {
        project["sequences"][0]["scenes"][0]["shots"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "id": "9/Z" }));
    });
    let folder = project.parent().unwrap().to_owned();

    // A plan needs no graphics device. As SVG it can be read as text.
    let svg = folder.join("plan.svg");
    let output = corrode(&[
        "plan",
        project.to_str().unwrap(),
        "--shot",
        "1B",
        "--shot",
        "1E",
        "-o",
        svg.to_str().unwrap(),
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["set"], "diner");
    assert_eq!(report["shots"], serde_json::json!(["1B", "1E"]));
    // The floor is 8 m by 6 m, and the cameras stand off its near edge.
    assert!(report["size_m"][0].as_f64().unwrap() > 8.0);
    let text = std::fs::read_to_string(&svg).unwrap();
    for word in ["MARA", "counter", "key", "1B", "1E"] {
        assert!(text.contains(&format!(">{word}</text>")), "no {word}");
    }
    // 1E pushes in, which shows as a dashed line; 1B stands still.
    assert_eq!(text.matches("stroke-dasharray").count(), 1);

    // Every shot of the set, from the side, as a picture; the stub has
    // no camera and is said to have none.
    let png = folder.join("side.png");
    let report = json(&corrode(&[
        "plan",
        project.to_str().unwrap(),
        "--view",
        "side",
        "--width",
        "500",
        "-o",
        png.to_str().unwrap(),
        "--json",
    ]));
    assert_eq!(report["shots"].as_array().unwrap().len(), 6);
    assert!(
        report["warnings"][0]
            .as_str()
            .unwrap()
            .contains("\"9/Z\" is not blocked yet")
    );
    let picture = Frame::from_png(&std::fs::read(&png).unwrap()).unwrap();
    assert_eq!(picture.width, 500);
    // An elevation of a room 3 m high is wider than it is tall.
    assert!(picture.height < 450, "{}", picture.height);

    let wrong = corrode(&[
        "plan",
        project.to_str().unwrap(),
        "--set",
        "bar",
        "-o",
        "x.svg",
        "--json",
    ]);
    assert!(
        json(&wrong)["error"]
            .as_str()
            .unwrap()
            .contains("Sets: diner.")
    );

    if !can_render() {
        return;
    }
    let sheets = folder.join("sheets");
    let output = corrode(&[
        "sheet",
        project.to_str().unwrap(),
        "--shot",
        "1E",
        "--shot",
        "9/Z",
        "-o",
        sheets.to_str().unwrap(),
        "--width",
        "900",
        "--json",
    ]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    let made = report["sheets"].as_array().unwrap();
    assert_eq!(made.len(), 2);
    // The numbers on the page are the ones `shot` reports.
    let shot = json(&corrode(&[
        "shot",
        project.to_str().unwrap(),
        "1E",
        "--json",
    ]));
    assert_eq!(made[0]["shot"], "1E");
    assert_eq!(made[0]["lens_mm"], shot["camera"]["focal_length_mm"]);
    assert_eq!(made[0]["focus_m"], shot["focus"]["distance_m"]);
    assert_eq!(made[0]["camera_height_m"], shot["camera"]["position"][1]);
    assert_eq!(made[0]["tilt_deg"], shot["camera"]["tilt_deg"]);
    assert_eq!(
        made[0]["distance_to_subject_m"],
        shot["subject"]["distance_m"]
    );
    assert_eq!(made[0]["size"], "close-up");
    assert_eq!(made[0]["seconds"], 3.0);
    assert_eq!(made[0]["problems"], serde_json::json!([]));
    let page = Frame::from_png(&std::fs::read(made[0]["file"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(page.width, 900);
    // The still is on the left, lit, and the plan beside it is paper.
    let [r, g, b, _] = page.pixel(200, 150);
    assert!(u32::from(r) + u32::from(g) + u32::from(b) > 90);
    assert_ne!(page.pixel(200, 150), page.pixel(10, 10));

    // The stub gets a page too, named so that it can be a file, saying
    // what it lacks.
    assert!(made[1]["file"].as_str().unwrap().ends_with("9_Z.png"));
    assert_eq!(made[1]["lens_mm"], Value::Null);
    assert!(
        made[1]["problems"][0]
            .as_str()
            .unwrap()
            .contains("not blocked yet")
    );
    assert!(std::path::Path::new(made[1]["file"].as_str().unwrap()).is_file());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn usd_files_are_inspected_rendered_and_put_on_sets() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../corrode-core/tests/usd/set.usdz"
    );
    let output = corrode(&["inspect", model, "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report = json(&output);
    assert_eq!(report["cameras"][0]["name"], "Cam");
    assert!(
        report["warnings"][0]
            .as_str()
            .unwrap()
            .contains("animation")
    );

    // On a set it is an object like any other.
    let project = example_project("usd-set", |project| {
        let set = project["sets"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .next()
            .unwrap();
        set["objects"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "dressing", "type": "model", "file": "set.usdz", "position": [3, 0, -2],
            }));
    });
    let folder = project.parent().unwrap().to_owned();
    std::fs::copy(model, folder.join("set.usdz")).unwrap();
    let output = corrode(&["validate", project.to_str().unwrap(), "--json"]);
    assert!(output.status.success(), "{output:?}");

    if can_render() {
        let picture = folder.join("set.png");
        let output = corrode(&[
            "render",
            model,
            "-o",
            picture.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
        ]);
        assert!(output.status.success(), "{output:?}");
        let frame = Frame::from_png(&std::fs::read(&picture).unwrap()).unwrap();
        let first = frame.pixel(0, 0);
        assert!(
            (0..160).any(|x| frame.pixel(x, 45) != first),
            "an empty picture"
        );

        let picture = folder.join("1A.png");
        let output = corrode(&[
            "shot",
            project.to_str().unwrap(),
            "1A",
            "-o",
            picture.to_str().unwrap(),
            "--height",
            "90",
        ]);
        assert!(output.status.success(), "{output:?}");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn notes_are_added_listed_and_marked_done() {
    let project = example_project("notes", |_| {});
    let path = project.to_str().unwrap();
    let notes = |more: &[&str]| corrode(&[&["notes", path, "--json"], more].concat());
    assert_eq!(json(&notes(&[]))["open"], 0);
    let report = json(&notes(&[
        "--shot",
        "1B",
        "--add",
        "Hold longer",
        "--frame",
        "6",
    ]));
    assert_eq!(report["notes"][0]["number"], 1);
    assert_eq!(report["notes"][0]["frame"], 6);
    assert!(report["notes"][0]["timecode"].is_string());
    notes(&["--shot", "1A", "--add", "Too dark"]);
    assert!(!notes(&["--shot", "9Z", "--add", "x"]).status.success());
    assert!(!notes(&["--done", "7"]).status.success());

    let report = json(&notes(&["--done", "1"]));
    assert_eq!(report["open"], 1);
    assert_eq!(report["notes"][0]["shot"], "1A");
    let all = json(&notes(&["--all"]));
    assert_eq!(all["notes"].as_array().unwrap().len(), 2);
    assert_eq!(all["notes"][0]["done"], true);
    std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
}

/// Run one of the system's own tools, as `corrode update` does.
fn system(name: &str) -> Command {
    match std::env::var_os("SystemRoot").filter(|_| cfg!(windows)) {
        Some(root) => Command::new(Path::new(&root).join("System32").join(name)),
        None => Command::new(name),
    }
}

#[test]
fn update_replaces_the_programs_only_with_a_sound_release() {
    use sha2::{Digest, Sha256};

    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", arch) => format!("{arch}-unknown-linux-gnu"),
        ("macos", arch) => format!("{arch}-apple-darwin"),
        _ => "x86_64-pc-windows-msvc".into(),
    };
    let end = std::env::consts::EXE_SUFFIX;
    let folder = scratch("update");
    let (bin, release) = (folder.join("bin"), folder.join("release"));
    let inside = release.join(format!("corrode-{target}"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&inside).unwrap();
    let program = bin.join(format!("corrode{end}"));
    let viewer = bin.join(format!("corrode-view{end}"));
    std::fs::copy(env!("CARGO_BIN_EXE_corrode"), &program).unwrap();
    std::fs::write(&viewer, "old").unwrap();
    std::fs::copy(&program, inside.join(format!("corrode{end}"))).unwrap();
    std::fs::write(inside.join(format!("corrode-view{end}")), "new").unwrap();
    let archive = format!(
        "corrode-{target}.{}",
        if cfg!(windows) { "zip" } else { "tar.gz" }
    );
    let packed = system("tar")
        .current_dir(&release)
        .args(["-a", "-cf", &archive, &format!("corrode-{target}")])
        .status()
        .unwrap();
    assert!(packed.success());

    let slashes = release.to_str().unwrap().replace('\\', "/");
    let base = format!("file:///{}", slashes.trim_start_matches('/'));
    let update = || {
        Command::new(&program)
            .args(["update", "--to", "v9.9.9", "--json"])
            .env("CORRODE_BASE_URL", &base)
            .output()
            .unwrap()
    };

    // A download that is not what the release says changes nothing.
    let sums = release.join("SHA256SUMS");
    std::fs::write(&sums, format!("{}  {archive}\n", "0".repeat(64))).unwrap();
    let output = update();
    assert_eq!(output.status.code(), Some(1));
    let error = json(&output)["error"].to_string();
    assert!(error.contains("checksum mismatch"), "{error}");
    assert_eq!(std::fs::read_to_string(&viewer).unwrap(), "old");

    let sum: String = Sha256::digest(std::fs::read(release.join(&archive)).unwrap())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    std::fs::write(&sums, format!("{sum}  {archive}\n")).unwrap();
    let output = update();
    let report = json(&output);
    assert_eq!(report["updated"], true, "{report}");
    assert_eq!(report["release"], "9.9.9");
    assert_eq!(std::fs::read_to_string(&viewer).unwrap(), "new");
    let version = Command::new(&program).arg("--version").output().unwrap();
    assert!(version.status.success());
    let left: Vec<_> = std::fs::read_dir(&bin)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn update_leaves_a_build_from_source_alone() {
    let output = corrode(&["--update", "--to", "v9.9.9", "--json"]);
    let error = json(&output)["error"].to_string();
    assert!(error.contains("built from source"), "{error}");
}

#[test]
fn a_reader_that_stops_early_is_not_a_crash() {
    let folder = scratch("pipe");
    let bad = folder.join("bad.json");
    std::fs::write(&bad, "{}").unwrap();
    let bad = bad.to_str().unwrap();
    for (arguments, code) in [
        (&["schema"][..], 0),
        (&["fixtures"], 0),
        (&["filmbacks", "--json"], 0),
        (&["validate", bad, "--json"], 1),
    ] {
        // Nobody is reading by the time anything is printed.
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_corrode"))
            .args(arguments)
            .stdout(writer)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(said, "", "{arguments:?}");
        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
