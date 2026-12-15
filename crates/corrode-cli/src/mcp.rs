//! `corrode mcp`: the commands as tools for an agent, over the Model
//! Context Protocol on standard input and output.
//!
//! Each line in is one JSON-RPC message and each line out is one reply.
//! A tool does exactly what the command of the same name does, and gives
//! back the same report as JSON. Pictures a tool makes come back as
//! images, so an agent that can see looks at the render directly.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU32, Ordering};

use clap::Parser;
use corrode_core::frame::Frame;
use serde_json::{Map, Value, json};

use crate::Cli;

/// Versions of the protocol this speaks, newest first.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// The longest side of a picture sent back, in pixels.
const LARGEST_PICTURE: u32 = 1280;
/// The most pictures sent back from one tool.
const MOST_PICTURES: usize = 6;

const INSTRUCTIONS: &str = "Corrode previsualises film shots. A project is a JSON file of sets \
(what stands where, and the lights) and shots written in film terms (subject, size, angle, lens, \
move). Start with corrode_example or corrode_schema to learn the format, write or edit the file \
yourself, then use corrode_validate to check it, corrode_shot to see or measure one shot, and \
corrode_compare to put a shot next to its storyboard panel or reference still. \
corrode_shotlist_images, corrode_shotlist_data and corrode_shotlist_video turn storyboards, tables \
and existing films into shot stubs for you to fill in. corrode_notes gives what people said about \
the shots in the viewer. Lengths are metres, +Y is up, and people \
and things face +Z.";

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Number,
    Whole,
    /// True or false; true passes the flag.
    Flag,
    /// A list of text.
    List,
    Choice(&'static [&'static str]),
}

struct Field {
    name: &'static str,
    kind: Kind,
    about: &'static str,
    /// Given in order without a flag.
    positional: bool,
    required: bool,
}

const fn must(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field {
        name,
        kind,
        about,
        positional: true,
        required: true,
    }
}

/// Given without a flag, but may be left out.
const fn bare(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field {
        name,
        kind,
        about,
        positional: true,
        required: false,
    }
}

/// Given with a flag, and needed.
const fn need(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field {
        name,
        kind,
        about,
        positional: false,
        required: true,
    }
}

const fn may(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field {
        name,
        kind,
        about,
        positional: false,
        required: false,
    }
}

/// What a tool writes when it is not told where.
#[derive(Clone, Copy, PartialEq)]
enum Writes {
    Nothing,
    /// A picture, to a temporary file.
    Picture,
    /// Several files, to a temporary folder.
    Folder,
}

struct Tool {
    name: &'static str,
    about: &'static str,
    command: &'static [&'static str],
    fields: &'static [Field],
    writes: Writes,
    /// Arguments added when neither a width nor a height is given, so
    /// that pictures are a sensible size to look at.
    size: &'static [&'static str],
}

const RENDERER: Field = may(
    "renderer",
    Kind::Choice(&["preview", "reference"]),
    "preview is quick; reference is path traced, with bounced light and shadows from every light.",
);
const SAMPLES: Field = may(
    "samples",
    Kind::Whole,
    "Reference renderer: paths of light per pixel (default 256). More is less noisy and slower.",
);
const MAX_SECONDS: Field = may(
    "max_seconds",
    Kind::Number,
    "Reference renderer: stop adding samples after this long.",
);
const EXPOSURE: Field = may("exposure", Kind::Number, "Brightness adjustment in stops.");
const ENCODING: Field = may(
    "encoding",
    Kind::Choice(&["display", "acescct", "logc3", "logc4", "slog3", "log3g10"]),
    "What the picture is written as: for the display, or a camera's log recording with no tone curve. Defaults to the project's look.",
);
const LUT: Field = may(
    "lut",
    Kind::Text,
    "Path of a .cube file with a 3D table to put the picture through after its encoding: a show LUT. Defaults to the project's look.",
);
const WIDTH: Field = may("width", Kind::Whole, "Width of the picture in pixels.");
const HEIGHT: Field = may("height", Kind::Whole, "Height of the picture in pixels.");
const PROJECT: Field = must("project", Kind::Text, "Path of the project file.");
const SCENE: Field = may(
    "scene",
    Kind::Text,
    "Scene to add the shots to, made if it is not there. Defaults to the project's last scene.",
);
const SET: Field = may(
    "set",
    Kind::Text,
    "The set a new scene is filmed on, when the project has more than one.",
);
const THRESHOLD: Field = may(
    "threshold",
    Kind::Number,
    "How much the picture must change to count as a cut, 0 to 1 (default 0.3). Lower finds more.",
);

