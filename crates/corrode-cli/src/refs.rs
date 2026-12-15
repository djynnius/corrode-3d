//! Working from references: `attach`, `shotlist`, `frames` and `compare`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use corrode_core::frame::Frame;
use corrode_core::time::FrameRate;
use corrode_film::compare::{self, Fit};
use corrode_film::panels::{self, Panel};
use corrode_film::project::Project;
use corrode_film::{burnin, shotlist};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::film::{self, ShotResult};
use crate::{
    AttachArgs, CompareArgs, CutArgs, FitArg, FramesArgs, Report, SceneArgs, ShotArgs,
    ShotlistDataArgs, ShotlistImagesArgs, ShotlistVideoArgs,
};

// ---------------------------------------------------------------------------
// Changing a project file.

/// A project file being changed. It is kept as plain JSON so that what
/// its writer put there stays as they put it.
pub(crate) struct Draft {
    path: PathBuf,
    value: Value,
    /// Whether the file is new.
    made: bool,
}

impl Draft {
    /// Open a project, or start one if there is none at the path.
    pub(crate) fn open(path: &Path, make: bool) -> Result<Self, String> {
        if !path.exists() && make {
            let name = path.file_stem().map_or("Untitled".into(), |stem| {
                stem.to_string_lossy().into_owned()
            });
            return Ok(Self {
                path: path.to_owned(),
                value: json!({
                    "corrode": corrode_film::project::FORMAT_VERSION,
                    "name": name,
                    "sets": { "stage": {} },
                    "sequences": [],
                }),
                made: true,
            });
        }
        // Refuse to build on a project that is already broken.
        film::load(path)?;
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        Ok(Self {
            path: path.to_owned(),
            value: serde_json::from_str(&text).map_err(|error| error.to_string())?,
            made: false,
        })
    }

    fn folder(&self) -> PathBuf {
        film::folder_of(&self.path)
    }

    /// How a file is written in the project: from the project's folder
    /// when it is inside it, otherwise in full.
    fn path_to(&self, file: &Path) -> String {
        let full = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let (folder, file) = (full(&self.folder()), full(file));
        match file.strip_prefix(&folder) {
            Ok(inside) => inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
            Err(_) => file.to_string_lossy().into_owned(),
        }
    }

    fn sequences(&mut self) -> &mut Vec<Value> {
        let project = self.value.as_object_mut().expect("projects are objects");
        project
            .entry("sequences")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .expect("checked on loading")
    }

    /// A shot by its name, to change.
    pub(crate) fn shot(&mut self, id: &str) -> Option<&mut Map<String, Value>> {
        let mut found = None;
        for sequence in self.sequences() {
            for scene in sequence["scenes"].as_array_mut().into_iter().flatten() {
                for shot in scene["shots"].as_array_mut().into_iter().flatten() {
                    if shot["id"].as_str() == Some(id) {
                        found = shot.as_object_mut();
                    }
                }
            }
        }
        found
    }

