//! What the viewer is showing, and where in it the viewer is.
//!
//! Nothing here knows about windows or graphics devices: the player keeps
//! the place on the timeline, the camera being looked through and what is
//! switched on, and says what picture each moment needs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use corrode_core::frame::Frame;
use corrode_core::glam::{Quat, Vec3};
use corrode_core::grade::Lut;
use corrode_core::render::{Exposure, RenderSettings};
use corrode_core::scene::{Projection, Scene, View};
use corrode_film::notes::{Note, Notes};
use corrode_film::project::{Project, Shot};
use corrode_film::query;
use corrode_film::solve::{Gate, ShotCamera};
use corrode_film::stage::{self, Stage};

use crate::clip::{Clip, is_film};
use crate::picker::Picker;

/// Where the files a project names are read from.
pub enum Files {
    /// Beside the project file.
    Folder(PathBuf),
    /// Already read, by the names the project gives them. This is how a
    /// browser, which has no folders, is given them.
    Held(HashMap<String, Vec<u8>>),
}

impl Files {
    pub fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::Folder(folder) => {
                let path = folder.join(name);
                std::fs::read(&path)
                    .map_err(|error| format!("could not read {}: {error}", path.display()))
            }
            Self::Held(held) => held
                .get(name)
                // Files picked one by one come without their folders.
                .or_else(|| held.get(name.rsplit(['/', '\\']).next()?))
                .cloned()
                .ok_or_else(|| format!("the file {name} was not loaded")),
        }
    }
}

/// Something the person watching can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    PlayPause,
    PreviousShot,
    NextShot,
    StepBack,
    StepForward,
    First,
    Last,
    /// In a film, leave the shot's camera to look around, or go back to
    /// it. In a single scene, look through its next camera.
    Camera,
    /// Lay the shot's reference over the picture, in steps from faint to
    /// solid and then off.
    Overlay,
    OverlayMore,
    OverlayLess,
    /// Switch between the preview and the reference renderer.
    Renderer,
    /// Show or hide everything but the picture.
    Hud,
    /// Write a note on the frame being shown.
    Note,
    /// Choose a file to open.
    Open,
}

/// Where notes are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keep {
    /// They cannot be: the film did not come from a file.
    Nowhere,
    File(PathBuf),
    /// By the page the viewer is on: see [`Player::take_notes`].
    Page,
}

/// What is open over the picture and takes what is typed.
enum Panel {
    Files(Picker),
    Writing {
        slot: usize,
        frame: u32,
        text: String,
    },
}

/// Words in a box over the picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub lines: Vec<String>,
    /// The line picked out, in a list to choose from.
    pub chosen: Option<usize>,
    pub help: &'static str,
}

/// A camera that circles a point, for looking around a set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub target: Vec3,
    /// Radians round the vertical, and up from level.
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub projection: Projection,
}

impl Orbit {
    /// Start where `view` is, circling the point `distance` metres in
    /// front of it.
    pub fn from_view(view: &View, distance: f32) -> Self {
        let forward = view.rotation * Vec3::NEG_Z;
        let distance = distance.max(0.05);
        Self {
            target: view.position + forward * distance,
            yaw: (-forward.x).atan2(-forward.z),
            pitch: forward.y.clamp(-1.0, 1.0).asin(),
            distance,
            projection: view.projection,
        }
    }

    fn rotation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(self.pitch)
    }

    pub fn view(&self) -> View {
        let rotation = self.rotation();
        View {
            position: self.target + rotation * Vec3::Z * self.distance,
            rotation,
            projection: self.projection,
            lens: None,
        }
    }

    /// Swing round the target. Amounts are fractions of the picture's
    /// height the pointer moved: right and down are positive.
    pub fn turn(&mut self, right: f32, down: f32) {
        const LIMIT: f32 = 1.55;
        self.yaw -= right * 3.0;
        self.pitch = (self.pitch - down * 3.0).clamp(-LIMIT, LIMIT);
    }

    /// Move the target, and the camera with it, across the picture.
    pub fn slide(&mut self, right: f32, down: f32) {
        let rotation = self.rotation();
        // What is under the pointer stays under it.
        let reach = match self.projection {
            Projection::Perspective { yfov, .. } => 2.0 * self.distance * (yfov / 2.0).tan(),
            Projection::Orthographic { ymag, .. } => 2.0 * ymag,
        };
        self.target += rotation * Vec3::new(-right, down, 0.0) * reach;
    }

    /// Come closer (`factor` below 1) or go further away.
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.05, 5_000.0);
    }
}

/// One shot's place on the timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub id: String,
    pub start: u64,
    pub frames: u32,
    /// Not blocked yet: it has no subject and no camera.
    pub stub: bool,
}

/// What the picture area shows.
pub enum Look {
    /// The scene from [`Player::scene`], drawn through a camera.
    Render {
        view: View,
        settings: RenderSettings,
    },
    /// A still picture, or an empty card. `key` changes when the picture
    /// does.
    Card {
        picture: Option<Arc<Frame>>,
        key: u64,
    },
}

/// The words and numbers shown around the picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readout {
    pub title: String,
    /// What went wrong or is missing, if anything.
    pub note: String,
    pub shot: String,
    pub timecode: String,
    pub frame: u64,
    pub total: u64,
    /// The block of the timeline the frame is in.
    pub block: usize,
    pub playing: bool,
    pub camera: String,
    pub free: bool,
    /// Percent of the reference laid over the picture, when it is.
    pub overlay: Option<u32>,
    pub has_reference: bool,
    pub reference_renderer: bool,
    /// Frames of the film with notes still to deal with.
    pub marks: Vec<u64>,
    pub card: Option<Card>,
}