const TOOLS: &[Tool] = &[
    Tool {
        name: "corrode_doctor",
        about: "Check that this machine can render, and list its graphics adapters.",
        command: &["doctor"],
        fields: &[],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_schema",
        about: "The JSON Schema of the project format: every field a project, set, object, light and shot can have.",
        command: &["schema"],
        fields: &[],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_example",
        about: "Write a small example project (a diner scene with six shots) to start from.",
        command: &["example"],
        fields: &[
            may("output", Kind::Text, "Where to write the project file."),
            may(
                "force",
                Kind::Flag,
                "Replace the file if it is already there.",
            ),
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_filmbacks",
        about: "List the film and sensor formats known by name, with their sizes.",
        command: &["filmbacks"],
        fields: &[],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_fixtures",
        about: "List the film lamps known by name (fresnels, HMIs, LED panels, household bulbs), with their output, spread and colour, for a light's \"fixture\" field.",
        command: &["fixtures"],
        fields: &[],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_validate",
        about: "Check a project file and list its shots as they would be filmed. Problems name the field at fault and say what to do.",
        command: &["validate"],
        fields: &[PROJECT],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_shot",
        about: "Describe one shot (where the camera is, what is in the picture and how much of it is hidden, focus limits, light on the subject) and render it. The picture comes back as an image.",
        command: &["shot"],
        fields: &[
            PROJECT,
            must("shot", Kind::Text, "The shot's id."),
            may(
                "frame",
                Kind::Whole,
                "Which frame of the shot, counting from 0.",
            ),
            may(
                "render",
                Kind::Flag,
                "Set false for the description alone, with no picture. Default true.",
            ),
            may(
                "output",
                Kind::Text,
                "Where to write the picture: a .png, or with the reference renderer an .exr. Defaults to a temporary file.",
            ),
            WIDTH,
            HEIGHT,
            RENDERER,
            SAMPLES,
            MAX_SECONDS,
            may(
                "motion_blur",
                Kind::Flag,
                "Blur what moves while the shutter is open, by the project's shutter angle.",
            ),
            may(
                "passes",
                Kind::Flag,
                "With an .exr output: also store depth, normals, base colour and object and material numbers, and for a shot how far each pixel moves by the next frame (motion.X, motion.Y, in pixels).",
            ),
            may(
                "light_passes",
                Kind::Flag,
                "With an .exr output: also store the picture each light makes on its own (light.NAME.R/G/B) and one for the surroundings. Each takes as long as the picture.",
            ),
            EXPOSURE,
            ENCODING,
            LUT,
        ],
        writes: Writes::Picture,
        size: &["--height", "540"],
    },
    Tool {
        name: "corrode_compare",
        about: "Render a shot and put it next to its reference (a storyboard panel, a still, a frame of a film): side by side and one over the other come back as images, with a measure of how well outlines line up. Use it to adjust a shot until it matches.",
        command: &["compare"],
        fields: &[
            PROJECT,
            must("shot", Kind::Text, "The shot's id."),
            may(
                "with",
                Kind::Text,
                "Which reference: its place among the shot's references counting from 0, or the path of any picture or film. Defaults to the shot's first.",
            ),
            may(
                "fit",
                Kind::Choice(&["contain", "cover", "stretch"]),
                "How a reference of another shape is fitted to the picture. Default contain.",
            ),
            may(
                "opacity",
                Kind::Number,
                "How strongly the reference shows in the overlay, 0 to 1. Default 0.5.",
            ),
            may(
                "frame",
                Kind::Whole,
                "Which frame of the shot, counting from 0.",
            ),
            may(
                "output",
                Kind::Text,
                "Folder for render.png, reference.png, side_by_side.png, overlay.png and difference.png. Defaults to a temporary folder.",
            ),
            WIDTH,
            HEIGHT,
            RENDERER,
            SAMPLES,
            MAX_SECONDS,
            EXPOSURE,
            ENCODING,
            LUT,
        ],
        writes: Writes::Folder,
        size: &["--height", "540"],
    },
    Tool {
        name: "corrode_animatic",
        about: "Render every shot of a project in order as numbered frames with the shot, lens and timecode on them, and optionally join them into a film file.",
        command: &["animatic"],
        fields: &[
            PROJECT,
            may(
                "output",
                Kind::Text,
                "Folder for the frames. Defaults to a temporary folder.",
            ),
            may(
                "video",
                Kind::Text,
                "Also write a film file, such as animatic.mp4. Needs ffmpeg.",
            ),
            may(
                "height",
                Kind::Whole,
                "Height of the pictures in pixels. Default 540.",
            ),
            may(
                "motion_blur",
                Kind::Flag,
                "Blur what moves while the shutter is open. Moving shots take eight times as long.",
            ),
            may(
                "shot",
                Kind::List,
                "Render the frames of these shots only, leaving the rest of the folder as it is. Give the same output folder as before.",
            ),
        ],
        writes: Writes::Folder,
        size: &[],
    },
    Tool {
        name: "corrode_attach",
        about: "Attach a picture or film to work from to a shot, a scene, or the whole project.",
        command: &["attach"],
        fields: &[
            PROJECT,
            must("file", Kind::Text, "A PNG or JPEG picture, or a film file."),
            may("shot", Kind::Text, "Attach to this shot."),
            may("scene", Kind::Text, "Attach to the scene of this name."),
            may("notes", Kind::Text, "What the reference is for."),
            may(
                "time",
                Kind::Number,
                "For a film: the moment that matters, in seconds from its start.",
            ),
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_match",
        about: "Work out where the camera stood in a reference picture, from marks you make on it: the pixel position of a few places and where each is in the world in metres (floor corners, a door frame, the foot and top of something of known height). Needs four points, or three with the lens known; an edge marked anywhere along it counts as one point. Returns the camera's position, direction and lens, how far off each mark is, and the picture with marks drawn on it: green where you made them, red where the camera puts them. With apply it writes the camera into the shot; then compare the shot with its reference.",
        command: &["match"],
        fields: &[
            PROJECT,
            must(
                "marks",
                Kind::Text,
                "JSON, or the path of a JSON file: {\"image\": \"still.jpg\", \"lens_mm\": 35, \"points\": [{\"name\": \"door foot\", \"image\": [412, 880], \"world\": [1, 0, -5]}, {\"image\": [960, 300], \"object\": \"MARA\", \"world\": [0, 1.7, 0]}], \"lines\": [{\"image\": [[0, 700], [1900, 640]], \"world\": [{\"world\": [0, 0, -5]}, {\"world\": [4, 0, -5]}]}]}. image positions are pixels from the top left; world is metres, measured from the object if one is named. Leave out image to use the shot's reference, and lens_mm to have the lens found.",
            ),
            may("shot", Kind::Text, "The shot the picture is of."),
            may("apply", Kind::Flag, "Write the camera found into the shot."),
        ],
        writes: Writes::Picture,
        size: &[],
    },
    Tool {
        name: "corrode_continuity",
        about: "Check that the shots of each scene cut together: cameras that cross the 180-degree line between the two people a scene is about, singles whose eyelines will not meet, things that cross the picture one way in one shot and the other way in the next, and things or people that are not where, or how, the shot before left them. Says which side of the line each camera is on.",
        command: &["continuity"],
        fields: &[
            PROJECT,
            may("scene", Kind::Text, "Check this scene only, by name."),
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_patch",
        about: "Change a project a little at a time with a JSON Patch (RFC 6902), instead of writing the whole file again. Says which shots the change touches, so only those need looking at again, and can render a still of each. All of the patch is applied or none of it; a project that would not be sound is left as it was.",
        command: &["patch"],
        fields: &[
            PROJECT,
            need(
                "ops",
                Kind::Text,
                "The patch, as JSON text: a list like [{\"op\": \"replace\", \"path\": \"/sets/diner/lights/@key/candela\", \"value\": 900}]. \"op\" is add, remove, replace, move, copy or test. A step into a list is a number, - for the end, or @ and an id.",
            ),
            may(
                "dry_run",
                Kind::Flag,
                "Say what would change without changing the file.",
            ),
            may(
                "render",
                Kind::Text,
                "Folder to render a still of each touched shot into.",
            ),
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_notes",
        about: "The notes people have given on the project's shots while watching it in the viewer: which shot, which frame of it, and what they said. Change the project to suit, then mark each note done.",
        command: &["notes"],
        fields: &[
            PROJECT,
            may("shot", Kind::Text, "Only notes on this shot."),
            may("all", Kind::Flag, "Also give notes already dealt with."),
            may(
                "done",
                Kind::Whole,
                "Mark the note of this number as dealt with.",
            ),
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_sun",
        about: "Where the sun is for a place, date and time, and how strong daylight is then under a clear sky. Also gives the \"surroundings\" to put on a set to light it that way.",
        command: &["sun"],
        fields: &[
            need(
                "latitude",
                Kind::Number,
                "Degrees north of the equator; south is negative.",
            ),
            need(
                "longitude",
                Kind::Number,
                "Degrees east of Greenwich; west is negative.",
            ),
            need("date", Kind::Text, "The day, as 2026-06-21."),
            need("time", Kind::Text, "Clock time there, as 17:30."),
            may(
                "utc_offset",
                Kind::Number,
                "Hours the clock there is ahead of UTC: -7 for Los Angeles in summer. Default 0.",
            ),
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_plan",
        about: "Draw a set from above (or from the front or side) with its objects, its lights and the cameras of its shots: where each camera stands, what it takes in, and where a move takes it. Each square of the grid is a metre. Comes back as an image. Use it to check blocking and to see where there is room for a camera or a light.",
        command: &["plan"],
        fields: &[
            PROJECT,
            may(
                "shot",
                Kind::List,
                "Shots whose cameras to draw. With none, every shot on the set.",
            ),
            may(
                "set",
                Kind::Text,
                "The set, when there is more than one and no shot is named.",
            ),
            may(
                "view",
                Kind::Choice(&["top", "front", "side"]),
                "Where to look from. Default top.",
            ),
            may(
                "output",
                Kind::Text,
                "Where to write it: an .svg or a .png. Defaults to a temporary PNG.",
            ),
        ],
        writes: Writes::Picture,
        size: &[],
    },
    Tool {
        name: "corrode_sheet",
        about: "Make a shot sheet for each shot: one page with a still, the lens, stop, focus distance and what is sharp, camera height, tilt, distance to subject, shot size, move, length, and a plan of the set with the camera on it. The same numbers come back as data, and the pages as images.",
        command: &["sheet"],
        fields: &[
            PROJECT,
            may(
                "shot",
                Kind::List,
                "Shots to make sheets of. With none, every shot.",
            ),
            may(
                "output",
                Kind::Text,
                "Folder for the sheets. Defaults to a temporary folder.",
            ),
        ],
        writes: Writes::Folder,
        size: &[],
    },
    Tool {
        name: "corrode_shotlist_images",
        about: "Split storyboard sheets or photographed shot lists into panels and make one shot stub for each, in reading order, with the panel attached as its reference. Each sheet comes back as an image with the panels outlined and numbered: check it, and if panels were missed give rows and columns. Then read each panel and fill in its shot.",
        command: &["shotlist", "images"],
        fields: &[
            must(
                "sheets",
                Kind::List,
                "Paths of PNG or JPEG pictures of the sheets, in order.",
            ),
            may(
                "project",
                Kind::Text,
                "The project to add the shots to, made if it is not there. Without it the sheets are only split.",
            ),
            SCENE,
            SET,
            may(
                "rows",
                Kind::Whole,
                "Rows of panels on each sheet, to divide it evenly when panels cannot be found. Give columns too.",
            ),
            may("columns", Kind::Whole, "Columns of panels on each sheet."),
            may(
                "output",
                Kind::Text,
                "Folder for the panels. Defaults to `references` beside the project.",
            ),
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_shotlist_data",
        about: "Read shots from a CSV or JSON table with headings such as shot, scene, size, angle, lens, move, description, duration and subject. Common film wording (MCU, WS, dolly in) is understood; what is not is kept in each shot's notes and listed in the warnings.",
        command: &["shotlist", "data"],
        fields: &[
            must("file", Kind::Text, "A .csv or .json shot list."),
            may(
                "project",
                Kind::Text,
                "The project to add the shots to, made if it is not there. Required.",
            ),
            SCENE,
            SET,
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_shotlist_video",
        about: "Find the cuts of a film and make one shot stub for each shot, as long as it runs, with a frame from its middle attached as reference. A contact sheet comes back as an image. Needs ffmpeg.",
        command: &["shotlist", "video"],
        fields: &[
            must("video", Kind::Text, "A film file."),
            may(
                "project",
                Kind::Text,
                "The project to add the shots to, made if it is not there. Required.",
            ),
            SCENE,
            SET,
            THRESHOLD,
        ],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_frames",
        about: "Take still frames from a film: at a fixed interval, or one from each shot between cuts with how long the shot runs. A contact sheet with timecodes comes back as an image. Needs ffmpeg.",
        command: &["frames"],
        fields: &[
            must("video", Kind::Text, "A film file."),
            may(
                "output",
                Kind::Text,
                "Folder for the frames and contact_sheet.png. Defaults to a temporary folder.",
            ),
            may(
                "every",
                Kind::Number,
                "Take a frame this many seconds apart. Without this or cuts, twelve frames spread evenly.",
            ),
            may(
                "cuts",
                Kind::Flag,
                "Take one frame from the middle of each shot between cuts.",
            ),
            THRESHOLD,
            may(
                "columns",
                Kind::Whole,
                "Frames across the contact sheet. Default 4.",
            ),
        ],
        writes: Writes::Folder,
        size: &[],
    },
    Tool {
        name: "corrode_inspect",
        about: "Describe what a glTF or USD file holds (meshes, materials, cameras, lights, size) without rendering it.",
        command: &["inspect"],
        fields: &[must(
            "input",
            Kind::Text,
            "A glTF (.gltf, .glb) or USD (.usd, .usda, .usdc, .usdz) file.",
        )],
        writes: Writes::Nothing,
        size: &[],
    },
    Tool {
        name: "corrode_render",
        about: "Render a still of a glTF or USD file through a real camera. The picture comes back as an image.",
        command: &["render"],
        fields: &[
            bare(
                "input",
                Kind::Text,
                "A glTF (.gltf, .glb) or USD (.usd, .usda, .usdc, .usdz) file. Leave out with demo.",
            ),
            may(
                "demo",
                Kind::Flag,
                "Render the small built-in scene instead of a file.",
            ),
            may(
                "output",
                Kind::Text,
                "Where to write the picture: a .png, or with the reference renderer an .exr. Defaults to a temporary file.",
            ),
            WIDTH,
            HEIGHT,
            may(
                "camera",
                Kind::Text,
                "Camera to look through: its name or its number in the file.",
            ),
            may(
                "filmback",
                Kind::Text,
                "Film or sensor format by name, or its size as WxH in millimetres.",
            ),
            may(
                "focal_length",
                Kind::Number,
                "Lens focal length in millimetres.",
            ),
            may("focus_on", Kind::Text, "Name of the object to focus on."),
            may("focus_distance", Kind::Number, "Focus distance in metres."),
            may(
                "t_stop",
                Kind::Number,
                "The lens's stop. With a focus it gives depth of field; with iso, exposure.",
            ),
            may(
                "iso",
                Kind::Number,
                "Expose as a camera would, for scenes lit in real units.",
            ),
            RENDERER,
            SAMPLES,
            MAX_SECONDS,
            may(
                "passes",
                Kind::Flag,
                "With an .exr output: also store depth, normals, base colour and object and material numbers, and for a shot how far each pixel moves by the next frame (motion.X, motion.Y, in pixels).",
            ),
            may(
                "light_passes",
                Kind::Flag,
                "With an .exr output: also store the picture each light makes on its own (light.NAME.R/G/B) and one for the surroundings. Each takes as long as the picture.",
            ),
            may(
                "hdri",
                Kind::Text,
                "Path of a Radiance .hdr panorama of the surroundings to light the scene by.",
            ),
            may(
                "hdri_turn",
                Kind::Number,
                "Degrees to turn the panorama about the upright.",
            ),
            EXPOSURE,
            ENCODING,
            LUT,
        ],
        writes: Writes::Picture,
        size: &["--width", "960", "--height", "540"],
    },
];

/// The tools as a page of the documentation site.
pub fn page() -> String {
    let mut page = String::from(
        "# Tools for agents\n\n`corrode mcp` serves these over the Model Context Protocol. See \
         [agents and the tool server](../topics/agents.md).\n",
    );
    for tool in TOOLS {
        let command = tool.command.join(" ");
        page += &format!(
            "\n## {}\n\n{}\n\nThe same as `corrode {command}`.\n\n",
            tool.name,
            crate::docs::prose(tool.about)
        );
        for field in tool.fields {
            let kind = match field.kind {
                Kind::Text => "text".to_owned(),
                Kind::Number => "number".into(),
                Kind::Whole => "whole number".into(),
                Kind::Flag => "true or false".into(),
                Kind::List => "list of text".into(),
                Kind::Choice(choices) => choices.join(", "),
            };
            let needed = if field.required { ", needed" } else { "" };
            page += &format!(
                "- `{}` ({kind}{needed}): {}\n",
                field.name,
                crate::docs::prose(field.about)
            );
        }
    }
    page
}

fn schema_of(tool: &Tool) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for field in tool.fields {
        let mut property = match field.kind {
            Kind::Text => json!({ "type": "string" }),
            Kind::Number => json!({ "type": "number" }),
            Kind::Whole => json!({ "type": "integer" }),
            Kind::Flag => json!({ "type": "boolean" }),
            Kind::List => json!({ "type": "array", "items": { "type": "string" } }),
            Kind::Choice(choices) => json!({ "type": "string", "enum": choices }),
        };
        property["description"] = field.about.into();
        properties.insert(field.name.into(), property);
        // Shot lists from data and video need a project, though it is
        // given with a flag.
        if field.required || (field.name == "project" && field.about.ends_with("Required.")) {
            required.push(field.name);
        }
    }
    json!({ "type": "object", "properties": properties, "required": required })
}

fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// A place for what a tool writes when it is not told where.
fn scratch(name: &str, folder: bool) -> Result<PathBuf, String> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let base = std::env::temp_dir().join(format!("corrode-mcp-{}", std::process::id()));
    let path = base.join(format!("{name}-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    let made = if folder { &path } else { &base };
    std::fs::create_dir_all(made)
        .map_err(|error| format!("could not make {}: {error}", made.display()))?;
    Ok(if folder {
        path
    } else {
        path.with_extension("png")
    })
}

/// The command line that does what a tool was asked to.
fn arguments_for(tool: &Tool, given: &Map<String, Value>) -> Result<Vec<String>, String> {
    for name in given.keys() {
        if !tool.fields.iter().any(|field| field.name == name) {
            let known: Vec<&str> = tool.fields.iter().map(|field| field.name).collect();
            return Err(format!(
                "{} has no argument \"{name}\". It takes: {}.",
                tool.name,
                known.join(", ")
            ));
        }
    }
    let mut line: Vec<String> = vec!["corrode".into()];
    line.extend(tool.command.iter().map(|word| (*word).to_owned()));
    let wrong = |field: &Field, expected: &str| {
        format!("{}: \"{}\" should be {expected}", tool.name, field.name)
    };
    for field in tool.fields {
        let value = given.get(field.name).filter(|value| !value.is_null());
        // Whether to render is this server's own question, not the
        // command's.
        if field.name == "render" {
            continue;
        }
        let Some(value) = value else {
            if field.positional {
                return Err(format!(
                    "{} needs \"{}\": {}",
                    tool.name, field.name, field.about
                ));
            }
            continue;
        };
        let flag = format!("--{}", field.name.replace('_', "-"));
        match field.kind {
            Kind::Flag => match value.as_bool() {
                Some(true) => line.push(flag),
                Some(false) => {}
                None => return Err(wrong(field, "true or false")),
            },
            Kind::List => {
                let items = value.as_array().ok_or_else(|| wrong(field, "a list"))?;
                if items.is_empty() {
                    return Err(wrong(field, "a list of at least one"));
                }
                for item in items {
                    if !field.positional {
                        line.push(flag.clone());
                    }
                    line.push(text_of(item).ok_or_else(|| wrong(field, "a list of text"))?);
                }
            }
            Kind::Text | Kind::Number | Kind::Whole | Kind::Choice(_) => {
                let text = text_of(value).ok_or_else(|| wrong(field, "text or a number"))?;
                if !field.positional {
                    // Joined with =, so that a negative number is not
                    // taken for another flag.
                    line.push(format!("{flag}={text}"));
                } else {
                    line.push(text);
                }
            }
        }
    }

    let has = |name: &str| given.get(name).is_some_and(|value| !value.is_null());
    let rendering = given.get("render").and_then(Value::as_bool) != Some(false);
    if tool.writes != Writes::Nothing && !has("output") && rendering {
        let path = scratch(tool.name, tool.writes == Writes::Folder)?;
        line.push(format!("--output={}", path.display()));
    }
    if !has("width") && !has("height") {
        line.extend(tool.size.iter().map(|word| (*word).to_owned()));
    }
    Ok(line)
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = u32::from(chunk[0]) << 16
            | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for place in 0..4 {
            if place <= chunk.len() {
                out.push(LETTERS[(word >> (18 - 6 * place)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A picture file as something an agent can look at, made smaller if it
/// is very large.
fn image_content(path: &PathBuf) -> Option<Value> {
    let frame = Frame::decode(&std::fs::read(path).ok()?).ok()?;
    let longest = frame.width.max(frame.height);
    let frame = if longest > LARGEST_PICTURE {
        let scale = f64::from(LARGEST_PICTURE) / f64::from(longest);
        frame.resized(
            ((f64::from(frame.width) * scale).round() as u32).max(1),
            ((f64::from(frame.height) * scale).round() as u32).max(1),
        )
    } else {
        frame
    };
    Some(json!({
        "type": "image",
        "data": base64(&frame.to_png().ok()?),
        "mimeType": "image/png",
    }))
}

/// Run a tool. The result always describes what happened; `isError` says
/// whether it went wrong.
fn call(name: &str, given: &Map<String, Value>) -> Result<Value, String> {
    let tool = TOOLS
        .iter()
        .find(|tool| tool.name == name)
        .ok_or_else(|| format!("there is no tool \"{name}\""))?;
    let failed = |error: String| {
        json!({
            "content": [{ "type": "text", "text": json!({ "error": error }).to_string() }],
            "isError": true,
        })
    };
    let line = match arguments_for(tool, given) {
        Ok(line) => line,
        Err(error) => return Ok(failed(error)),
    };
    let cli = match Cli::try_parse_from(&line) {
        Ok(cli) => cli,
        Err(error) => return Ok(failed(error.to_string().trim().to_owned())),
    };
    // A tool that goes badly wrong must not take the server down with it.
    let outcome = std::panic::catch_unwind(|| crate::run(cli.command));
    Ok(match outcome {
        Ok(Ok(report)) => {
            let text = serde_json::to_string_pretty(&report.value()).expect("results serialise");
            let mut content = vec![json!({ "type": "text", "text": text })];
            content.extend(
                report
                    .pictures()
                    .iter()
                    .take(MOST_PICTURES)
                    .filter_map(image_content),
            );
            json!({ "content": content, "isError": !report.succeeded() })
        }
        Ok(Err(error)) => failed(error),
        Err(_) => failed(format!(
            "{name} stopped unexpectedly; this is a fault in corrode"
        )),
    })
}

/// Answer one message, or nothing for a notification.
fn answer(message: &Value) -> Option<Value> {
    let id = message.get("id").filter(|id| !id.is_null()).cloned();
    let method = message.get("method").and_then(Value::as_str);
    let reply = |result: Result<Value, (i64, String)>| {
        let id = id.clone()?;
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": code, "message": message },
            }),
        })
    };
    let Some(method) = method else {
        // A reply to something this never asked, or not a message at all.
        return if message.get("result").is_some() || message.get("error").is_some() {
            None
        } else {
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32600, "message": "a message needs a \"method\"" },
            }))
        };
    };
    let params = message.get("params");
    match method {
        "initialize" => {
            let asked = params
                .and_then(|params| params.get("protocolVersion"))
                .and_then(Value::as_str);
            let version = asked
                .filter(|asked| VERSIONS.contains(asked))
                .unwrap_or(VERSIONS[0]);
            reply(Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": {
                    "name": "corrode",
                    "title": "Corrode 3D",
                    "version": corrode_core::VERSION,
                },
                "instructions": INSTRUCTIONS,
            })))
        }
        "ping" => reply(Ok(json!({}))),
        "tools/list" => {
            let tools: Vec<Value> = TOOLS
                .iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.about,
                        "inputSchema": schema_of(tool),
                    })
                })
                .collect();
            reply(Ok(json!({ "tools": tools })))
        }
        "tools/call" => {
            let name = params
                .and_then(|params| params.get("name"))
                .and_then(Value::as_str);
            let Some(name) = name else {
                return reply(Err((-32602, "tools/call needs the tool's \"name\"".into())));
            };
            let empty = Map::new();
            let given = match params.and_then(|params| params.get("arguments")) {
                None | Some(Value::Null) => &empty,
                Some(Value::Object(given)) => given,
                Some(_) => {
                    return reply(Err((-32602, "\"arguments\" should be an object".into())));
                }
            };
            reply(call(name, given).map_err(|error| (-32602, error)))
        }
        // Things said in passing need no answer.
        _ if method.starts_with("notifications/") => None,
        _ => reply(Err((
            -32601,
            format!("\"{method}\" is not something this server does"),
        ))),
    }
}