    /// Every shot id in the project.
    fn shot_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        for sequence in self.value["sequences"].as_array().into_iter().flatten() {
            for scene in sequence["scenes"].as_array().into_iter().flatten() {
                for shot in scene["shots"].as_array().into_iter().flatten() {
                    if let Some(id) = shot["id"].as_str() {
                        ids.insert(id.to_owned());
                    }
                }
            }
        }
        ids
    }

    /// Where a scene is: its sequence and its place in it.
    fn find_scene(&self, name: &str) -> Option<(usize, usize)> {
        let sequences = self.value["sequences"].as_array()?;
        for (s, sequence) in sequences.iter().enumerate() {
            for (c, scene) in sequence["scenes"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                if scene["name"].as_str() == Some(name) {
                    return Some((s, c));
                }
            }
        }
        None
    }

    /// The scene new shots go into, made if need be.
    fn scene(&mut self, wanted: &SceneArgs, named: Option<&str>) -> Result<(usize, usize), String> {
        let name = named.or(wanted.scene.as_deref());
        if let Some(found) = name.and_then(|name| self.find_scene(name)) {
            return Ok(found);
        }
        if name.is_none() {
            // The last scene there is.
            let sequences = self.sequences();
            if let Some((s, sequence)) = sequences.iter().enumerate().next_back()
                && let Some(count) = sequence["scenes"].as_array().map(Vec::len)
                && count > 0
            {
                return Ok((s, count - 1));
            }
        }

        let sets: Vec<String> = self.value["sets"]
            .as_object()
            .map(|sets| sets.keys().cloned().collect())
            .unwrap_or_default();
        let set = match (&wanted.set, sets.as_slice()) {
            (Some(set), _) if sets.contains(set) => set.clone(),
            (Some(set), _) => {
                return Err(format!(
                    "there is no set \"{set}\". Sets: {}.",
                    sets.join(", ")
                ));
            }
            (None, [only]) => only.clone(),
            (None, []) => {
                self.value["sets"] = json!({ "stage": {} });
                "stage".into()
            }
            (None, _) => {
                return Err(format!(
                    "a new scene needs a set, and the project has several: say which with --set. Sets: {}.",
                    sets.join(", ")
                ));
            }
        };
        let sequences = self.sequences();
        if sequences.is_empty() {
            sequences.push(json!({ "name": "Sequence 1", "scenes": [] }));
        }
        let s = sequences.len() - 1;
        let sequence = sequences[s].as_object_mut().expect("checked on loading");
        let scenes = sequence
            .entry("scenes")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .expect("checked on loading");
        let name = name.map_or_else(|| format!("Scene {}", scenes.len() + 1), str::to_owned);
        scenes.push(json!({ "name": name, "set": set, "shots": [] }));
        Ok((s, scenes.len() - 1))
    }

    fn scene_at(&mut self, (s, c): (usize, usize)) -> &mut Map<String, Value> {
        self.value["sequences"][s]["scenes"][c]
            .as_object_mut()
            .expect("checked on loading")
    }

    fn add_shot(&mut self, place: (usize, usize), shot: Value) {
        self.scene_at(place)
            .entry("shots")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .expect("checked on loading")
            .push(shot);
    }

    /// The names of the things on a scene's set, which shots may name as
    /// their subject.
    fn subjects(&self, (s, c): (usize, usize)) -> Vec<String> {
        let set = self.value["sequences"][s]["scenes"][c]["set"]
            .as_str()
            .unwrap_or_default();
        self.value["sets"][set]["objects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|object| object["id"].as_str().map(str::to_owned))
            .collect()
    }

    /// Check the project as changed and write it.
    pub(crate) fn save(&self) -> Result<(), String> {
        let text =
            serde_json::to_string_pretty(&self.value).expect("JSON always serialises") + "\n";
        Project::from_json(&text).map_err(|problems| {
            format!(
                "the project would not be sound, so it was left as it was:\n- {}",
                problems.join("\n- ")
            )
        })?;
        std::fs::write(&self.path, text)
            .map_err(|error| format!("could not write {}: {error}", self.path.display()))
    }
}

/// An id no shot has yet: the first free whole number from `next` on.
fn fresh_id(taken: &mut HashSet<String>, next: &mut u32) -> String {
    loop {
        let id = next.to_string();
        *next += 1;
        if taken.insert(id.clone()) {
            return id;
        }
    }
}

fn read_picture(path: &Path) -> Result<Frame, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    Frame::decode(&bytes).map_err(|error| format!("{}: {error}", path.display()))
}

fn write_picture(frame: &Frame, path: &Path) -> Result<(), String> {
    let png = frame.to_png().map_err(|error| error.to_string())?;
    std::fs::write(path, png)
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}

fn make_folder(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("could not make {}: {error}", folder.display()))
}

fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["png", "jpg", "jpeg"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

// ---------------------------------------------------------------------------
// attach

#[derive(Serialize)]
pub struct Attached {
    project: String,
    /// What the reference was attached to.
    to: String,
    /// The reference as written in the project.
    file: String,
    /// How many references that now has.
    references: usize,
}

impl Report for Attached {
    fn print_text(&self) {
        println!(
            "Attached {} to {} ({} in all).",
            self.file, self.to, self.references
        );
    }
}

pub fn attach(args: &AttachArgs) -> Result<Attached, String> {
    if !args.file.is_file() {
        return Err(format!("there is no file {}", args.file.display()));
    }
    let mut draft = Draft::open(&args.project, false)?;
    let mut reference = Map::new();
    let file = draft.path_to(&args.file);
    reference.insert("file".into(), file.clone().into());
    if !args.notes.is_empty() {
        reference.insert("notes".into(), args.notes.clone().into());
    }
    if let Some(time) = args.time {
        reference.insert("time_s".into(), json!(time));
    }

    let (to, holder) = if let Some(id) = &args.shot {
        let mut found = None;
        for sequence in draft.sequences() {
            for scene in sequence["scenes"].as_array_mut().into_iter().flatten() {
                for shot in scene["shots"].as_array_mut().into_iter().flatten() {
                    if shot["id"].as_str() == Some(id) {
                        found = shot.as_object_mut();
                    }
                }
            }
        }
        let shot = found.ok_or_else(|| format!("there is no shot \"{id}\" in the project"))?;
        (format!("shot {id}"), shot)
    } else if let Some(name) = &args.scene {
        let place = draft
            .find_scene(name)
            .ok_or_else(|| format!("there is no scene \"{name}\" in the project"))?;
        (format!("scene {name}"), draft.scene_at(place))
    } else {
        (
            "the project".to_owned(),
            draft.value.as_object_mut().expect("projects are objects"),
        )
    };
    let references = holder
        .entry("references")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("\"references\" should be a list")?;
    references.push(Value::Object(reference));
    let count = references.len();
    draft.save()?;
    Ok(Attached {
        project: args.project.display().to_string(),
        to,
        file,
        references: count,
    })
}

// ---------------------------------------------------------------------------
// shotlist images

#[derive(Serialize)]
struct PanelMade {
    file: String,
    /// Where on the sheet the panel is, in pixels from its top left.
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// The shot made for it, when the panels went into a project.
    shot: Option<String>,
}

#[derive(Serialize)]
struct SheetSplit {
    sheet: String,
    /// `found` when the panels were found on the sheet, `grid` when it
    /// was divided evenly as told.
    method: &'static str,
    /// The sheet with each panel outlined and numbered, to check by eye.
    overview: String,
    panels: Vec<PanelMade>,
}

#[derive(Serialize)]
pub struct SheetsSplit {
    project: Option<String>,
    /// The scene the shots were added to.
    scene: Option<String>,
    sheets: Vec<SheetSplit>,
    /// Ids of the shots made, in reading order. Each is a stub with its
    /// panel as reference: give it a subject, size and so on.
    shots_added: Vec<String>,
    warnings: Vec<String>,
}

impl Report for SheetsSplit {
    fn print_text(&self) {
        for sheet in &self.sheets {
            println!(
                "{}: {} panels ({}); check {}",
                sheet.sheet,
                sheet.panels.len(),
                sheet.method,
                sheet.overview
            );
        }
        if let (Some(project), Some(scene)) = (&self.project, &self.scene) {
            println!(
                "Added {} shots to scene \"{scene}\" of {project}.",
                self.shots_added.len()
            );
        }
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
    }

    fn pictures(&self) -> Vec<PathBuf> {
        self.sheets
            .iter()
            .map(|sheet| PathBuf::from(&sheet.overview))
            .collect()
    }
}

/// A sheet with its panels outlined and named, no more than 1600 pixels
/// across.
fn overview(sheet: &Frame, panels: &[Panel], names: &[String]) -> Frame {
    let width = sheet.width.min(1600);
    let height = ((u64::from(sheet.height) * u64::from(width) / u64::from(sheet.width.max(1)))
        as u32)
        .max(1);
    let mut picture = sheet.resized(width, height);
    let scale = f64::from(width) / f64::from(sheet.width);
    let red = [230, 30, 30, 255];
    let thick = (width / 400).max(2);
    for (panel, name) in panels.iter().zip(names) {
        let left = (f64::from(panel.x) * scale) as u32;
        let top = (f64::from(panel.y) * scale) as u32;
        let right = ((f64::from(panel.x + panel.width) * scale) as u32).min(width);
        let bottom = ((f64::from(panel.y + panel.height) * scale) as u32).min(height);
        for y in top..bottom {
            for x in left..right {
                let edge = x < left + thick
                    || x + thick >= right
                    || y < top + thick
                    || y + thick >= bottom;
                if edge {
                    let at = ((y * width + x) * 4) as usize;
                    picture.rgba[at..at + 4].copy_from_slice(&red);
                }
            }
        }
        let size = (width / 320).max(2);
        let plate = Frame::filled(
            burnin::text_width(name, size) + 4 * size,
            11 * size,
            [230, 30, 30],
        );
        picture.paste(&plate, left, top);
        burnin::draw_text(
            &mut picture,
            i64::from(left + 2 * size),
            i64::from(top + 2 * size),
            size,
            name,
            [255, 255, 255],
        );
    }
    picture
}

pub fn shotlist_images(args: &ShotlistImagesArgs) -> Result<SheetsSplit, String> {
    let mut draft = match &args.project {
        Some(project) => Some(Draft::open(project, true)?),
        None => None,
    };
    let folder = match (&args.output, &draft) {
        (Some(output), _) => output.clone(),
        (None, Some(draft)) => draft.folder().join("references"),
        (None, None) => unreachable!("the arguments require one or the other"),
    };
    make_folder(&folder)?;
    let place = match &mut draft {
        Some(draft) => Some(draft.scene(&args.scene, None)?),
        None => None,
    };
    let mut taken = draft.as_ref().map(Draft::shot_ids).unwrap_or_default();
    let mut next_id = 1;

    let mut split = SheetsSplit {
        project: args.project.as_ref().map(|path| path.display().to_string()),
        scene: None,
        sheets: Vec::new(),
        shots_added: Vec::new(),
        warnings: Vec::new(),
    };
    let mut stems = HashSet::new();
    for path in &args.sheets {
        let sheet = read_picture(path)?;
        let (found, method) = match (args.rows, args.columns) {
            (Some(rows), Some(columns)) => (panels::grid(&sheet, rows, columns), "grid"),
            _ => (panels::find(&sheet), "found"),
        };
        if found.is_empty() {
            split.warnings.push(format!(
                "no panels were found on {}. Look at it and say how it is divided with --rows and --columns.",
                path.display()
            ));
        }
        // Sheets of the same name in different folders must not write
        // over each other's panels.
        let mut stem = path
            .file_stem()
            .map_or("sheet".into(), |stem| stem.to_string_lossy().into_owned());
        while !stems.insert(stem.clone()) {
            stem.push('_');
        }

        let mut made = Vec::new();
        let mut names = Vec::new();
        for (index, panel) in found.iter().enumerate() {
            let file = folder.join(format!("{stem}-{:02}.png", index + 1));
            write_picture(
                &sheet.cropped(panel.x, panel.y, panel.width, panel.height),
                &file,
            )?;
            let shot = match (&mut draft, place) {
                (Some(draft), Some(place)) => {
                    let id = fresh_id(&mut taken, &mut next_id);
                    let reference = draft.path_to(&file);
                    draft.add_shot(
                        place,
                        json!({ "id": id, "references": [{ "file": reference }] }),
                    );
                    split.shots_added.push(id.clone());
                    Some(id)
                }
                _ => None,
            };
            names.push(shot.clone().unwrap_or_else(|| (index + 1).to_string()));
            made.push(PanelMade {
                file: file.display().to_string(),
                x: panel.x,
                y: panel.y,
                width: panel.width,
                height: panel.height,
                shot,
            });
        }
        let overview_file = folder.join(format!("{stem}-panels.png"));
        write_picture(&overview(&sheet, &found, &names), &overview_file)?;
        split.sheets.push(SheetSplit {
            sheet: path.display().to_string(),
            method,
            overview: overview_file.display().to_string(),
            panels: made,
        });
    }
    if let (Some(draft), Some(place)) = (&mut draft, place) {
        split.scene = draft.scene_at(place)["name"].as_str().map(str::to_owned);
        if !split.shots_added.is_empty() || draft.made {
            draft.save()?;
        }
    }
    Ok(split)
}

// ---------------------------------------------------------------------------
// shotlist data

#[derive(Serialize)]
pub struct ShotsRead {
    project: String,
    /// The scenes shots were added to.
    scenes: Vec<String>,
    /// Ids of the shots made, in the order of the list. Those without a
    /// subject are stubs to fill in.
    shots_added: Vec<String>,
    /// What could not be placed, and where it was put instead.
    warnings: Vec<String>,
}

impl Report for ShotsRead {
    fn print_text(&self) {
        println!(
            "Added {} shots to {} (scenes: {}).",
            self.shots_added.len(),
            self.project,
            self.scenes.join(", ")
        );
        for warning in &self.warnings {
            println!("Warning: {warning}");
        }
    }
}

pub fn shotlist_data(args: &ShotlistDataArgs) -> Result<ShotsRead, String> {
    let text = std::fs::read_to_string(&args.file)
        .map_err(|error| format!("could not read {}: {error}", args.file.display()))?;
    let mut draft = Draft::open(&args.project, true)?;
    let default_place = draft.scene(&args.scene, None)?;
    // Names a shot may give as its subject: everything on the sets.
    let subjects: Vec<String> = draft.value["sets"]
        .as_object()
        .into_iter()
        .flat_map(|sets| sets.values())
        .flat_map(|set| set["objects"].as_array().into_iter().flatten())
        .filter_map(|object| object["id"].as_str().map(str::to_owned))
        .collect();
    let as_json = args
        .file
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        || text.trim_start().starts_with(['[', '{']);
    let list = if as_json {
        shotlist::from_json(&text, &subjects)
    } else {
        shotlist::from_table(&shotlist::parse_table(&text), &subjects)
    }
    .map_err(|error| format!("{}: {error}", args.file.display()))?;

    let mut read = ShotsRead {
        project: args.project.display().to_string(),
        scenes: Vec::new(),
        shots_added: Vec::new(),
        warnings: list.warnings,
    };
    let taken = draft.shot_ids();
    let mut seen = HashSet::new();
    for row in list.rows {
        let id = row.shot["id"].as_str().unwrap_or_default().to_owned();
        if taken.contains(&id) {
            return Err(format!(
                "the project already has a shot \"{id}\". Nothing was added: remove it from the list or the project."
            ));
        }
        if !seen.insert(id.clone()) {
            return Err(format!("the list has two shots called \"{id}\""));
        }
        // A list with a scene column says where each shot goes, unless
        // one scene was asked for.
        let place = match (&args.scene.scene, &row.scene) {
            (None, Some(scene)) => draft.scene(&args.scene, Some(scene))?,
            _ => default_place,
        };
        let mut shot = row.shot;
        // A subject must be on the scene's own set.
        if let Some(subject) = shot.get("subject").and_then(Value::as_str)
            && !draft.subjects(place).iter().any(|known| known == subject)
        {
            let subject = subject.to_owned();
            shot.remove("subject");
            let notes = shot
                .get("notes")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let notes = format!("{notes} [subject: {subject}]").trim().to_owned();
            shot.insert("notes".into(), notes.into());
            read.warnings.push(format!(
                "shot {id}: \"{subject}\" is not on the scene's set; it was kept in the notes"
            ));
        }
        // A shot that can be filmed must say how far its move goes, and
        // shot lists seldom do. Say so, rather than leave it unusable.
        if shot.contains_key("subject")
            && let Some(kind) = shot.get("move").and_then(|a_move| a_move["type"].as_str())
        {
            let turns = ["pan", "tilt", "arc"]
                .iter()
                .any(|turn| kind.starts_with(turn));
            let (field, amount, said) = if turns {
                ("angle_deg", 15.0, "15 degrees")
            } else {
                ("distance_m", 0.5, "0.5 m")
            };
            let kind = kind.to_owned();
            shot["move"][field] = json!(amount);
            read.warnings.push(format!(
                "shot {id}: the list does not say how far the {kind} goes; {said} was put in for now"
            ));
        }
        let scene = draft.scene_at(place)["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if !read.scenes.contains(&scene) {
            read.scenes.push(scene);
        }
        draft.add_shot(place, Value::Object(shot));
        read.shots_added.push(id);
    }
    // A scene made ready for shots that all went elsewhere is not wanted.
    for sequence in draft.sequences() {
        if let Some(scenes) = sequence["scenes"].as_array_mut() {
            scenes.retain(|scene| {
                scene["shots"]
                    .as_array()
                    .is_some_and(|shots| !shots.is_empty())
                    || !scene["name"]
                        .as_str()
                        .is_some_and(|name| name.starts_with("Scene "))
            });
        }
    }
    draft.save()?;
    Ok(read)
}

// ---------------------------------------------------------------------------
// Films, through ffmpeg.

fn tool_failed(tool: &str, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        format!(
            "this needs {tool}, which was not found on this machine. Install ffmpeg and try again."
        )
    } else {
        format!("could not run {tool}: {error}")
    }
}