struct Slot {
    path: [usize; 3],
    start: u64,
    frames: u32,
}

/// The shot the film is at, opened for showing.
struct Open {
    slot: usize,
    camera: Result<ShotCamera, String>,
    /// The frame of the shot the set is posed for.
    posed: u64,
}

struct Film {
    project: Project,
    files: Files,
    gate: Gate,
    slots: Vec<Slot>,
    blocks: Vec<Block>,
    stages: HashMap<String, Result<Stage, String>>,
    open: Option<Open>,
    /// The still picture to compare each shot with, found on first need.
    stills: HashMap<usize, Option<Arc<Frame>>>,
    /// The film the shot being looked at is compared with, by its slot.
    clip: Option<(usize, Clip)>,
    /// Shots whose film turned out not to be readable.
    unreadable: HashSet<usize>,
    notes: Notes,
    keep: Keep,
    /// The show LUT, until the screen has taken it.
    lut: Option<Lut>,
}

impl Film {
    fn shot(&self, slot: usize) -> &Shot {
        let [sequence, scene, shot] = self.slots[slot].path;
        &self.project.sequences[sequence].scenes[scene].shots[shot]
    }

    fn set_of(&self, slot: usize) -> &str {
        let [sequence, scene, _] = self.slots[slot].path;
        &self.project.sequences[sequence].scenes[scene].set
    }

    fn slot_at(&self, frame: u64) -> usize {
        self.slots
            .iter()
            .rposition(|slot| slot.start <= frame)
            .unwrap_or(0)
    }

    /// The first picture among a shot's references, or failing that its
    /// scene's.
    fn still(&mut self, slot: usize) -> Option<Arc<Frame>> {
        if !self.stills.contains_key(&slot) {
            let [sequence, scene, _] = self.slots[slot].path;
            let scene = &self.project.sequences[sequence].scenes[scene];
            let found = self
                .shot(slot)
                .references
                .iter()
                .chain(&scene.references)
                .find_map(|reference| {
                    let bytes = self.files.read(&reference.file).ok()?;
                    Frame::decode(&bytes).ok()
                })
                .map(Arc::new);
            self.stills.insert(slot, found);
        }
        self.stills[&slot].clone()
    }

    /// The first film among a shot's references, or failing that its
    /// scene's, and where in it the shot's first frame is, in seconds.
    ///
    /// A reference's `time_s` is the moment that matters, and that goes
    /// with the middle of the shot. Without one the film and the shot
    /// start together.
    fn film_of(&self, slot: usize) -> Option<(PathBuf, f64)> {
        let Files::Folder(folder) = &self.files else {
            return None;
        };
        if self.unreadable.contains(&slot) {
            return None;
        }
        let [sequence, scene, _] = self.slots[slot].path;
        let scene = &self.project.sequences[sequence].scenes[scene];
        let half = f64::from(self.slots[slot].frames) / 2.0 / self.project.frame_rate().as_f64();
        self.shot(slot)
            .references
            .iter()
            .chain(&scene.references)
            .filter(|reference| is_film(&reference.file))
            .map(|reference| {
                let start = reference.time_s.map_or(0.0, |moment| moment - half);
                (folder.join(&reference.file), start)
            })
            .find(|(path, _)| path.is_file())
    }

    fn has_reference(&mut self, slot: usize) -> bool {
        self.film_of(slot).is_some() || self.still(slot).is_some()
    }

    /// What to compare a frame of a shot with: the same moment of its film,
    /// or its still. The number changes with the picture.
    fn reference(&mut self, slot: usize, local: u64) -> Option<(u64, Arc<Frame>)> {
        if let Some((path, start)) = self.film_of(slot) {
            let rate = self.project.frame_rate();
            if self.clip.as_ref().is_none_or(|(of, _)| *of != slot) {
                self.clip = Some((slot, Clip::new(path, (rate.frames(), rate.seconds()))));
            }
            let (_, clip) = self.clip.as_mut().expect("just made");
            let first = (start * rate.as_f64()).round() as i64;
            let number = first.saturating_add_unsigned(local).max(0) as u64;
            if let Some((number, frame)) = clip.frame(number) {
                return Some((((slot as u64 + 1) << 32) | number, frame));
            }
            log::warn!("a film could not be read (it needs ffmpeg)");
            self.clip = None;
            self.unreadable.insert(slot);
        }
        Some((slot as u64, self.still(slot)?))
    }

    /// The notes still to deal with, with the slot of the shot each is on.
    fn open_notes(&self) -> impl Iterator<Item = (usize, &Note)> {
        self.notes
            .notes
            .iter()
            .filter(|note| !note.done)
            .filter_map(|note| {
                let slot = self.blocks.iter().position(|block| block.id == note.shot)?;
                Some((slot, note))
            })
    }

    /// Add a note and keep it.
    fn note(&mut self, slot: usize, frame: u32, text: &str) -> Result<(), String> {
        let shot = self.blocks[slot].id.clone();
        if let Keep::File(path) = &self.keep {
            // Someone may have marked notes done since they were read.
            let mut notes = Notes::load(path)?;
            notes.add(&shot, frame, text);
            notes.save(path)?;
            self.notes = notes;
        } else {
            self.notes.add(&shot, frame, text);
        }
        Ok(())
    }