pub fn serve() -> ExitCode {
    // Whatever goes wrong inside a tool is reported in its result, so
    // keep the usual report of a panic off the wire's neighbour.
    std::panic::set_hook(Box::new(|info| eprintln!("corrode: {info}")));
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(messages)) => {
                let replies: Vec<Value> = messages.iter().filter_map(answer).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(message) => answer(&message),
            Err(error) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("not JSON: {error}") },
            })),
        };
        if let Some(reply) = reply
            && (writeln!(out, "{reply}").is_err() || out.flush().is_err())
        {
            break;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_of_known_text() {
        for (text, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(text.as_bytes()), encoded);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    fn given(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn tool(name: &str) -> &'static Tool {
        TOOLS.iter().find(|tool| tool.name == name).unwrap()
    }

    #[test]
    fn every_tool_turns_into_a_command_that_parses() {
        // Give every argument of every tool a value of its kind.
        for tool in TOOLS {
            let mut arguments = Map::new();
            for field in tool.fields {
                // Some arguments cannot be given together.
                if matches!(
                    (tool.name, field.name),
                    ("corrode_render", "demo" | "focus_distance")
                        | ("corrode_frames", "every")
                        | ("corrode_attach", "scene")
                ) {
                    continue;
                }
                let value = match field.kind {
                    Kind::Text => json!("some text"),
                    Kind::Number => json!(0.5),
                    Kind::Whole => json!(16),
                    Kind::Flag => json!(true),
                    Kind::List => json!(["one", "two"]),
                    Kind::Choice(choices) => json!(choices[0]),
                };
                arguments.insert(field.name.into(), value);
            }
            let line = arguments_for(tool, &arguments).unwrap();
            if let Err(error) = Cli::try_parse_from(&line) {
                panic!("{}: {line:?}: {error}", tool.name);
            }
            // And with only what it must have.
            let needed: Map<String, Value> = arguments
                .into_iter()
                .filter(|(name, _)| {
                    schema_of(tool)["required"]
                        .as_array()
                        .unwrap()
                        .contains(&json!(name))
                        || (tool.name == "corrode_render" && name == "input")
                        || (tool.name == "corrode_example" && name == "output")
                        || (tool.name == "corrode_shotlist_images" && name == "project")
                })
                .collect();
            let line = arguments_for(tool, &needed).unwrap();
            if let Err(error) = Cli::try_parse_from(&line) {
                panic!("{}: {line:?}: {error}", tool.name);
            }
        }
    }

    #[test]
    fn builds_the_command_line_a_person_would_type() {
        let line = arguments_for(
            tool("corrode_shot"),
            &given(json!({
                "project": "film.json",
                "shot": "1A",
                "output": "out.png",
                "height": 270,
                "exposure": -1.5,
                "motion_blur": true,
                "passes": false,
                "frame": null,
            })),
        )
        .unwrap();
        assert_eq!(
            line,
            [
                "corrode",
                "shot",
                "film.json",
                "1A",
                "--output=out.png",
                "--height=270",
                "--motion-blur",
                "--exposure=-1.5"
            ]
        );
        // With no size or output, a modest picture in a temporary file.
        let line = arguments_for(
            tool("corrode_shot"),
            &given(json!({ "project": "film.json", "shot": "1A" })),
        )
        .unwrap();
        assert!(line[4].starts_with("--output=") && line[4].ends_with(".png"));
        assert_eq!(line[5..], ["--height", "540"]);
        // Describing without rendering writes nothing.
        let line = arguments_for(
            tool("corrode_shot"),
            &given(json!({ "project": "film.json", "shot": "1A", "render": false })),
        )
        .unwrap();
        assert!(!line.iter().any(|word| word.starts_with("--output")));

        let line = arguments_for(
            tool("corrode_shotlist_images"),
            &given(json!({ "sheets": ["a.png", "b.jpg"], "project": "film.json", "rows": 2, "columns": 3 })),
        )
        .unwrap();
        assert_eq!(
            line,
            [
                "corrode",
                "shotlist",
                "images",
                "a.png",
                "b.jpg",
                "--project=film.json",
                "--rows=2",
                "--columns=3"
            ]
        );
    }

    #[test]
    fn arguments_that_are_wrong_are_explained() {
        let shot = tool("corrode_shot");
        let error = arguments_for(shot, &given(json!({ "project": "film.json" }))).unwrap_err();
        assert!(error.contains("needs \"shot\""), "{error}");
        let error = arguments_for(
            shot,
            &given(json!({ "project": "film.json", "shot": "1A", "lens": 35 })),
        )
        .unwrap_err();
        assert!(
            error.contains("no argument \"lens\"") && error.contains("frame"),
            "{error}"
        );
        let error = arguments_for(
            shot,
            &given(json!({ "project": "film.json", "shot": "1A", "motion_blur": "yes" })),
        )
        .unwrap_err();
        assert!(error.contains("true or false"), "{error}");
    }

    #[test]
    fn speaks_the_protocol() {
        let hello = answer(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } },
        }))
        .unwrap();
        assert_eq!(hello["id"], 1);
        assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(hello["result"]["serverInfo"]["name"], "corrode");
        assert!(hello["result"]["capabilities"]["tools"].is_object());
        // A version this does not know is answered with the newest it does.
        let hello = answer(&json!({
            "jsonrpc": "2.0", "id": "a", "method": "initialize",
            "params": { "protocolVersion": "1999-01-01" },
        }))
        .unwrap();
        assert_eq!(hello["result"]["protocolVersion"], VERSIONS[0]);
        assert_eq!(hello["id"], "a");

        assert_eq!(
            answer(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })),
            None
        );
        assert_eq!(
            answer(&json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" })).unwrap()["result"],
            json!({})
        );
        let unknown =
            answer(&json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list" })).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);

        let listed = answer(&json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" })).unwrap();
        let tools = listed["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), TOOLS.len());
        for tool in tools {
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert!(tool["description"].as_str().unwrap().len() > 20);
        }
        let shot = tools
            .iter()
            .find(|tool| tool["name"] == "corrode_shot")
            .unwrap();
        assert_eq!(shot["inputSchema"]["required"], json!(["project", "shot"]));
        assert_eq!(
            shot["inputSchema"]["properties"]["renderer"]["enum"],
            json!(["preview", "reference"])
        );
    }

    #[test]
    fn tools_report_what_they_did_and_what_went_wrong() {
        let called = |name: &str, arguments: Value| {
            answer(&json!({
                "jsonrpc": "2.0", "id": 9, "method": "tools/call",
                "params": { "name": name, "arguments": arguments },
            }))
            .unwrap()
        };
        let listed = called("corrode_filmbacks", json!({}));
        assert_eq!(listed["result"]["isError"], false);
        let text = listed["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("super-35"));

        // A command that fails says why, as a result rather than a fault
        // of the protocol.
        let missing = called(
            "corrode_validate",
            json!({ "project": "/no/such/film.json" }),
        );
        assert_eq!(missing["result"]["isError"], true);
        let text = missing["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("could not read"), "{text}");

        let wrong = called(
            "corrode_shot",
            json!({ "project": "film.json", "shot": "1A", "height": "tall" }),
        );
        assert_eq!(wrong["result"]["isError"], true);
        assert!(
            wrong["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("invalid value"),
            "{wrong}"
        );

        assert_eq!(
            called("corrode_nothing", json!({}))["error"]["code"],
            -32602
        );
    }
}