struct Film {
    duration_s: f64,
    frame_rate: FrameRate,
    /// The frame rate as the file gives it.
    frame_rate_text: String,
}

fn probe(video: &Path) -> Result<Film, String> {
    if !video.is_file() {
        return Err(format!("there is no file {}", video.display()));
    }
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
        .arg("stream=r_frame_rate:format=duration")
        .args(["-of", "default=noprint_wrappers=1"])
        .arg(video)
        .output()
        .map_err(|error| tool_failed("ffprobe", &error))?;
    if !output.status.success() {
        return Err(format!(
            "{} could not be read as a film: {}",
            video.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .map(str::trim)
    };
    let frame_rate_text = value("r_frame_rate")
        .ok_or_else(|| format!("{} has no pictures in it", video.display()))?
        .to_owned();
    let duration_s = value("duration")
        .and_then(|duration| duration.parse::<f64>().ok())
        .filter(|duration| *duration > 0.0)
        .ok_or_else(|| format!("{} does not say how long it is", video.display()))?;
    Ok(Film {
        duration_s,
        frame_rate: frame_rate_text
            .trim_end_matches("/1")
            .parse()
            .unwrap_or(FrameRate::FPS_24),
        frame_rate_text,
    })
}

/// The times of a film's cuts, in seconds from its start.
fn find_cuts(video: &Path, film: &Film, cuts: &CutArgs) -> Result<Vec<f64>, String> {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(video)
        .args(["-an", "-vf"])
        .arg(format!("select='gt(scene,{})',showinfo", cuts.threshold))
        .args(["-f", "null", "-"])
        .output()
        .map_err(|error| tool_failed("ffmpeg", &error))?;
    if !output.status.success() {
        return Err(format!(
            "ffmpeg could not read {}: {}",
            video.display(),
            String::from_utf8_lossy(&output.stderr)
                .lines()
                .last()
                .unwrap_or_default()
        ));
    }
    let mut times: Vec<f64> = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| line.contains("showinfo"))
        .filter_map(|line| {
            let rest = line.split("pts_time:").nth(1)?;
            rest.split_whitespace().next()?.parse().ok()
        })
        .collect();
    times.sort_by(f64::total_cmp);
    // Leave out cuts that follow too closely on the one before, or on
    // either end of the film.
    let mut kept: Vec<f64> = Vec::new();
    for time in times {
        let last = kept.last().copied().unwrap_or(0.0);
        if time - last >= cuts.min_seconds.max(1e-3) && film.duration_s - time >= cuts.min_seconds {
            kept.push(time);
        }
    }
    Ok(kept)
}

/// Write the frame of a film at a time as a PNG.
fn grab(video: &Path, time_s: f64, to: &Path) -> Result<(), String> {
    let output = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-ss", &format!("{time_s:.4}"), "-i"])
        .arg(video)
        .args(["-frames:v", "1", "-update", "1"])
        .arg(to)
        .output()
        .map_err(|error| tool_failed("ffmpeg", &error))?;
    if !output.status.success() || !to.is_file() {
        return Err(format!(
            "ffmpeg could not take a frame at {time_s:.2} s from {}: {}",
            video.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

fn timecode(film: &Film, time_s: f64) -> String {
    let frame = (time_s * film.frame_rate.as_f64()).round().max(0.0) as u64;
    film.frame_rate.timecode(frame, false).to_string()
}

/// The stretches of a film between its cuts, as (start, end).
fn stretches(film: &Film, cuts: &[f64]) -> Vec<(f64, f64)> {
    let mut edges = vec![0.0];
    edges.extend_from_slice(cuts);
    edges.push(film.duration_s);
    edges.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

// ---------------------------------------------------------------------------
// frames

#[derive(Serialize)]
struct FrameTaken {
    file: String,
    time_s: f64,
    /// Counting from 00:00:00:00 at the start of the film.
    timecode: String,
    /// With --cuts: how long the shot the frame is from runs.
    shot_seconds: Option<f64>,
}

#[derive(Serialize)]
pub struct FramesTaken {
    video: String,
    duration_s: f64,
    frame_rate: String,
    /// With --cuts: when each cut falls, in seconds.
    cuts_s: Option<Vec<f64>>,
    frames: Vec<FrameTaken>,
    /// All the frames on one sheet, each with its timecode.
    contact_sheet: String,
}

impl Report for FramesTaken {
    fn print_text(&self) {
        for frame in &self.frames {
            println!(
                "{}  {:>8.2} s  {}{}",
                frame.timecode,
                frame.time_s,
                frame.file,
                frame.shot_seconds.map_or(String::new(), |seconds| format!(
                    "  (shot of {seconds:.2} s)"
                ))
            );
        }
        println!(
            "{} frames from {:.2} s of film; contact sheet {}.",
            self.frames.len(),
            self.duration_s,
            self.contact_sheet
        );
    }

    fn pictures(&self) -> Vec<PathBuf> {
        vec![PathBuf::from(&self.contact_sheet)]
    }
}

/// The most frames taken from one film at a time.
const MOST_FRAMES: usize = 400;

pub fn frames(args: &FramesArgs) -> Result<FramesTaken, String> {
    let film = probe(&args.video)?;
    make_folder(&args.output)?;
    let mut cuts_found = None;
    // The times to take frames at, and for cuts how long each shot is.
    let times: Vec<(f64, Option<f64>)> = if args.at_cuts {
        let cuts = find_cuts(&args.video, &film, &args.cuts)?;
        let times = stretches(&film, &cuts)
            .into_iter()
            .map(|(start, end)| ((start + end) / 2.0, Some(end - start)))
            .collect();
        cuts_found = Some(cuts);
        times
    } else {
        let every = args.every.unwrap_or(film.duration_s / 12.0).max(1e-3);
        let count = (film.duration_s / every).ceil() as usize;
        (0..count)
            // The middle of each stretch, so that the first frame is not
            // the black one films often start on.
            .map(|index| {
                (
                    ((index as f64 + 0.5) * every).min(film.duration_s - 1e-3),
                    None,
                )
            })
            .collect()
    };
    if times.len() > MOST_FRAMES {
        return Err(format!(
            "that would be {} frames; take at most {MOST_FRAMES} at a time, with a larger --every",
            times.len()
        ));
    }

    let mut taken = Vec::new();
    let mut pictures = Vec::new();
    for (index, (time_s, shot_seconds)) in times.into_iter().enumerate() {
        let file = args.output.join(format!("frame_{:04}.png", index + 1));
        grab(&args.video, time_s, &file)?;
        let code = timecode(&film, time_s);
        pictures.push((read_picture(&file)?, code.clone()));
        taken.push(FrameTaken {
            file: file.display().to_string(),
            time_s,
            timecode: code,
            shot_seconds,
        });
    }
    let sheet = args.output.join("contact_sheet.png");
    write_picture(
        &compare::contact_sheet(&pictures, args.columns, 320),
        &sheet,
    )?;
    Ok(FramesTaken {
        video: args.video.display().to_string(),
        duration_s: film.duration_s,
        frame_rate: film.frame_rate_text,
        cuts_s: cuts_found,
        frames: taken,
        contact_sheet: sheet.display().to_string(),
    })
}

// ---------------------------------------------------------------------------
// shotlist video

#[derive(Serialize)]
struct CutShot {
    id: String,
    /// When the shot starts in the film, in seconds.
    start_s: f64,
    seconds: f64,
    /// A frame from the middle of it, attached as its reference.
    picture: String,
}

#[derive(Serialize)]
pub struct VideoShots {
    project: String,
    scene: String,
    video: String,
    duration_s: f64,
    frame_rate: String,
    /// One stub for each shot of the film, as long as it runs.
    shots_added: Vec<CutShot>,
    contact_sheet: String,
}

impl Report for VideoShots {
    fn print_text(&self) {
        for shot in &self.shots_added {
            println!(
                "{:<6} from {:>7.2} s for {:>6.2} s  {}",
                shot.id, shot.start_s, shot.seconds, shot.picture
            );
        }
        println!(
            "Added {} shots to scene \"{}\" of {}; contact sheet {}.",
            self.shots_added.len(),
            self.scene,
            self.project,
            self.contact_sheet
        );
    }

    fn pictures(&self) -> Vec<PathBuf> {
        vec![PathBuf::from(&self.contact_sheet)]
    }
}

pub fn shotlist_video(args: &ShotlistVideoArgs) -> Result<VideoShots, String> {
    let film = probe(&args.video)?;
    let cuts = find_cuts(&args.video, &film, &args.cuts)?;
    let mut draft = Draft::open(&args.project, true)?;
    let place = draft.scene(&args.scene, None)?;
    let folder = draft.folder().join("references");
    make_folder(&folder)?;
    let stem = args
        .video
        .file_stem()
        .map_or("film".into(), |stem| stem.to_string_lossy().into_owned());
    let video_path = draft.path_to(&args.video);

    let mut taken = draft.shot_ids();
    let mut next_id = 1;
    let mut shots = Vec::new();
    let mut pictures = Vec::new();
    for (index, (start, end)) in stretches(&film, &cuts).into_iter().enumerate() {
        let middle = (start + end) / 2.0;
        let file = folder.join(format!("{stem}-{:03}.png", index + 1));
        grab(&args.video, middle, &file)?;
        let id = fresh_id(&mut taken, &mut next_id);
        // To the nearest thousandth, which is finer than any frame.
        let seconds = ((end - start) * 1000.0).round() / 1000.0;
        draft.add_shot(
            place,
            json!({
                "id": id,
                "seconds": seconds,
                "references": [
                    { "file": draft.path_to(&file) },
                    { "file": video_path, "time_s": (middle * 1000.0).round() / 1000.0 },
                ],
            }),
        );
        pictures.push((
            read_picture(&file)?,
            format!("{id} {}", timecode(&film, start)),
        ));
        shots.push(CutShot {
            id,
            start_s: start,
            seconds,
            picture: file.display().to_string(),
        });
    }
    let sheet = folder.join(format!("{stem}-shots.png"));
    write_picture(&compare::contact_sheet(&pictures, 4, 320), &sheet)?;
    let scene = draft.scene_at(place)["name"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    draft.save()?;
    Ok(VideoShots {
        project: args.project.display().to_string(),
        scene,
        video: args.video.display().to_string(),
        duration_s: film.duration_s,
        frame_rate: film.frame_rate_text,
        shots_added: shots,
        contact_sheet: sheet.display().to_string(),
    })
}

// ---------------------------------------------------------------------------
// compare

#[derive(Serialize)]
struct Files {
    render: String,
    /// The reference, made the size of the render.
    reference: String,
    side_by_side: String,
    overlay: String,
    difference: String,
}

#[derive(Serialize)]
struct LikenessFound {
    /// Mean difference in brightness, from 0 (the same) to 1.
    mean_difference: f64,
    rms_difference: f64,
    /// How well outlines line up, whatever the shading: 1 is the same
    /// places, about 0 is no relation. Watch this when matching a drawing.
    outline_match: f64,
}

#[derive(Serialize)]
pub struct Compared {
    /// The reference the shot was compared with.
    reference: String,
    /// For a film: the moment used, in seconds.
    reference_time_s: Option<f64>,
    files: Files,
    likeness: LikenessFound,
    /// The shot as it was rendered: camera, subject, focus and light.
    shot: ShotResult,
}

impl Report for Compared {
    fn print_text(&self) {
        Report::print_text(&self.shot);
        println!(
            "Against {}: outlines match {:.2}, mean difference {:.3}.",
            self.reference, self.likeness.outline_match, self.likeness.mean_difference
        );
        println!(
            "Wrote {}, {} and {}.",
            self.files.side_by_side, self.files.overlay, self.files.difference
        );
    }

    fn succeeded(&self) -> bool {
        Report::succeeded(&self.shot)
    }

    fn pictures(&self) -> Vec<PathBuf> {
        vec![
            PathBuf::from(&self.files.side_by_side),
            PathBuf::from(&self.files.overlay),
        ]
    }
}

pub fn compare(args: CompareArgs) -> Result<Compared, String> {
    let project = film::load(&args.project)?;
    let entry = project.shot(&args.shot)?;
    let folder = film::folder_of(&args.project);
    make_folder(&args.output)?;

    // Which reference: one of the shot's by number, or any file.
    let listed = &entry.shot.references;
    let (file, time_s) = match args.with.as_deref() {
        Some(text) if text.parse::<usize>().is_ok() => {
            let index: usize = text.parse().expect("just checked");
            let reference = listed.get(index).ok_or_else(|| {
                format!(
                    "shot \"{}\" has {} references, numbered from 0, so there is no number {index}",
                    args.shot,
                    listed.len()
                )
            })?;
            (folder.join(&reference.file), reference.time_s)
        }
        Some(path) => (PathBuf::from(path), None),
        None => {
            let reference = listed.first().ok_or_else(|| {
                format!(
                    "shot \"{}\" has no reference to compare with. Attach one with `corrode attach {} FILE --shot {}`, or name a file with --with.",
                    args.shot,
                    args.project.display(),
                    args.shot
                )
            })?;
            (folder.join(&reference.file), reference.time_s)
        }
    };
    if !file.is_file() {
        return Err(format!("the reference {} is not there", file.display()));
    }
    let (reference, reference_time_s) = if is_picture(&file) {
        (read_picture(&file)?, None)
    } else {
        let time = time_s.unwrap_or(0.0);
        let grabbed = args.output.join("reference_frame.png");
        grab(&file, time, &grabbed)?;
        (read_picture(&grabbed)?, Some(time))
    };

    let render_file = args.output.join("render.png");
    let shot = film::shot(&ShotArgs {
        project: args.project.clone(),
        shot: args.shot.clone(),
        frame: args.frame,
        output: Some(render_file.clone()),
        width: args.width,
        height: args.height,
        dof_samples: 64,
        motion_blur: false,
        look: args.look,
        reference: args.reference,
    })?;
    let render = read_picture(&render_file)?;
    let fit = match args.fit {
        FitArg::Contain => Fit::Contain,
        FitArg::Cover => Fit::Cover,
        FitArg::Stretch => Fit::Stretch,
    };
    let reference = compare::fitted(&reference, render.width, render.height, fit);
    let likeness = compare::likeness(&render, &reference);

    let files = Files {
        render: render_file.display().to_string(),
        reference: args.output.join("reference.png").display().to_string(),
        side_by_side: args.output.join("side_by_side.png").display().to_string(),
        overlay: args.output.join("overlay.png").display().to_string(),
        difference: args.output.join("difference.png").display().to_string(),
    };
    write_picture(&reference, Path::new(&files.reference))?;
    write_picture(
        &compare::side_by_side(&render, &reference),
        Path::new(&files.side_by_side),
    )?;
    write_picture(
        &compare::overlay(&render, &reference, args.opacity as f32),
        Path::new(&files.overlay),
    )?;
    write_picture(
        &compare::difference(&render, &reference),
        Path::new(&files.difference),
    )?;
    Ok(Compared {
        reference: file.display().to_string(),
        reference_time_s,
        files,
        likeness: LikenessFound {
            mean_difference: likeness.mean_difference,
            rms_difference: likeness.rms_difference,
            outline_match: likeness.outline_match,
        },
        shot,
    })
}