    /// Make ready to show a frame: build the set if this is the first
    /// shot on it, work out the shot's camera, and put everything where it
    /// is at that frame. Returns whether the scene changed.
    fn open(&mut self, frame: u64) -> bool {
        let slot = self.slot_at(frame);
        let local = frame - self.slots[slot].start;
        let name = self.set_of(slot).to_owned();
        if !self.stages.contains_key(&name) {
            let set = &self.project.sets[&name];
            let rate = self.project.frame_rate().as_f64();
            let built = match &self.files {
                Files::Folder(folder) => Stage::build(set, folder),
                held => Stage::build_from(set, &|file| held.read(file)),
            }
            .map(|mut stage| {
                stage.frames_per_second = rate;
                stage
            });
            self.stages.insert(name.clone(), built);
        }
        let [sequence, scene, shot] = self.slots[slot].path;
        let shot = &self.project.sequences[sequence].scenes[scene].shots[shot];
        let stage = self.stages.get_mut(&name).expect("just built");

        let mut changed = false;
        if self.open.as_ref().is_none_or(|open| open.slot != slot) {
            let camera = match stage {
                Ok(_) if shot.is_stub() => Err("not blocked yet".to_owned()),
                Ok(stage) => {
                    stage.pose(shot, 0.0);
                    ShotCamera::resolve(&self.project, shot, stage)
                }
                Err(error) => Err(error.clone()),
            };
            self.open = Some(Open {
                slot,
                camera,
                posed: 0,
            });
            changed = true;
        }
        let open = self.open.as_mut().expect("just opened");
        if open.posed != local
            && stage::moves_objects(shot)
            && let Ok(stage) = stage
        {
            stage.pose(shot, local as f64);
            open.posed = local;
            changed = true;
        }
        changed
    }
}

enum Content {
    Film(Box<Film>),
    Scene(Box<Scene>),
}

struct Playing {
    /// When play was pressed, and the frame it was pressed on.
    since: f64,
    from: u64,
}

/// A film or a scene being watched.
pub struct Player {
    content: Content,
    frame: u64,
    total: u64,
    playing: Option<Playing>,
    /// Present while looking around rather than through a camera.
    free: Option<Orbit>,
    /// Which of a single scene's cameras is looked through.
    scene_camera: usize,
    overlay: bool,
    opacity: f32,
    pub reference_renderer: bool,
    pub hud: bool,
    /// Goes up whenever the scene to draw is not the one drawn before.
    version: u64,
    /// The view last drawn, which looking around starts from.
    last_view: Option<(View, f32)>,
    panel: Option<Panel>,
    /// The folder to choose files from at first.
    pub home: PathBuf,
    /// Something to say until the next thing is done.
    message: Option<String>,
    wanted: Option<PathBuf>,
    notes_changed: bool,
}

impl Player {
    fn new(content: Content, total: u64) -> Self {
        Self {
            content,
            frame: 0,
            total: total.max(1),
            playing: None,
            free: None,
            scene_camera: 0,
            overlay: false,
            opacity: 0.5,
            reference_renderer: false,
            hud: true,
            version: 0,
            last_view: None,
            panel: None,
            home: ".".into(),
            message: None,
            wanted: None,
            notes_changed: false,
        }
    }

    /// Watch a film. `files` is where its models and references are.
    /// The project's show LUT, handed over once for the screen's
    /// renderer to keep.
    pub fn take_show_lut(&mut self) -> Option<Lut> {
        match &mut self.content {
            Content::Film(film) => film.lut.take(),
            Content::Scene(_) => None,
        }
    }

    pub fn film(project: Project, files: Files) -> Self {
        let mut slots = Vec::new();
        let mut blocks = Vec::new();
        for entry in project.shots() {
            slots.push(Slot {
                path: entry.path,
                start: entry.start_frame,
                frames: entry.frames,
            });
            blocks.push(Block {
                id: entry.shot.id.clone(),
                start: entry.start_frame,
                frames: entry.frames,
                stub: entry.shot.is_stub(),
            });
        }
        let total = slots
            .last()
            .map_or(0, |last| last.start + u64::from(last.frames));
        let gate = Gate::of(&project);
        // The show LUT, if the project has one that can be read.
        let lut = project
            .look
            .as_ref()
            .and_then(|look| look.lut.as_deref())
            .and_then(|name| {
                let read = files.read(name).and_then(|bytes| {
                    String::from_utf8(bytes).map_err(|_| format!("{name} is not text"))
                });
                match read.and_then(|text| Lut::parse(&text)) {
                    Ok(lut) => Some(lut),
                    Err(problem) => {
                        log::warn!("the show LUT is left off: {problem}");
                        None
                    }
                }
            });
        Self::new(
            Content::Film(Box::new(Film {
                lut,
                project,
                files,
                gate,
                slots,
                blocks,
                stages: HashMap::new(),
                open: None,
                stills: HashMap::new(),
                clip: None,
                unreadable: HashSet::new(),
                notes: Notes::default(),
                keep: Keep::Nowhere,
            })),
            total,
        )
    }

    /// Say where notes are kept, with those there already.
    pub fn keep_notes(&mut self, keep: Keep, notes: Notes) {
        if let Content::Film(film) = &mut self.content {
            film.keep = keep;
            film.notes = notes;
        }
    }

    /// The notes, if any were added since this was last asked and it is
    /// for the page to keep them.
    pub fn take_notes(&mut self) -> Option<&Notes> {
        match &self.content {
            Content::Film(film) if film.keep == Keep::Page => {
                std::mem::take(&mut self.notes_changed).then_some(&film.notes)
            }
            _ => None,
        }
    }

    /// The file chosen to be opened next, once.
    pub fn take_wanted(&mut self) -> Option<PathBuf> {
        self.wanted.take()
    }

    /// Show something to whoever is watching until they do the next thing.
    pub fn say(&mut self, message: String) {
        self.message = Some(message);
    }

    /// Whether what is typed goes to a list or a note, not to the film.
    pub fn is_asking(&self) -> bool {
        self.panel.is_some()
    }

    /// Whether a note is being written.
    pub fn is_writing(&self) -> bool {
        matches!(self.panel, Some(Panel::Writing { .. }))
    }

    pub fn type_text(&mut self, typed: &str) {
        if let Some(Panel::Writing { text, .. }) = &mut self.panel {
            text.extend(typed.chars().filter(|letter| !letter.is_control()));
        }
    }

    pub fn erase(&mut self) {
        if let Some(Panel::Writing { text, .. }) = &mut self.panel {
            text.pop();
        }
    }

    pub fn cancel(&mut self) {
        self.panel = None;
    }

    /// Go down the list that is open, or up it.
    pub fn step_list(&mut self, by: i32) {
        if let Some(Panel::Files(picker)) = &mut self.panel {
            picker.step(by);
        }
    }

    /// Press a line of the list that is open.
    pub fn press_line(&mut self, line: usize) {
        if let Some(Panel::Files(picker)) = &mut self.panel {
            picker.choose(line);
            self.confirm();
        }
    }

    /// Keep the note, or open what is chosen.
    pub fn confirm(&mut self) {
        match self.panel.take() {
            Some(Panel::Files(mut picker)) => {
                self.wanted = picker.open();
                if self.wanted.is_none() {
                    self.panel = Some(Panel::Files(picker));
                }
            }
            Some(Panel::Writing { slot, frame, text }) => {
                let Content::Film(film) = &mut self.content else {
                    return;
                };
                if text.trim().is_empty() {
                    return;
                }
                match film.note(slot, frame, &text) {
                    Ok(()) => self.notes_changed = true,
                    Err(problem) => {
                        // Do not lose what was written.
                        self.message = Some(problem);
                        self.panel = Some(Panel::Writing { slot, frame, text });
                    }
                }
            }
            None => {}
        }
    }

    /// What to write over the picture, if anything.
    pub fn card(&self) -> Option<Card> {
        match &self.panel {
            Some(Panel::Files(picker)) => Some(Card {
                title: picker.title(),
                lines: picker.lines(),
                chosen: Some(picker.chosen()),
                help: "ENTER OPENS, ESC CLOSES",
            }),
            Some(Panel::Writing { slot, frame, text }) => Some(Card {
                title: format!("NOTE ON {} AT FRAME {frame}", self.blocks()[*slot].id),
                lines: vec![format!("{text}_")],
                chosen: None,
                help: "ENTER KEEPS IT, ESC DROPS IT",
            }),
            None => {
                let Content::Film(film) = &self.content else {
                    return None;
                };
                if self.playing.is_some() || film.slots.is_empty() {
                    return None;
                }
                let here = film.slot_at(self.frame);
                let lines: Vec<String> = film
                    .open_notes()
                    .filter(|(slot, _)| *slot == here)
                    .map(|(_, note)| format!("F{}  {}", note.frame, note.text))
                    .collect();
                (!lines.is_empty()).then(|| Card {
                    title: format!("NOTES ON {}", film.blocks[here].id),
                    lines,
                    ..Card::default()
                })
            }
        }
    }

    /// Look at a single scene.
    pub fn scene(mut scene: Scene) -> Self {
        scene.add_default_light_if_unlit();
        Self::new(Content::Scene(Box::new(scene)), 1)
    }

    /// The shots along the timeline. Empty for a single scene.
    pub fn blocks(&self) -> &[Block] {
        match &self.content {
            Content::Film(film) => &film.blocks,
            Content::Scene(_) => &[],
        }
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Frames in the whole film.
    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Which set is shown and how often its shapes have changed. While this
    /// stays the same, things have only moved from one version to the next.
    pub fn shapes(&self) -> (usize, u64) {
        let Content::Film(film) = &self.content else {
            return (0, 0);
        };
        let shown = film.open.as_ref().and_then(|open| {
            let name = film.set_of(open.slot);
            let place = film.project.sets.keys().position(|set| set == name)?;
            Some((place + 1, film.stages.get(name)?.as_ref().ok()?.shapes))
        });
        shown.unwrap_or((0, 0))
    }

    /// The shape of the picture, width over height. A single scene has
    /// none of its own and fills whatever room there is.
    pub fn aspect(&self) -> Option<f32> {
        match &self.content {
            Content::Film(film) => Some(film.gate.aspect as f32),
            Content::Scene(_) => None,
        }
    }

    /// Go to a frame, staying within the film.
    pub fn seek(&mut self, frame: u64) {
        self.frame = frame.min(self.total - 1);
        // Carry on playing from here rather than jumping back.
        if let Some(playing) = &mut self.playing {
            playing.from = self.frame;
            playing.since = f64::NAN;
        }
    }

    /// Go to the first frame of a shot by its name.
    pub fn seek_shot(&mut self, id: &str) -> Result<(), String> {
        let start = self
            .blocks()
            .iter()
            .find(|block| block.id == id)
            .map(|block| block.start)
            .ok_or_else(|| {
                let ids: Vec<&str> = self.blocks().iter().map(|b| b.id.as_str()).collect();
                format!("there is no shot \"{id}\". Shots: {}.", ids.join(", "))
            })?;
        self.seek(start);
        Ok(())
    }

    /// How much of the reference shows over the picture, from 0 to 1.
    pub fn set_overlay(&mut self, opacity: f32) {
        self.overlay = opacity > 0.0;
        if self.overlay {
            self.opacity = opacity.min(1.0);
        }
    }

    /// Move along with the clock while playing. `now` is in seconds from
    /// any fixed moment. Returns whether the frame changed.
    pub fn tick(&mut self, now: f64) -> bool {
        let Some(playing) = &mut self.playing else {
            return false;
        };
        if playing.since.is_nan() {
            playing.since = now;
        }
        let rate = match &self.content {
            Content::Film(film) => film.project.frame_rate(),
            Content::Scene(_) => return false,
        };
        // Counted from when play began, not added up frame by frame, so
        // the film never drifts from the clock.
        let elapsed = (now - playing.since).max(0.0);
        let passed = (elapsed * f64::from(rate.frames()) / f64::from(rate.seconds())).floor();
        let frame = playing.from + passed as u64;
        let before = self.frame;
        if frame >= self.total - 1 {
            self.frame = self.total - 1;
            self.playing = None;
        } else {
            self.frame = frame;
        }
        self.frame != before
    }

    pub fn act(&mut self, action: Action) {
        let block = self.block_at(self.frame);
        self.message = None;
        match action {
            Action::PlayPause => {
                if self.playing.take().is_none() && self.total > 1 {
                    // Play again from the top when at the end.
                    if self.frame >= self.total - 1 {
                        self.frame = 0;
                    }
                    self.playing = Some(Playing {
                        since: f64::NAN,
                        from: self.frame,
                    });
                }
            }
            Action::StepBack => {
                self.playing = None;
                self.seek(self.frame.saturating_sub(1));
            }
            Action::StepForward => {
                self.playing = None;
                self.seek(self.frame + 1);
            }
            Action::First => self.seek(0),
            Action::Last => self.seek(self.total - 1),
            Action::PreviousShot => {
                let blocks = self.blocks();
                // Back to the start of this shot, or from there to the
                // start of the one before.
                let to = match blocks.get(block) {
                    Some(here) if here.start < self.frame => here.start,
                    _ => blocks[..block.min(blocks.len())]
                        .last()
                        .map_or(0, |before| before.start),
                };
                self.seek(to);
            }
            Action::NextShot => {
                if let Some(next) = self.blocks().get(block + 1) {
                    self.seek(next.start);
                }
            }
            Action::Camera => match &self.content {
                Content::Film(_) => {
                    if self.free.take().is_none() {
                        self.free = self
                            .last_view
                            .map(|(view, distance)| Orbit::from_view(&view, distance));
                    }
                }
                Content::Scene(scene) => {
                    self.free = None;
                    // One more than the cameras there are: the last is a
                    // view that fits everything in.
                    self.scene_camera = (self.scene_camera + 1) % (scene.camera_nodes().len() + 1);
                }
            },
            Action::Overlay => {
                // Faint, half, strong, solid, off.
                if !self.overlay {
                    self.overlay = true;
                    self.opacity = 0.25;
                } else if self.opacity >= 0.99 {
                    self.overlay = false;
                } else {
                    self.opacity = ((self.opacity * 4.0).floor() + 1.0).min(4.0) / 4.0;
                }
            }
            Action::OverlayMore => {
                self.overlay = true;
                self.opacity = (self.opacity + 0.1).min(1.0);
            }
            Action::OverlayLess => {
                self.opacity = (self.opacity - 0.1).max(0.0);
                self.overlay = self.opacity > 0.01;
                if !self.overlay {
                    self.opacity = 0.1;
                }
            }
            Action::Renderer => self.reference_renderer = !self.reference_renderer,
            Action::Hud => self.hud = !self.hud,
            Action::Note => {
                let Content::Film(film) = &self.content else {
                    return;
                };
                if film.slots.is_empty() {
                    return;
                }
                if film.keep == Keep::Nowhere {
                    self.message = Some("open a project file to keep notes on it".into());
                    return;
                }
                let slot = film.slot_at(self.frame);
                self.playing = None;
                self.hud = true;
                self.panel = Some(Panel::Writing {
                    slot,
                    frame: (self.frame - film.slots[slot].start) as u32,
                    text: String::new(),
                });
            }
            Action::Open => {
                self.playing = None;
                self.hud = true;
                self.panel = Some(Panel::Files(Picker::new(Path::new(&self.home))));
            }
        }
    }

    fn block_at(&self, frame: u64) -> usize {
        match &self.content {
            Content::Film(film) => film.slot_at(frame),
            Content::Scene(_) => 0,
        }
    }

    /// The camera for looking around, taken from wherever the view is now
    /// if it was not already free. `None` until a picture has been drawn.
    pub fn orbit(&mut self) -> Option<&mut Orbit> {
        if self.free.is_none() {
            let (view, distance) = self.last_view?;
            self.free = Some(Orbit::from_view(&view, distance));
        }
        self.free.as_mut()
    }

    /// The scene [`Look::Render`] is of.
    pub fn scene_now(&self) -> Option<&Scene> {
        match &self.content {
            Content::Film(film) => {
                let open = film.open.as_ref()?;
                film.stages.get(film.set_of(open.slot))?.as_ref().ok()
            }
            .map(|stage| &stage.scene),
            Content::Scene(scene) => Some(scene),
        }
    }

    /// The picture laid over the shot, and how strongly, when the overlay
    /// is on and the shot has one. The number changes with the picture.
    pub fn overlay(&mut self) -> Option<(u64, Arc<Frame>, f32)> {
        if !self.overlay {
            return None;
        }
        let Content::Film(film) = &mut self.content else {
            return None;
        };
        let slot = film.slot_at(self.frame);
        if film.shot(slot).is_stub() {
            // Its reference is already the picture.
            return None;
        }
        let local = self.frame - film.slots[slot].start;
        let (key, picture) = film.reference(slot, local)?;
        Some((key, picture, self.opacity))
    }

    /// What to show for the frame the player is at, in a picture `aspect`
    /// times as wide as it is high.
    pub fn look(&mut self, aspect: f32) -> Look {
        let frame = self.frame;
        match &mut self.content {
            Content::Film(film) => {
                if film.slots.is_empty() {
                    return Look::Card {
                        picture: None,
                        key: u64::MAX,
                    };
                }
                if film.open(frame) {
                    self.version += 1;
                }
                let slot = film.slot_at(frame);
                let local = frame - film.slots[slot].start;
                let open = film.open.as_ref().expect("just opened");
                let Ok(camera) = &open.camera else {
                    let stub = film.shot(slot).is_stub();
                    let found = if stub {
                        film.reference(slot, local)
                    } else {
                        None
                    };
                    let (key, picture) = found.unzip();
                    return Look::Card {
                        picture,
                        key: key.unwrap_or(slot as u64),
                    };
                };
                let shot = film.shot(slot);
                let stage = film.stages[film.set_of(slot)]
                    .as_ref()
                    .expect("the camera was worked out on it");
                let state = camera.at(&film.project, shot, stage, local as f64);
                let mut view = state.view(&film.gate);
                // Look around from where the camera is, about the thing
                // in focus or else the middle of the set.
                let distance = state.focus_m.map_or_else(
                    || {
                        stage.scene.bounds().map_or(3.0, |bounds| {
                            (bounds.center() - state.position)
                                .dot(state.forward())
                                .max(0.5)
                        })
                    },
                    |focus| focus as f32,
                );
                self.last_view = Some((view, distance));
                if let Some(orbit) = &self.free {
                    view = orbit.view();
                }
                let exposure = query::exposure_settings(&film.project, shot)
                    .map_or(Exposure::Relative, Exposure::Physical);
                Look::Render {
                    view,
                    settings: RenderSettings {
                        exposure,
                        encoding: film
                            .project
                            .look
                            .as_ref()
                            .map(|look| look.encoding())
                            .unwrap_or_default(),
                        ..RenderSettings::default()
                    },
                }
            }
            Content::Scene(scene) => {
                let cameras = scene.camera_nodes();
                let through = cameras
                    .get(self.scene_camera)
                    .and_then(|&node| scene.view_from(node))
                    .or_else(|| scene.framing_view(aspect));
                let Some(mut view) = through else {
                    return Look::Card {
                        picture: None,
                        key: u64::MAX,
                    };
                };
                let distance = scene.bounds().map_or(3.0, |bounds| {
                    (bounds.center() - view.position)
                        .dot(view.rotation * Vec3::NEG_Z)
                        .max(bounds.radius() * 0.25)
                });
                self.last_view = Some((view, distance));
                if let Some(orbit) = &self.free {
                    view = orbit.view();
                }
                Look::Render {
                    view,
                    settings: RenderSettings::default(),
                }
            }
        }
    }

    /// The words to show around the picture.
    pub fn readout(&mut self) -> Readout {
        let frame = self.frame;
        let mut readout = Readout {
            frame,
            total: self.total,
            playing: self.playing.is_some(),
            free: self.free.is_some(),
            reference_renderer: self.reference_renderer,
            card: self.card(),
            ..Readout::default()
        };
        match &mut self.content {
            Content::Film(film) => {
                readout.title = film.project.name.clone();
                readout.camera = if self.free.is_some() { "FREE" } else { "SHOT" }.into();
                if film.slots.is_empty() {
                    readout.note = "this project has no shots".into();
                    return readout;
                }
                let slot = film.slot_at(frame);
                let [sequence, scene, _] = film.slots[slot].path;
                let scene = &film.project.sequences[sequence].scenes[scene];
                // "Scene 1" is as good a name as any, but not said twice.
                let named = scene.name.to_ascii_lowercase().starts_with("scene");
                let word = if named { "" } else { "SCENE " };
                readout.title = format!("{} / {word}{}", film.project.name, scene.name);
                readout.block = slot;
                readout.timecode = film.project.timecode(frame);
                let shot = film.shot(slot);
                readout.shot = shot.id.clone();
                match film.open.as_ref().filter(|open| open.slot == slot) {
                    Some(Open {
                        camera: Ok(camera), ..
                    }) => {
                        let stop = shot
                            .t_stop
                            .or(film.project.camera.t_stop)
                            .map_or(String::new(), |stop| format!(" T{stop}"));
                        readout.shot = format!("{}  {}MM{stop}", shot.id, camera.focal_length_mm);
                        readout.note = camera.problems.first().cloned().unwrap_or_default();
                    }
                    Some(Open {
                        camera: Err(error), ..
                    }) => readout.note = error.clone(),
                    None => {}
                }
                let stub = shot.is_stub();
                readout.marks = film
                    .open_notes()
                    .map(|(slot, note)| {
                        let slot = &film.slots[slot];
                        slot.start + u64::from(note.frame.min(slot.frames.saturating_sub(1)))
                    })
                    .collect();
                readout.has_reference = !stub && film.has_reference(slot);
                if self.overlay && readout.has_reference {
                    readout.overlay = Some((self.opacity * 100.0).round() as u32);
                }
            }
            Content::Scene(scene) => {
                let cameras = scene.camera_nodes().len();
                readout.camera = if self.free.is_some() {
                    "FREE".into()
                } else if self.scene_camera < cameras {
                    format!("CAMERA {}", self.scene_camera + 1)
                } else {
                    "WHOLE SCENE".into()
                };
            }
        }
        if let Some(message) = &self.message {
            readout.note = message.clone();
        }
        readout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use corrode_film::project::EXAMPLE;

    fn example() -> Player {
        Player::film(
            Project::from_json(EXAMPLE).unwrap(),
            Files::Held(HashMap::new()),
        )
    }

    #[test]
    fn steps_through_frames_and_shots_and_stays_within_the_film() {
        let mut player = example();
        let blocks = player.blocks().to_vec();
        assert_eq!(blocks.len(), 6);
        assert_eq!(blocks[0].start, 0);
        assert_eq!(
            player.total(),
            blocks[5].start + u64::from(blocks[5].frames)
        );

        player.act(Action::StepBack);
        assert_eq!(player.frame(), 0);
        player.act(Action::NextShot);
        assert_eq!(player.frame(), blocks[1].start);
        player.act(Action::StepForward);
        player.act(Action::StepForward);
        assert_eq!(player.frame(), blocks[1].start + 2);
        // Back first to the start of this shot, then to the one before.
        player.act(Action::PreviousShot);
        assert_eq!(player.frame(), blocks[1].start);
        player.act(Action::PreviousShot);
        assert_eq!(player.frame(), 0);

        player.act(Action::Last);
        assert_eq!(player.frame(), player.total() - 1);
        player.act(Action::NextShot);
        player.act(Action::StepForward);
        assert_eq!(player.frame(), player.total() - 1);
        player.seek(u64::MAX);
        assert_eq!(player.frame(), player.total() - 1);

        player.seek_shot("1C").unwrap();
        assert_eq!(player.frame(), blocks[2].start);
        assert!(player.seek_shot("9").unwrap_err().contains("Shots: 1A, 1B"));
    }

    #[test]
    fn plays_by_the_clock_without_drifting_and_stops_at_the_end() {
        let mut player = example();
        assert!(!player.tick(5.0));
        player.act(Action::PlayPause);
        assert!(player.is_playing());
        // The clock starts at the first tick after play is pressed.
        assert!(!player.tick(100.0));
        // The example runs at 24 frames a second.
        player.tick(100.5);
        assert_eq!(player.frame(), 12);
        // However unevenly the ticks come, the frame is the clock's.
        for step in 0..1000 {
            player.tick(100.5 + f64::from(step) * 0.00137);
        }
        player.tick(103.0);
        assert_eq!(player.frame(), 72);

        // Scrubbing while playing carries on from the new place.
        player.seek(10);
        player.tick(200.0);
        player.tick(200.25);
        assert_eq!(player.frame(), 16);

        // Pause holds the frame.
        player.act(Action::PlayPause);
        assert!(!player.tick(900.0));
        assert_eq!(player.frame(), 16);

        // It stops on the last frame, and play then starts from the top.
        player.act(Action::PlayPause);
        player.tick(0.0);
        player.tick(10_000.0);
        assert_eq!(player.frame(), player.total() - 1);
        assert!(!player.is_playing());
        player.act(Action::PlayPause);
        assert_eq!(player.frame(), 0);
    }

    #[test]
    fn a_long_film_at_23_976_keeps_time() {
        let mut value: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
        value["frame_rate"] = "23.976".into();
        // Three hours in one shot.
        let first = value["sequences"][0]["scenes"][0]["shots"][0]
            .as_object_mut()
            .unwrap();
        first.remove("seconds");
        first.insert("frames".into(), 260_000.into());
        let project = Project::from_json(&value.to_string()).unwrap();
        let mut player = Player::film(project, Files::Held(HashMap::new()));
        player.act(Action::PlayPause);
        player.tick(0.0);
        // Three hours on: 10800 s x 24000 / 1001.
        player.tick(10_800.0);
        assert_eq!(player.frame(), 258_941);
        player.tick(10_800.0 + 1001.0 / 24_000.0 + 1e-9);
        assert_eq!(player.frame(), 258_942);
    }

    #[test]
    fn shows_each_shot_through_its_camera_and_poses_what_moves() {
        let mut player = example();
        let Look::Render { view: first, .. } = player.look(2.39) else {
            panic!("the first shot has a camera")
        };
        let version = player.version();
        assert!(player.scene_now().is_some());
        // The same frame again changes nothing.
        let Look::Render { view: again, .. } = player.look(2.39) else {
            panic!()
        };
        assert_eq!(first, again);
        assert_eq!(player.version(), version);

        // Another shot is another camera.
        player.act(Action::NextShot);
        let Look::Render { view: second, .. } = player.look(2.39) else {
            panic!()
        };
        assert_ne!(first.position, second.position);
        assert!(player.version() > version);

        let readout = player.readout();
        assert_eq!(readout.block, 1);
        assert!(readout.shot.starts_with("1B  "), "{}", readout.shot);
        assert!(readout.shot.contains("MM"), "{}", readout.shot);
        assert_eq!(readout.camera, "SHOT");
        assert!(readout.title.contains("SCENE 1"));
        assert!(!readout.has_reference);

        // A shot whose camera moves gives a different view later on.
        let moving = player
            .blocks()
            .iter()
            .position(|block| block.id == "1E")
            .unwrap();
        let start = player.blocks()[moving].start;
        player.seek(start);
        let Look::Render { view: early, .. } = player.look(2.39) else {
            panic!()
        };
        player.seek(start + 30);
        let Look::Render { view: late, .. } = player.look(2.39) else {
            panic!()
        };
        assert_ne!(early.position, late.position);
    }

    #[test]
    fn looks_around_from_where_the_camera_is_and_goes_back() {
        let mut player = example();
        // Nothing to start from until something has been shown.
        assert!(player.orbit().is_none());
        let Look::Render { view: shot, .. } = player.look(2.39) else {
            panic!()
        };
        let orbit = player.orbit().unwrap();
        // It starts exactly where the shot's camera is.
        let start = orbit.view();
        assert!((start.position - shot.position).length() < 1e-3);
        assert!((start.rotation * Vec3::NEG_Z).dot(shot.rotation * Vec3::NEG_Z) > 0.9999);
        let target = orbit.target;
        let distance = orbit.distance;

        orbit.turn(0.2, -0.1);
        let turned = orbit.view();
        // Still looking at the same point from the same distance.
        assert!((turned.position - shot.position).length() > 0.1);
        assert!(((turned.position - target).length() - distance).abs() < 1e-3);
        let towards = (target - turned.position).normalize();
        assert!(towards.dot(turned.rotation * Vec3::NEG_Z) > 0.9999);

        orbit.zoom(0.5);
        assert!((orbit.distance - distance / 2.0).abs() < 1e-4);
        orbit.slide(0.1, 0.0);
        assert!((orbit.target - target).length() > 1e-3);

        let Look::Render { view: free, .. } = player.look(2.39) else {
            panic!()
        };
        assert_ne!(free.position, shot.position);
        assert_eq!(player.readout().camera, "FREE");
        // The free camera stays put when the film moves on.
        player.act(Action::NextShot);
        let Look::Render { view: still, .. } = player.look(2.39) else {
            panic!()
        };
        assert_eq!(still.position, free.position);

        // Back to the shot's own camera.
        player.act(Action::Camera);
        player.act(Action::PreviousShot);
        let Look::Render { view: back, .. } = player.look(2.39) else {
            panic!()
        };
        assert_eq!(back, shot);
    }

    #[test]
    fn turning_the_overlay_goes_from_faint_to_solid_to_off() {
        let mut player = example();
        let mut seen = Vec::new();
        for _ in 0..6 {
            player.act(Action::Overlay);
            seen.push(player.overlay.then_some(player.opacity));
        }
        assert_eq!(
            seen,
            [
                Some(0.25),
                Some(0.5),
                Some(0.75),
                Some(1.0),
                None,
                Some(0.25)
            ]
        );
        player.act(Action::OverlayLess);
        player.act(Action::OverlayLess);
        player.act(Action::OverlayLess);
        assert!(!player.overlay);
        player.act(Action::OverlayMore);
        assert!(player.overlay && player.opacity < 0.3);
        // Nothing is laid over a shot that has no reference.
        assert!(player.overlay().is_none());
    }

    #[test]
    fn a_stub_shows_its_panel_and_a_shot_shows_its_reference_on_request() {
        let mut value: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
        let shots = &mut value["sequences"][0]["scenes"][0]["shots"];
        shots[1]["references"] = serde_json::json!([
            { "file": "missing.png" },
            { "file": "clip.mp4", "time_s": 2.0 },
            { "file": "board.png" },
        ]);
        shots
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "id": "2A", "references": [{ "file": "panel.png" }] }));
        shots
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "id": "2B" }));
        let project = Project::from_json(&value.to_string()).unwrap();
        let png = |color| Frame::filled(8, 6, color).to_png().unwrap();
        let files = HashMap::from([
            ("board.png".to_owned(), png([200, 10, 10])),
            ("panel.png".to_owned(), png([10, 200, 10])),
            ("clip.mp4".to_owned(), b"not a picture".to_vec()),
        ]);
        let mut player = Player::film(project, Files::Held(files));

        // The first reference that is a readable picture is the one used.
        player.seek_shot("1B").unwrap();
        assert!(matches!(player.look(2.39), Look::Render { .. }));
        assert!(player.overlay().is_none());
        assert!(player.readout().has_reference);
        assert_eq!(player.readout().overlay, None);
        player.set_overlay(0.4);
        let (_, picture, opacity) = player.overlay().unwrap();
        assert_eq!(picture.pixel(0, 0)[0], 200);
        assert_eq!(opacity, 0.4);
        assert_eq!(player.readout().overlay, Some(40));

        // A stub is its panel, with nothing laid over it.
        player.seek_shot("2A").unwrap();
        let Look::Card { picture, key } = player.look(2.39) else {
            panic!("a stub has no camera")
        };
        assert_eq!(picture.unwrap().pixel(0, 0)[1], 200);
        assert!(player.overlay().is_none());
        assert_eq!(player.readout().note, "not blocked yet");
        assert!(player.blocks()[6].stub);

        // A stub with no picture is an empty card of its own.
        player.seek_shot("2B").unwrap();
        let Look::Card {
            picture: None,
            key: other,
        } = player.look(2.39)
        else {
            panic!()
        };
        assert_ne!(key, other);
    }

    #[test]
    fn a_single_scene_goes_round_its_cameras() {
        let mut player = Player::scene(Scene::demo());
        assert_eq!(player.total(), 1);
        assert_eq!(player.aspect(), None);
        assert!(player.blocks().is_empty());
        let cameras = player.scene_now().unwrap().camera_nodes().len();
        let Look::Render { view: first, .. } = player.look(1.5) else {
            panic!("the demo scene can be seen")
        };
        let mut names = vec![player.readout().camera];
        for _ in 0..=cameras {
            player.act(Action::Camera);
            names.push(player.readout().camera);
        }
        // Each camera in turn, then the whole scene, then round again.
        assert_eq!(names[cameras], "WHOLE SCENE");
        assert_eq!(names[cameras + 1], names[0]);
        let Look::Render { view: again, .. } = player.look(1.5) else {
            panic!()
        };
        assert_eq!(first, again);
        // Playing a single frame does nothing.
        player.act(Action::PlayPause);
        assert!(!player.is_playing());
    }
}
