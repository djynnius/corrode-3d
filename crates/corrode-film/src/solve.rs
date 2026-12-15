//! The framing solver: from a shot described in film terms to a camera
//! with an exact position, direction and lens, and back again.

use corrode_core::camera::{Filmback, Focus, ThinLens};
use corrode_core::glam::{Quat, Vec3};
use corrode_core::scene::{Projection, View, rotation_looking_along};

use crate::figure;
use crate::filmbacks;
use crate::project::{Angle, FocusSpec, Height, HeightName, MoveType, Project, Shot, Size, Thirds};
use crate::stage::Stage;

/// Nearest thing the camera draws, in metres.
const NEAR: f32 = 0.05;
/// Lowest a camera goes above the floor its subject stands on, in metres.
const LOWEST: f32 = 0.1;
/// How far behind the foreground person an over-the-shoulder camera
/// stands, in metres.
const BEHIND_SHOULDER: f32 = 0.8;
/// How far from the middle of the picture towards its edge the foreground
/// person's head sits in an over-the-shoulder shot.
const SHOULDER_IN_FRAME: f32 = 0.7;

/// The part of the filmback a project's picture uses, and its shape.
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub filmback: Filmback,
    /// The area of the filmback the picture fills.
    pub area: Filmback,
    /// Width of the picture divided by its height.
    pub aspect: f64,
    /// How much the lens squeezes the picture sideways onto the film: 1
    /// unless anamorphic.
    pub squeeze: f64,
}

impl Gate {
    pub fn of(project: &Project) -> Self {
        let filmback = filmbacks::parse(&project.camera.filmback).unwrap_or(Filmback::FULL_FRAME);
        let aspect = f64::from(project.picture.width) / f64::from(project.picture.height.max(1));
        // An anamorphic lens fits a wide picture onto a less wide piece
        // of film.
        let squeeze = project.camera.squeeze.clamp(1.0, 4.0);
        Self {
            filmback,
            area: filmback.framed(aspect / squeeze),
            aspect,
            squeeze,
        }
    }

    /// Width in millimetres the picture would take up on the film if the
    /// lens did not squeeze it: what sets how much it takes in across.
    pub fn width_seen_mm(&self) -> f64 {
        self.area.width_mm * self.squeeze
    }

    /// Height in metres of what the picture takes in, `distance` metres in
    /// front of the lens.
    pub fn height_at(&self, distance: f64, focal_length_mm: f64) -> f64 {
        distance * self.area.height_mm / focal_length_mm
    }
}

/// What a shot is of, reduced to what framing needs.
#[derive(Clone, Copy, Debug)]
pub struct Subject {
    /// Where it stands: the middle of its underside.
    pub base: Vec3,
    pub height: f32,
    /// Half its width as seen from the side it is widest.
    pub half_width: f32,
    /// The way it faces, level with the floor.
    pub facing: Vec3,
    /// Whether it is a person whose trunk is upright, framed by the parts
    /// of the body. Anything else, a lying figure included, is framed as
    /// a thing.
    pub is_figure: bool,
    /// For a figure: how high the hip joints are, and how far the trunk
    /// tips forward, in radians.
    pub hip_rise: f32,
    pub lean: f32,
    /// For a lying figure: where its eyes are.
    eyes: Option<Vec3>,
}

impl Subject {
    pub fn of(stage: &Stage, index: usize) -> Self {
        let object = &stage.objects[index];
        let posture = object.posture.filter(|posture| posture.upright);
        match (object.figure_height, posture) {
            (Some(height), Some(posture)) => Self {
                base: object.position,
                height,
                half_width: figure::SHOULDER_WIDTH * height * 0.5,
                facing: object.facing(),
                is_figure: true,
                hip_rise: posture.hip_rise,
                lean: posture.lean,
                eyes: None,
            },
            _ => {
                let bounds = object.bounds();
                let size = bounds.size();
                let center = bounds.center();
                Self {
                    base: Vec3::new(center.x, bounds.min.y, center.z),
                    height: size.y.max(1e-3),
                    half_width: size.x.max(size.z) * 0.5,
                    facing: object.facing(),
                    is_figure: false,
                    hip_rise: 0.0,
                    lean: 0.0,
                    eyes: object
                        .posture
                        .map(|posture| object.matrix().transform_point3(posture.eye)),
                }
            }
        }
    }

    /// How high above its base a part of the subject is. `fraction` is
    /// the part's height on the whole subject: for a person, on one
    /// standing, so that the chest of someone sitting is still their
    /// chest.
    pub fn rise(&self, fraction: f32) -> f32 {
        if !self.is_figure {
            self.height * fraction
        } else if fraction >= figure::HIP {
            self.hip_rise + (fraction - figure::HIP) * self.height * self.lean.cos()
        } else {
            self.hip_rise * fraction / figure::HIP
        }
    }

    /// Where a part of the subject is, by its height as a fraction.
    pub fn at(&self, fraction: f32) -> Vec3 {
        let forward = if self.is_figure && fraction > figure::HIP {
            (fraction - figure::HIP) * self.height * self.lean.sin()
        } else {
            0.0
        };
        self.base + Vec3::Y * self.rise(fraction) + self.facing * forward
    }

    /// What a lens focuses on: the eyes of a person, the middle of a thing.
    pub fn focus_point(&self) -> Vec3 {
        self.eyes
            .unwrap_or_else(|| self.at(if self.is_figure { figure::EYE } else { 0.5 }))
    }

    /// The size a picture amounts to when it is this many metres high
    /// where the subject is.
    pub fn size_in(&self, picture_height: f64) -> Size {
        let wanted = |size: Size| {
            let (low, high, fill) = span(size);
            f64::from((self.rise(high) - self.rise(low)) / fill).max(1e-6)
        };
        let distance = |size: Size| (picture_height.ln() - wanted(size).ln()).abs();
        Size::ALL
            .into_iter()
            .filter(|size| *size != Size::Insert)
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
            .expect("there are sizes")
    }
}

/// For a shot size: the lowest and highest parts of the subject in the
/// picture as fractions of its height, and how much of the picture's height
/// that span fills.
fn span(size: Size) -> (f32, f32, f32) {
    match size {
        Size::ExtremeWide => (0.0, 1.0, 1.0 / 6.0),
        Size::Wide => (0.0, 1.0, 0.4),
        Size::Full => (0.0, 1.0, 0.84),
        Size::Cowboy => (figure::MID_THIGH, 1.0, 0.92),
        Size::Medium => (figure::WAIST, 1.0, 0.92),
        Size::MediumCloseUp => (figure::CHEST, 1.0, 0.92),
        Size::CloseUp => (0.80, 1.0, 0.90),
        // From just under the mouth to the brow.
        Size::ExtremeCloseUp => (0.895, 0.965, 1.0),
        Size::Insert => (0.0, 1.0, 0.8),
    }
}

/// Height of the picture at the subject, as a multiple of the subject's
/// height, that a size calls for.
fn relative_height(size: Size) -> f32 {
    let (low, high, fill) = span(size);
    (high - low) / fill
}

/// The size a picture amounts to, given how tall the picture is at the
/// subject as a multiple of the subject's height.
pub fn size_seen(relative: f64) -> Size {
    let distance = |size: Size| (relative.ln() - f64::from(relative_height(size)).ln()).abs();
    Size::ALL
        .into_iter()
        .filter(|size| *size != Size::Insert)
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
        .expect("there are sizes")
}

/// A camera at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    pub position: Vec3,
    pub rotation: Quat,
    pub focal_length_mm: f64,
    /// Distance from the lens to what is in focus. `None` leaves
    /// everything sharp.
    pub focus_m: Option<f64>,
    pub f_stop: Option<f64>,
}

impl CameraState {
    /// The way the camera looks.
    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }

    /// The lens focus that gives depth of field, if there is one.
    pub fn focus(&self) -> Option<Focus> {
        Some(Focus {
            focal_length_mm: self.focal_length_mm,
            f_stop: self.f_stop?,
            distance_m: self.focus_m?,
        })
    }

    /// The camera as the renderer takes it.
    pub fn view(&self, gate: &Gate) -> View {
        View {
            position: self.position,
            rotation: self.rotation,
            projection: Projection::Perspective {
                yfov: gate
                    .filmback
                    .picture_vertical_fov(self.focal_length_mm, gate.aspect / gate.squeeze)
                    as f32,
                znear: NEAR,
            },
            lens: self.focus().map(|focus| ThinLens {
                squeeze: gate.squeeze as f32,
                ..focus.thin_lens()
            }),
        }
    }
}

#[derive(Clone, Debug)]
enum Rig {
    /// Placed by the grammar: fixed at the start, then moved by `move`.
    Solved {
        position: Vec3,
        rotation: Quat,
        /// The point the framing is built around.
        target: Vec3,
    },
    /// Placed by hand, possibly with keyframes.
    Placed,
}

/// A shot's camera, worked out.
#[derive(Clone, Debug)]
pub struct ShotCamera {
    rig: Rig,
    pub focal_length_mm: f64,
    /// Objects the shot is of or looks past, which may stand between the
    /// camera and its subject without that being a mistake.
    pub cast: Vec<usize>,
    /// The main subject.
    pub subject: Option<usize>,
    /// Reasons the shot cannot be filmed as described.
    pub problems: Vec<String>,
    /// Choices the solver made that the description left open.
    pub notes: Vec<String>,
}

fn horizontal(vector: Vec3) -> Vec3 {
    Vec3::new(vector.x, 0.0, vector.z)
}

/// Height of the picture at the subject in metres, and the height above
/// the subject's base of the middle of the picture.
fn framing(size: Size, headroom: Option<f32>, subject: &Subject, aspect: f64) -> (f32, f32) {
    let (low, high, fill) = span(size);
    let covered = subject.rise(high) - subject.rise(low);
    let mut picture = covered / fill;
    // Whole-subject sizes must also fit the subject's width.
    if matches!(
        size,
        Size::Insert | Size::Full | Size::Wide | Size::ExtremeWide
    ) {
        let across = subject.half_width * 2.0 / fill;
        picture = picture.max(across / aspect as f32);
    }
    let headroom = match size {
        // Cuts through the forehead, so there is no room above the head.
        Size::ExtremeCloseUp => 0.0,
        _ => headroom.unwrap_or((1.0 - covered / picture) * 0.5),
    };
    let top = subject.rise(high) + headroom * picture;
    (picture, top - picture * 0.5)
}

impl ShotCamera {
    /// Work out a shot's camera. The stage must be posed at the shot's
    /// first frame.
    pub fn resolve(project: &Project, shot: &Shot, stage: &Stage) -> Result<Self, String> {
        let gate = Gate::of(project);
        let find = |id: &Option<String>| -> Result<Option<usize>, String> {
            match id {
                Some(id) => stage
                    .find(id)
                    .map(Some)
                    .ok_or_else(|| format!("there is no object \"{id}\" on this set")),
                None => Ok(None),
            }
        };
        let subject = find(&shot.subject)?;
        let with = find(&shot.with)?;
        let foreground = find(&shot.foreground)?;
        let from = find(&shot.from)?;
        let cast: Vec<usize> = [subject, with, foreground, from]
            .into_iter()
            .flatten()
            .collect();
        let default_lens = shot.lens_mm.unwrap_or(project.camera.lens_mm);

        let mut camera = Self {
            rig: Rig::Placed,
            focal_length_mm: default_lens,
            cast,
            subject,
            problems: Vec::new(),
            notes: Vec::new(),
        };
        if shot.camera.is_some() {
            camera.check(shot, stage, &camera.at(project, shot, stage, 0.0), "");
            camera.check_rig(project, shot, stage);
            return Ok(camera);
        }
        let Some(subject_index) = subject else {
            return Err("needs a \"subject\" to frame, or a \"camera\" with a position".into());
        };
        let main = Subject::of(stage, subject_index);

        let (position, target) = if let Some(from) = from {
            // Point of view: through the eyes of `from`.
            let viewer = Subject::of(stage, from);
            let target = main.focus_point();
            let eye = viewer.focus_point();
            // Step clear of the viewer's own face.
            let ahead = horizontal(target - eye).normalize_or(viewer.facing);
            (eye + ahead * viewer.height * 0.08, target)
        } else if let Some(foreground) = foreground {
            let near = Subject::of(stage, foreground);
            let away = horizontal(near.base - main.base);
            let apart = away.length();
            if apart < 1e-3 {
                return Err(format!(
                    "\"{}\" and \"{}\" stand in the same place, so there is no shoulder to look over",
                    stage.objects[foreground].id, stage.objects[subject_index].id
                ));
            }
            let away = away / apart;
            // The camera's right as it looks back at the subject.
            let right = (-away).cross(Vec3::Y);
            let side = if shot.thirds == Thirds::Left {
                -1.0
            } else {
                1.0
            };
            let size = shot.size.unwrap_or(Size::MediumCloseUp);
            let (picture, middle) = framing(size, shot.headroom, &main, gate.aspect);
            let target = main.base + Vec3::Y * middle;
            // Start straight behind the foreground person, at their eye
            // height, to find the lens; then step sideways until their head
            // sits towards the edge of the picture.
            let behind = Vec3::new(main.base.x, near.focus_point().y, main.base.z)
                + away * (apart + BEHIND_SHOULDER);
            let distance = f64::from((behind - target).length());
            let needed = distance * gate.area.height_mm / f64::from(picture);
            match shot.lens_mm {
                None => {
                    camera.focal_length_mm = (needed.clamp(14.0, 300.0) * 10.0).round() / 10.0;
                    camera.notes.push(format!(
                        "chose a {} mm lens to make this a {} from behind \"{}\"",
                        camera.focal_length_mm,
                        size.name(),
                        stage.objects[foreground].id
                    ));
                }
                Some(lens) => {
                    let seen = main.size_in(gate.height_at(distance, lens));
                    if shot.size.is_some() && seen != size {
                        camera.problems.push(format!(
                            "from behind \"{}\" a {lens} mm lens gives a {}, not the {} asked for; use about {needed:.0} mm, or leave out \"lens_mm\" to have it chosen",
                            stage.objects[foreground].id,
                            seen.name(),
                            size.name()
                        ));
                    }
                }
            }
            let half_width = (gate.width_seen_mm() / (2.0 * camera.focal_length_mm)) as f32;
            let sideways =
                SHOULDER_IN_FRAME * half_width * BEHIND_SHOULDER * (apart + BEHIND_SHOULDER)
                    / apart;
            let position = behind + right * side * sideways;
            (position, target)
        } else {
            // A single or a two-shot, placed by size.
            let mut framed = main;
            let mut front = main.facing;
            let size = shot.size.unwrap_or(Size::Medium);
            let mut least_width = 0.0_f32;
            if let Some(with) = with {
                let other = Subject::of(stage, with);
                let between = horizontal(other.base - main.base);
                let low = main.base.y.min(other.base.y);
                let top = main.at(1.0).y.max(other.at(1.0).y);
                framed.base = (main.base + other.base) * 0.5;
                framed.base.y = low;
                framed.height = top - low;
                // Stand square to the pair, on the side they face.
                let square = between.cross(Vec3::Y).normalize_or(main.facing);
                let facing = main.facing + other.facing;
                front = if square.dot(facing) < -1e-4 {
                    -square
                } else {
                    square
                };
                framed.facing = front;
                least_width = (between.length() + main.half_width + other.half_width) / 0.7;
            }
            let (mut picture, middle) = framing(size, shot.headroom, &framed, gate.aspect);
            picture = picture.max(least_width / gate.aspect as f32);
            let target = framed.base + Vec3::Y * middle;

            let around = Quat::from_rotation_y(shot.side.degrees().to_radians()) * front;
            let lens_factor = (default_lens / gate.area.height_mm) as f32;
            let floor = framed.base.y + LOWEST;
            let position = match shot.height {
                Some(height) => {
                    let above = match height {
                        Height::Named(HeightName::Eye) => framed.rise(figure::EYE),
                        Height::Named(HeightName::Shoulder) => framed.rise(figure::SHOULDER),
                        Height::Named(HeightName::Hip) => framed.rise(figure::HIP),
                        Height::Named(HeightName::Ground) => LOWEST,
                        Height::Metres(metres) => metres,
                    };
                    let distance = picture * lens_factor;
                    let rise = framed.base.y + above - target.y;
                    if rise.abs() >= distance {
                        camera.problems.push(format!(
                            "at that height the camera is {:.2} m above or below what it frames, but a {} on a {default_lens} mm lens is only {distance:.2} m away; use a longer lens, a wider size, or a height nearer the subject",
                            rise.abs(),
                            size.name()
                        ));
                    }
                    let level = (distance * distance - rise * rise)
                        .max(0.0)
                        .sqrt()
                        .max(0.05);
                    target + around * level + Vec3::Y * rise
                }
                None => {
                    let pitch = match shot.angle {
                        Angle::EyeLevel => 0.0_f32,
                        Angle::High => 25.0,
                        Angle::Low => -25.0,
                        Angle::Overhead => 88.0,
                    }
                    .to_radians();
                    // Seen from above or below, a standing subject looks
                    // shorter, until what matters is how wide it is.
                    let footprint = framed.half_width * 2.0 / 0.5;
                    let seen = (picture * pitch.cos()).max(footprint * pitch.sin().abs());
                    let distance = seen * lens_factor;
                    let mut position =
                        target + around * distance * pitch.cos() + Vec3::Y * distance * pitch.sin();
                    if position.y < floor {
                        // The floor is in the way: go as low as it allows.
                        let rise = floor - target.y;
                        let level = (distance * distance - rise * rise)
                            .max(0.0)
                            .sqrt()
                            .max(0.05);
                        position = target + around * level + Vec3::Y * rise;
                        camera.notes.push(format!(
                            "the floor limits how low the camera can go: it looks up {:.0} degrees",
                            (-rise).atan2(level).to_degrees()
                        ));
                    }
                    position
                }
            };
            (position, target)
        };

        let mut rotation = rotation_looking_along(target - position, Vec3::Y);
        // Turn the camera so that the subject sits on a third line.
        let third = match shot.thirds {
            // Over a shoulder, `thirds` picks the shoulder instead.
            _ if foreground.is_some() => 0.0,
            Thirds::Left => -1.0,
            Thirds::Center => 0.0,
            Thirds::Right => 1.0,
        };
        let half_width = gate.width_seen_mm() / (2.0 * camera.focal_length_mm);
        rotation *= Quat::from_rotation_y((third * half_width / 3.0).atan() as f32);
        rotation *= Quat::from_rotation_z(-shot.dutch_deg.to_radians());
        camera.rig = Rig::Solved {
            position,
            rotation,
            target,
        };

        camera.check(shot, stage, &camera.at(project, shot, stage, 0.0), "");
        // A following camera ends wherever its subject does, which the
        // set as it stands at the start cannot be held against.
        if shot
            .camera_move
            .as_ref()
            .is_some_and(|a_move| a_move.kind != MoveType::Follow)
        {
            let last = f64::from(project.shot_frames(shot).saturating_sub(1));
            let end = camera.at(project, shot, stage, last);
            camera.check(shot, stage, &end, " by the end of the move");
        }
        camera.check_rig(project, shot, stage);
        Ok(camera)
    }

    /// Hold the shot against what its rig can do.
    fn check_rig(&mut self, project: &Project, shot: &Shot, stage: &Stage) {
        let Some(rig) = &shot.rig else { return };
        let frames = project.shot_frames(shot).max(1);
        let path: Vec<Vec3> = (0..frames)
            .map(|frame| self.placed(project, shot, stage, f64::from(frame)).0)
            .collect();
        let from: Vec<usize> = shot.from.iter().filter_map(|id| stage.find(id)).collect();
        let (problems, notes) = rig.check(&path, project.frame_rate().as_f64(), stage, &from);
        self.problems.extend(problems);
        self.notes.extend(notes);
    }

    /// Where the camera is and how it is turned at a frame, before any
    /// unsteadiness of its rig.
    fn placed(&self, project: &Project, shot: &Shot, stage: &Stage, frame: f64) -> (Vec3, Quat) {
        let subject = self.subject.map(|index| Subject::of(stage, index));
        match (&self.rig, &shot.camera) {
            (Rig::Placed, Some(placed)) => {
                let position = Vec3::from(placed.position.at(frame));
                let target = match (&placed.look_at, subject) {
                    (Some(look_at), _) => Vec3::from(look_at.at(frame)),
                    (None, Some(subject)) => subject.focus_point(),
                    (None, None) => position + Vec3::NEG_Z,
                };
                let rotation = rotation_looking_along(target - position, Vec3::Y)
                    * Quat::from_rotation_z(-shot.dutch_deg.to_radians());
                (position, rotation)
            }
            (
                Rig::Solved {
                    position,
                    rotation,
                    target,
                },
                _,
            ) => {
                let (mut position, rotation) =
                    moved(project, shot, *position, *rotation, *target, frame);
                // Following: go where the subject has gone since the move
                // began.
                if let (Some(a_move), Some(index)) = (&shot.camera_move, self.subject)
                    && a_move.kind == MoveType::Follow
                {
                    let rate = project.frame_rate().as_f64();
                    let from = a_move.start_s * rate;
                    let until = a_move
                        .duration_s
                        .map_or(f64::MAX, |duration| from + duration * rate);
                    let now = frame.clamp(from, until.max(from));
                    position +=
                        stage.place_of(index, shot, now) - stage.place_of(index, shot, from);
                }
                (position, rotation)
            }
            (Rig::Placed, None) => (Vec3::ZERO, Quat::IDENTITY),
        }
    }

    /// How far through its move the shot is at a frame, from 0 to 1.
    fn progress(project: &Project, shot: &Shot, frame: f64) -> f64 {
        let Some(camera_move) = &shot.camera_move else {
            return 0.0;
        };
        let rate = project.frame_rate().as_f64();
        let length = f64::from(project.shot_frames(shot)) / rate;
        let duration = camera_move
            .duration_s
            .unwrap_or((length - camera_move.start_s).max(1.0 / rate));
        camera_move
            .ease
            .apply((frame / rate - camera_move.start_s) / duration)
    }

    /// Note anything that makes the camera position unusable.
    fn check(&mut self, shot: &Shot, stage: &Stage, state: &CameraState, when: &str) {
        let from: Vec<usize> = shot.from.iter().filter_map(|id| stage.find(id)).collect();
        if let Some(inside) = stage.containing(state.position, &from) {
            self.problems.push(format!(
                "the camera would be inside \"{}\"{when}; bring it closer to the subject with a shorter lens or a tighter size, or move what is in the way",
                stage.objects[inside].id
            ));
            return;
        }
        if let Some(subject) = self.subject {
            let aim = Subject::of(stage, subject).focus_point();
            if let Some((blocker, _)) = stage.first_between(state.position, aim, &self.cast) {
                self.problems.push(format!(
                    "\"{}\" is between the camera and \"{}\"{when}",
                    stage.objects[blocker].id, stage.objects[subject].id
                ));
            }
        }
    }

    /// The camera at a frame of the shot. The stage must be posed at that
    /// frame.
    pub fn at(&self, project: &Project, shot: &Shot, stage: &Stage, frame: f64) -> CameraState {
        let subject = self.subject.map(|index| Subject::of(stage, index));
        let (mut position, mut rotation) = self.placed(project, shot, stage, frame);
        if let Some(rig) = &shot.rig {
            let seconds = frame / project.frame_rate().as_f64();
            let (offset, turn) = rig.unsteadiness(&shot.id, seconds);
            position += rotation * offset;
            rotation *= turn;
        }

        let forward = rotation * Vec3::NEG_Z;
        let focus_point = match &shot.focus {
            Some(FocusSpec::Metres(_)) => None,
            Some(FocusSpec::On(id)) => stage
                .find(id)
                .map(|index| Subject::of(stage, index).focus_point()),
            None => subject.map(|subject| subject.focus_point()),
        };
        let focus_m = match (&shot.focus, focus_point) {
            (Some(FocusSpec::Metres(metres)), _) => Some(*metres),
            // Focus is measured along the way the lens points.
            (_, Some(point)) => Some(f64::from((point - position).dot(forward))),
            _ => None,
        };
        // A rack focus pulls from there to something else.
        let racked = shot
            .camera_move
            .as_ref()
            .filter(|a_move| a_move.kind == MoveType::RackFocus)
            .and_then(|a_move| stage.find(a_move.to.as_deref()?))
            .map(|index| {
                let point = Subject::of(stage, index).focus_point();
                f64::from((point - position).dot(forward))
            });
        let focus_m = match (focus_m, racked) {
            (Some(from), Some(to)) => {
                Some(from + (to - from) * Self::progress(project, shot, frame))
            }
            (focus_m, _) => focus_m,
        }
        .filter(|distance| *distance > self.focal_length_mm / 1000.0 * 1.05);
        CameraState {
            position,
            rotation,
            focal_length_mm: self.focal_length_mm,
            focus_m,
            f_stop: shot.t_stop.or(project.camera.t_stop),
        }
    }

    /// Whether the camera changes over the shot.
    pub fn moves(&self, shot: &Shot) -> bool {
        shot.camera_move.is_some()
            || shot.rig.as_ref().is_some_and(|rig| rig.shake() > 0.0)
            || shot.camera.as_ref().is_some_and(|camera| {
                camera.position.moves() || camera.look_at.as_ref().is_some_and(|look| look.moves())
            })
    }
}

/// Apply a shot's camera move to where the camera starts.
fn moved(
    project: &Project,
    shot: &Shot,
    position: Vec3,
    rotation: Quat,
    target: Vec3,
    frame: f64,
) -> (Vec3, Quat) {
    let Some(camera_move) = &shot.camera_move else {
        return (position, rotation);
    };
    let rate = project.frame_rate().as_f64();
    let seconds = frame / rate;
    let length = f64::from(project.shot_frames(shot)) / rate;
    let duration = camera_move
        .duration_s
        .unwrap_or((length - camera_move.start_s).max(1.0 / rate));
    let progress = camera_move
        .ease
        .apply((seconds - camera_move.start_s) / duration) as f32;
    let distance = camera_move.distance_m.unwrap_or(0.0) * progress;
    let angle = (camera_move.angle_deg.unwrap_or(0.0) * progress).to_radians();

    let forward = rotation * Vec3::NEG_Z;
    let right = rotation * Vec3::X;
    match camera_move.kind {
        MoveType::PushIn => (position + forward * distance, rotation),
        MoveType::PullOut => (position - forward * distance, rotation),
        MoveType::TruckLeft => (position - right * distance, rotation),
        MoveType::TruckRight => (position + right * distance, rotation),
        MoveType::PedestalUp => (position + Vec3::Y * distance, rotation),
        MoveType::PedestalDown => (position - Vec3::Y * distance, rotation),
        // Pans turn about the upright, whichever way the camera is tilted.
        MoveType::PanLeft => (position, Quat::from_rotation_y(angle) * rotation),
        MoveType::PanRight => (position, Quat::from_rotation_y(-angle) * rotation),
        MoveType::TiltUp => (position, rotation * Quat::from_rotation_x(angle)),
        MoveType::TiltDown => (position, rotation * Quat::from_rotation_x(-angle)),
        MoveType::CraneUp | MoveType::CraneDown => {
            let sign = if camera_move.kind == MoveType::CraneUp {
                1.0
            } else {
                -1.0
            };
            let risen = position + Vec3::Y * sign * distance;
            // Tilt by as much as the way to the subject has tipped.
            let pitch = |from: Vec3| {
                let way = target - from;
                way.y.atan2(Vec3::new(way.x, 0.0, way.z).length())
            };
            let tilt = pitch(risen) - pitch(position);
            (risen, rotation * Quat::from_rotation_x(tilt))
        }
        // These leave the camera's own move to others: one goes with the
        // subject, the other only shifts focus.
        MoveType::Follow | MoveType::RackFocus => (position, rotation),
        MoveType::ArcLeft | MoveType::ArcRight => {
            // Moving to the camera's left takes it clockwise seen from above.
            let sign = if camera_move.kind == MoveType::ArcLeft {
                -1.0
            } else {
                1.0
            };
            let turn = Quat::from_rotation_y(sign * angle);
            (target + turn * (position - target), turn * rotation)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use corrode_core::glam::Vec4;
    use std::path::Path;

    /// A project with two people two metres apart facing each other along
    /// X, on a full-frame camera making a 16:9 picture.
    fn project(objects: &str, shot: &str) -> Project {
        let text = format!(
            r#"{{"corrode": 1, "name": "t", "picture": {{"width": 1920, "height": 1080}},
            "camera": {{"filmback": "full-frame", "lens_mm": 50}},
            "sets": {{"s": {{"objects": [
                {{"id": "floor", "type": "floor", "size": [40, 40]}},
                {{"id": "MARA", "type": "figure", "height": 1.7, "position": [0, 0, 0]}},
                {{"id": "JOE", "type": "figure", "height": 1.8, "position": [0, 0, 1.5], "rotation_deg": [0, 180, 0]}}
                {objects}]}}}},
            "sequences": [{{"name": "a", "scenes": [{{"name": "1", "set": "s", "shots": [{shot}]}}]}}]}}"#
        );
        Project::from_json(&text).unwrap_or_else(|problems| panic!("{problems:?}"))
    }

    struct Solved {
        project: Project,
        stage: Stage,
        camera: ShotCamera,
    }

    impl Solved {
        fn state(&self, frame: f64) -> CameraState {
            let shot = &self.project.shots()[0];
            self.camera.at(&self.project, shot.shot, &self.stage, frame)
        }

        /// Where a point lands in the picture: x and y from -1 to 1, with
        /// y up.
        fn project(&self, point: Vec3) -> (f32, f32) {
            let gate = Gate::of(&self.project);
            let view = self.state(0.0).view(&gate);
            let clip = view.projection_matrix(gate.aspect as f32)
                * view.view_matrix()
                * Vec4::new(point.x, point.y, point.z, 1.0);
            (clip.x / clip.w, clip.y / clip.w)
        }
    }

    fn solve_with(objects: &str, shot: &str) -> Solved {
        let project = project(objects, shot);
        let entry = project.shots()[0];
        let mut stage = Stage::build(&project.sets["s"], Path::new(".")).unwrap();
        stage.pose(entry.shot, 0.0);
        let camera = ShotCamera::resolve(&project, entry.shot, &stage).unwrap();
        Solved {
            project: project.clone(),
            stage,
            camera,
        }
    }

    fn solve(shot: &str) -> Solved {
        solve_with("", shot)
    }

    fn close(a: f32, b: f32, tolerance: f32) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn an_anamorphic_lens_takes_in_more_across_for_the_same_focal_length() {
        let shot = r#"{"id": "1", "lens_mm": 40,
            "camera": {"position": [0, 1, 5], "look_at": [0, 1, 0]}}"#;
        let mut project = project("", shot);
        project.picture.width = 2880;
        project.picture.height = 1200;
        let solve = |project: &Project| {
            let entry = project.shots()[0];
            let mut stage = Stage::build(&project.sets["s"], Path::new(".")).unwrap();
            stage.pose(entry.shot, 0.0);
            let camera = ShotCamera::resolve(project, entry.shot, &stage).unwrap();
            Solved {
                project: project.clone(),
                stage,
                camera,
            }
        };
        // Spherical: a 2.4 picture is a 36 by 15 mm strip of the sensor.
        let spherical = solve(&project);
        let (x, _) = spherical.project(Vec3::new(5.0 * 18.0 / 40.0, 1.0, 0.0));
        let (_, y) = spherical.project(Vec3::new(0.0, 1.0 + 5.0 * 7.5 / 40.0, 0.0));
        assert!(close(x, 1.0, 1e-4) && close(y, 1.0, 1e-4), "{x} {y}");

        // A 2x anamorphic squeezes it onto 28.8 by 24 mm: the whole
        // height of the sensor, and as much across as a 57.6 mm wide one.
        project.camera.squeeze = 2.0;
        let gate = Gate::of(&project);
        assert!((gate.area.width_mm - 28.8).abs() < 1e-9 && gate.area.height_mm == 24.0);
        assert!((gate.width_seen_mm() - 57.6).abs() < 1e-9);
        let squeezed = solve(&project);
        let (x, _) = squeezed.project(Vec3::new(5.0 * 28.8 / 40.0, 1.0, 0.0));
        let (_, y) = squeezed.project(Vec3::new(0.0, 1.0 + 5.0 * 12.0 / 40.0, 0.0));
        assert!(close(x, 1.0, 1e-4) && close(y, 1.0, 1e-4), "{x} {y}");
        // The renderers are told, so that blur comes out oval.
        let lens = squeezed.state(0.0).view(&gate).lens;
        assert!(lens.is_none_or(|lens| lens.squeeze == 2.0));
        let report = crate::query::camera_report(&squeezed.state(0.0), &gate);
        let across = 2.0 * (28.8_f64 / 40.0).atan().to_degrees();
        assert!((report.horizontal_fov_deg - across).abs() < 1e-6);
        assert_eq!(report.squeeze, 2.0);

        // Only real squeezes are taken.
        let text = serde_json::to_string(&project)
            .unwrap()
            .replace("\"squeeze\":2.0", "\"squeeze\":3.0");
        let problems = Project::from_json(&text).unwrap_err();
        assert!(
            problems[0].starts_with("camera.squeeze: must be from 1"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_shot_is_held_to_what_its_rig_can_do() {
        // Seen from her side, clear of Joe. A push in of 1.5 m over the two seconds of the shot, on track.
        let push = |rig: &str| {
            solve(&format!(
                r#"{{"id": "1", "subject": "MARA", "side": "profile-left", "size": "medium", "seconds": 2,
                    "move": {{"type": "push-in", "distance_m": 1.5}}, "rig": {rig}}}"#
            ))
            .camera
        };
        let dolly = push(r#"{"type": "dolly"}"#);
        assert!(dolly.problems.is_empty(), "{:?}", dolly.problems);
        assert!(
            dolly
                .notes
                .iter()
                .any(|note| note.starts_with("on a dolly: 1.50 m of track")),
            "{:?}",
            dolly.notes
        );
        let short = push(r#"{"type": "dolly", "track_m": 1}"#);
        assert!(short.problems[0].contains("needs 1.50 m of track and there are 1 m"));
        let slow = push(r#"{"type": "dolly", "max_speed": 0.5}"#);
        assert!(
            slow.problems[0].contains("a dolly manages 0.5 m/s"),
            "{:?}",
            slow.problems
        );
        let sticks = push(r#"{"type": "tripod"}"#);
        assert!(sticks.problems[0].contains("a tripod stays where it is"));

        // A pan is all a tripod needs.
        let pan = solve(
            r#"{"id": "1", "subject": "MARA", "side": "profile-left", "size": "medium",
                "move": {"type": "pan-left", "angle_deg": 20}, "rig": {"type": "tripod"}}"#,
        );
        assert!(pan.camera.problems.is_empty(), "{:?}", pan.camera.problems);

        // Handheld, a shot with no move still moves, a little, and the
        // same way each time it is asked.
        let shot = |rig: &str| {
            solve(&format!(
                r#"{{"id": "1", "subject": "MARA", "side": "profile-left", "size": "medium" {rig}}}"#
            ))
        };
        let (held, steady) = (shot(r#", "rig": {"type": "handheld"}"#), shot(""));
        let entry = held.project.shots()[0];
        assert!(held.camera.moves(entry.shot));
        assert!(!steady.camera.moves(steady.project.shots()[0].shot));
        let apart = held
            .state(7.0)
            .position
            .distance(steady.state(7.0).position);
        assert!(apart > 1e-4 && apart < 0.03, "{apart}");
        assert_eq!(held.state(7.0), held.state(7.0));
        assert_ne!(held.state(7.0).rotation, held.state(8.0).rotation);
        assert!(
            held.camera.problems.is_empty(),
            "{:?}",
            held.camera.problems
        );

        // A rig that makes no sense is caught when the project is read.
        let text = serde_json::to_string(&held.project)
            .unwrap()
            .replace("\"shake\":null", "\"shake\":7");
        let problems = Project::from_json(&text).unwrap_err().join("\n");
        assert!(
            problems.contains("rig: \"shake\" must be from 0 to 3"),
            "{problems}"
        );
    }

    #[test]
    fn someone_sitting_is_framed_by_where_their_body_is() {
        // A chair's worth of height off: the hips at 0.48 m, not 0.9.
        let sat = r#", {"id": "ANA", "type": "figure", "height": 1.7, "pose": "sitting",
            "position": [10, 0, 0]}"#;
        let solved = solve_with(
            sat,
            r#"{"id": "1", "subject": "ANA", "size": "medium-close-up", "headroom": 0.08}"#,
        );
        assert!(
            solved.camera.problems.is_empty(),
            "{:?}",
            solved.camera.problems
        );
        let hips = 1.7 * figure::KNEE;
        let chest = hips + 1.7 * (figure::CHEST - figure::HIP);
        let crown = hips + 1.7 * (1.0 - figure::HIP);
        let (_, bottom) = solved.project(Vec3::new(10.0, chest, 0.0));
        let (_, top) = solved.project(Vec3::new(10.0, crown, 0.0));
        assert!(
            close(bottom, -1.0, 2e-3) && close(top, 1.0 - 2.0 * 0.08, 2e-3),
            "{bottom} {top}"
        );
        // The camera is at her eye level, which is lower, and as far off
        // as for someone standing: it is the same amount of her.
        let state = solved.state(0.0);
        let standing =
            solve(r#"{"id": "1", "subject": "MARA", "size": "medium-close-up", "headroom": 0.08}"#);
        assert!(close(
            state.position.z,
            standing.state(0.0).position.z,
            1e-3
        ));
        assert!(state.position.y < standing.state(0.0).position.y - 0.35);
        // Focus is on her eyes where they are.
        let eyes = hips + 1.7 * (figure::EYE - figure::HIP);
        let subject = Subject::of(&solved.stage, solved.stage.find("ANA").unwrap());
        assert!(close(subject.focus_point().y, eyes, 1e-3));
        // A full shot takes in less: she is 1.29 m high, not 1.7, and it
        // is still called a full shot.
        let full = solve_with(sat, r#"{"id": "1", "subject": "ANA", "size": "full"}"#);
        let subject = Subject::of(&full.stage, full.stage.find("ANA").unwrap());
        let (_, feet) = full.project(Vec3::new(10.0, 0.0, 0.0));
        let (_, head) = full.project(Vec3::new(10.0, subject.rise(1.0), 0.0));
        assert!(close(head - feet, 2.0 * 0.84, 5e-3), "{feet} {head}");
        let gate = Gate::of(&full.project);
        let away = f64::from(full.state(0.0).position.z);
        assert_eq!(subject.size_in(gate.height_at(away, 50.0)), Size::Full);

        // Someone lying is framed whole, as a thing, and focused on at
        // the eyes.
        let lying = solve_with(
            r#", {"id": "ANA", "type": "figure", "height": 1.7, "pose": "lying",
                "position": [10, 0, 0]}"#,
            r#"{"id": "1", "subject": "ANA", "size": "full", "side": "profile-left", "angle": "high"}"#,
        );
        let subject = Subject::of(&lying.stage, lying.stage.find("ANA").unwrap());
        assert!(!subject.is_figure && subject.height < 0.3);
        assert!(subject.focus_point().y < 0.2 && subject.focus_point().z < -0.6);
    }

    #[test]
    fn a_crane_rises_and_keeps_the_subject_where_it_was() {
        let solved = solve(
            r#"{"id": "1", "subject": "MARA", "side": "profile-left", "size": "full", "seconds": 4,
                "move": {"type": "crane-up", "distance_m": 2}}"#,
        );
        assert!(
            solved.camera.problems.is_empty(),
            "{:?}",
            solved.camera.problems
        );
        let (start, end) = (solved.state(0.0), solved.state(95.0));
        assert!(close(end.position.y - start.position.y, 2.0, 0.01));
        assert!(close(end.position.x, start.position.x, 1e-4));
        // It looks down by as much as keeps her framed: the middle of
        // the picture is still on her.
        assert!(end.forward().y < start.forward().y - 0.2);
        let middle = |state: &CameraState| {
            let reach = (0.0 - state.position.x) / state.forward().x;
            state.position + state.forward() * reach
        };
        assert!(middle(&start).distance(middle(&end)) < 0.02);
        // Half way up it is half way round.
        let half = solved.state(47.5);
        assert!(close(half.position.y - start.position.y, 1.0, 0.02));
        // Down is the same the other way, and stops at the floor's rules.
        let down = solve(
            r#"{"id": "1", "subject": "MARA", "side": "profile-left", "size": "full",
                "move": {"type": "crane-down", "distance_m": 0.5}}"#,
        );
        assert!(down.state(47.0).position.y < down.state(0.0).position.y - 0.49);
        // On a dolly a crane move is a problem; on a crane it is not.
        let on = |rig: &str| {
            solve(&format!(
                r#"{{"id": "1", "subject": "MARA", "side": "profile-left", "size": "full",
                    "seconds": 4, "move": {{"type": "crane-up", "distance_m": 2}},
                    "rig": {{"type": "{rig}"}}}}"#
            ))
            .camera
            .problems
        };
        assert!(
            on("dolly").join("\n").contains("use a crane"),
            "{:?}",
            on("dolly")
        );
        assert!(on("crane").is_empty(), "{:?}", on("crane"));
    }

    #[test]
    fn a_following_camera_goes_where_its_subject_goes() {
        let walk = r#""action": [{"object": "MARA",
            "path": {"points": [[0, 0, 0], [-6, 0, 0]], "speed": 1.5, "start_s": 1}}]"#;
        let mut solved = solve(&format!(
            r#"{{"id": "1", "subject": "MARA", "side": "front", "size": "full", "seconds": 6,
                "move": {{"type": "follow"}}, {walk}}}"#
        ));
        assert!(
            solved.camera.problems.is_empty(),
            "{:?}",
            solved.camera.problems
        );
        let entry = solved.project.shots()[0];
        let start = solved.state(0.0);
        let mut apart = Vec::new();
        for frame in [0.0, 24.0, 60.0, 100.0, 143.0] {
            solved.stage.pose(entry.shot, frame);
            let state = solved.state(frame);
            let mara = solved.stage.objects[solved.stage.find("MARA").unwrap()].position;
            // The camera has gone exactly as far as she has, and looks
            // the same way.
            assert!(
                (state.position - start.position - mara).length() < 1e-4,
                "{frame}"
            );
            assert_eq!(state.rotation, start.rotation);
            apart.push(state.position.distance(mara));
        }
        assert!(
            apart
                .iter()
                .all(|distance| close(*distance, apart[0], 1e-4))
        );
        assert!(solved.state(143.0).position.x < -5.9);
        // Following only for a while leaves the camera where it was when
        // it stopped.
        let mut part = solve(&format!(
            r#"{{"id": "1", "subject": "MARA", "side": "front", "size": "full", "seconds": 6,
                "move": {{"type": "follow", "start_s": 1, "duration_s": 2}}, {walk}}}"#
        ));
        let entry = part.project.shots()[0];
        part.stage.pose(entry.shot, 143.0);
        let moved = part.state(143.0).position.x - part.state(0.0).position.x;
        // Two seconds from setting off: 0.375 m getting up to speed, then
        // 1.5 s at 1.5 m/s.
        assert!(close(moved, -2.625, 1e-3), "{moved}");
        // The rig is held to the speed she sets.
        let slow = solve(&format!(
            r#"{{"id": "1", "subject": "MARA", "side": "front", "size": "full", "seconds": 6,
                "move": {{"type": "follow"}}, "rig": {{"type": "dolly", "max_speed": 1}}, {walk}}}"#
        ));
        let problems = slow.camera.problems.join("\n");
        assert!(problems.contains("a dolly manages 1 m/s"), "{problems}");
        assert!(problems.contains("the track is straight") || !problems.contains("bends"));
    }

    #[test]
    fn a_rack_focus_pulls_from_one_person_to_another() {
        let solved = solve(
            r#"{"id": "1", "subject": "MARA", "side": "three-quarter-left", "size": "medium",
                "seconds": 2, "t_stop": 2,
                "move": {"type": "rack-focus", "to": "JOE", "start_s": 0.5, "duration_s": 1}}"#,
        );
        assert!(
            solved.camera.problems.is_empty(),
            "{:?}",
            solved.camera.problems
        );
        let entry = solved.project.shots()[0];
        assert!(solved.camera.moves(entry.shot));
        let start = solved.state(0.0);
        let along = |id: &str| {
            let subject = Subject::of(&solved.stage, solved.stage.find(id).unwrap());
            f64::from((subject.focus_point() - start.position).dot(start.forward()))
        };
        let (near, far) = (along("MARA"), along("JOE"));
        assert!((near - far).abs() > 0.3, "{near} {far}");
        // Held on her, pulled across over the second, held on him; the
        // camera does not move.
        assert!((start.focus_m.unwrap() - near).abs() < 1e-6);
        assert!((solved.state(12.0).focus_m.unwrap() - near).abs() < 1e-6);
        assert!((solved.state(24.0).focus_m.unwrap() - (near + far) * 0.5).abs() < 1e-6);
        assert!((solved.state(36.0).focus_m.unwrap() - far).abs() < 1e-6);
        assert!((solved.state(47.0).focus_m.unwrap() - far).abs() < 1e-6);
        assert_eq!(solved.state(47.0).position, start.position);
        assert_eq!(solved.state(47.0).rotation, start.rotation);
    }

    #[test]
    fn moves_that_are_wrongly_described_are_refused() {
        for (a_move, expected) in [
            (r#"{"type": "rack-focus"}"#, "a rack focus needs \"to\""),
            (
                r#"{"type": "rack-focus", "to": "BOB"}"#,
                "move.to: there is no object \"BOB\"",
            ),
            (
                r#"{"type": "rack-focus", "to": "JOE", "distance_m": 1}"#,
                "does not use \"distance_m\"",
            ),
            (
                r#"{"type": "follow", "distance_m": 2}"#,
                "does not use \"distance_m\"",
            ),
            (
                r#"{"type": "push-in", "distance_m": 1, "to": "JOE"}"#,
                "only a rack focus uses \"to\"",
            ),
            (
                r#"{"type": "crane-up"}"#,
                "needs \"distance_m\", greater than 0",
            ),
            (
                r#"{"type": "crane-up", "angle_deg": 10, "distance_m": 1}"#,
                "does not use \"angle_deg\"",
            ),
        ] {
            let text = serde_json::to_string(&project(
                "",
                r#"{"id": "1", "subject": "MARA", "size": "medium"}"#,
            ))
            .unwrap()
            .replace("\"move\":null", &format!("\"move\":{a_move}"));
            let problems = Project::from_json(&text).unwrap_err().join("\n");
            assert!(
                problems.contains(expected),
                "wanted {expected:?} in {problems}"
            );
        }
    }

    #[test]
    fn a_medium_close_up_cuts_at_the_chest() {
        let solved =
            solve(r#"{"id": "1", "subject": "MARA", "size": "medium-close-up", "headroom": 0.08}"#);
        assert!(
            solved.camera.problems.is_empty(),
            "{:?}",
            solved.camera.problems
        );
        // The chest is on the bottom edge and the head has 8% of the
        // picture's height above it.
        let (x, bottom) = solved.project(Vec3::new(0.0, 1.7 * figure::CHEST, 0.0));
        assert!(close(x, 0.0, 1e-4) && close(bottom, -1.0, 1e-3), "{bottom}");
        let (_, top) = solved.project(Vec3::new(0.0, 1.7, 0.0));
        assert!(close(top, 1.0 - 2.0 * 0.08, 1e-3), "{top}");
        // MARA faces +Z, so the camera is in front of her, level.
        let state = solved.state(0.0);
        assert!(state.position.z > 0.5 && close(state.position.x, 0.0, 1e-5));
        assert!(close(state.forward().y, 0.0, 1e-5));
        // 0.28 x 1.7 m of her fills 92% of a 20.25 mm high gate at 50 mm.
        let distance = 0.28 * 1.7 / 0.92 * 50.0 / 20.25;
        assert!(
            close(state.position.z, distance, 1e-3),
            "{}",
            state.position.z
        );
    }

    #[test]
    fn every_size_is_recognised_again() {
        let gate_height = 20.25;
        for size in Size::ALL {
            if size == Size::Insert {
                continue;
            }
            let solved = solve(&format!(
                r#"{{"id": "1", "subject": "MARA", "size": "{}", "side": "profile-left"}}"#,
                size.name()
            ));
            let state = solved.state(0.0);
            let distance =
                f64::from((state.position - Vec3::new(0.0, state.position.y, 0.0)).length());
            let relative = distance * gate_height / 50.0 / 1.7;
            assert_eq!(size_seen(relative), size, "{relative}");
        }
        // Sizes get tighter in order.
        let heights: Vec<f32> = Size::ALL[..8]
            .iter()
            .map(|size| relative_height(*size))
            .collect();
        assert!(
            heights.windows(2).all(|pair| pair[0] > pair[1]),
            "{heights:?}"
        );
    }

    #[test]
    fn a_full_shot_shows_head_and_feet() {
        let solved = solve(r#"{"id": "1", "subject": "MARA", "size": "full"}"#);
        let (_, feet) = solved.project(Vec3::ZERO);
        let (_, head) = solved.project(Vec3::new(0.0, 1.7, 0.0));
        assert!(
            close(feet, -0.84, 1e-3) && close(head, 0.84, 1e-3),
            "{feet} {head}"
        );
    }

    #[test]
    fn sides_are_the_subjects_own() {
        // MARA faces +Z, so her left is +X.
        let left =
            solve(r#"{"id": "1", "subject": "MARA", "size": "medium", "side": "profile-left"}"#);
        let position = left.state(0.0).position;
        assert!(
            position.x > 1.0 && close(position.z, 0.0, 1e-4),
            "{position}"
        );
        let behind = solve(r#"{"id": "1", "subject": "MARA", "size": "medium", "side": "back"}"#);
        assert!(behind.state(0.0).position.z < -1.0);
        // JOE is turned to face -Z, so his left is -X.
        let joe = solve(
            r#"{"id": "1", "subject": "JOE", "size": "medium", "side": "three-quarter-left"}"#,
        );
        let position = joe.state(0.0).position;
        assert!(position.x < -0.5 && position.z < 1.0, "{position}");
    }

    #[test]
    fn angles_and_heights() {
        let high = solve(r#"{"id": "1", "subject": "MARA", "size": "medium", "angle": "high"}"#);
        let state = high.state(0.0);
        assert!(close(
            state.forward().y,
            -(25.0_f32.to_radians().sin()),
            1e-4
        ));
        assert!(state.position.y > 1.7);

        // A low angle on a full shot would put the camera under the floor,
        // so it goes as low as it can and says so.
        let low = solve(r#"{"id": "1", "subject": "MARA", "size": "full", "angle": "low"}"#);
        assert!(close(low.state(0.0).position.y, LOWEST, 1e-5));
        assert!(low.camera.notes[0].contains("floor"));
        assert!(low.state(0.0).forward().y > 0.1);

        let hip = solve(r#"{"id": "1", "subject": "MARA", "size": "cowboy", "height": "hip"}"#);
        assert!(close(hip.state(0.0).position.y, 1.7 * figure::HIP, 1e-4));
        let metres = solve(r#"{"id": "1", "subject": "MARA", "size": "wide", "height": 3.0}"#);
        assert!(close(metres.state(0.0).position.y, 3.0, 1e-4));

        let overhead =
            solve(r#"{"id": "1", "subject": "MARA", "size": "full", "angle": "overhead"}"#);
        let state = overhead.state(0.0);
        assert!(state.forward().y < -0.99 && state.position.y > 2.0);
        // Too close to reach the height asked for.
        let stuck = solve(r#"{"id": "1", "subject": "MARA", "size": "close-up", "height": 4.0}"#);
        assert!(stuck.camera.problems[0].contains("longer lens"));
    }

    #[test]
    fn thirds_and_dutch() {
        let solved = solve(r#"{"id": "1", "subject": "MARA", "size": "medium", "thirds": "left"}"#);
        let middle = Vec3::new(0.0, solved.state(0.0).position.y, 0.0);
        let (x, y) = solved.project(middle);
        assert!(close(x, -1.0 / 3.0, 1e-3) && close(y, 0.0, 1e-3), "{x} {y}");

        let rolled = solve(r#"{"id": "1", "subject": "MARA", "size": "medium", "dutch_deg": 20}"#);
        // Rolled clockwise seen from behind, the camera's right dips.
        let right = rolled.state(0.0).rotation * Vec3::X;
        assert!(close(right.y, -(20.0_f32.to_radians().sin()), 1e-4));
    }

    #[test]
    fn a_two_shot_holds_both() {
        let solved = solve(r#"{"id": "1", "subject": "MARA", "with": "JOE", "size": "medium"}"#);
        assert!(solved.camera.problems.is_empty());
        for point in [Vec3::new(0.0, 1.6, 0.0), Vec3::new(0.0, 1.7, 1.5)] {
            let (x, y) = solved.project(point);
            assert!(x.abs() < 0.8 && y.abs() < 1.0, "{x} {y}");
        }
        // Square to the line between them, which runs along Z.
        let state = solved.state(0.0);
        assert!(close(state.position.z, 0.75, 1e-4) && state.position.x.abs() > 1.0);
    }

    #[test]
    fn over_the_shoulder_stands_behind_the_foreground_and_picks_a_lens() {
        let solved = solve(
            r#"{"id": "1", "subject": "MARA", "foreground": "JOE", "size": "medium-close-up"}"#,
        );
        assert!(
            solved.camera.problems.is_empty(),
            "{:?}",
            solved.camera.problems
        );
        let state = solved.state(0.0);
        // JOE is at z = 1.5; the camera is 0.8 m behind him, a little to
        // one side, at his eye height.
        assert!(close(state.position.z, 2.3, 1e-4));
        assert!(state.position.x.abs() > 0.05 && state.position.x.abs() < 0.5);
        assert!(close(state.position.y, 1.8 * figure::EYE, 1e-4));
        assert!(solved.camera.notes[0].contains("mm lens"));
        // The lens makes the picture a medium close-up of MARA.
        let gate = Gate::of(&solved.project);
        let relative = gate.height_at(2.3, solved.camera.focal_length_mm) / 1.7;
        assert_eq!(size_seen(relative), Size::MediumCloseUp);
        // MARA is in the middle and JOE's head is 70% of the way to one
        // edge.
        let (x, _) = solved.project(Vec3::new(0.0, 1.5, 0.0));
        assert!(close(x, 0.0, 1e-3), "{x}");
        let (x, _) = solved.project(Vec3::new(0.0, 1.8 * figure::EYE, 1.5));
        assert!(close(x.abs(), 0.7, 0.02), "{x}");

        // A lens that cannot give the size asked for is a problem.
        let wrong = solve(
            r#"{"id": "1", "subject": "MARA", "foreground": "JOE", "size": "close-up", "lens_mm": 24}"#,
        );
        assert!(
            wrong.camera.problems[0].contains("use about"),
            "{:?}",
            wrong.camera.problems
        );
    }

    #[test]
    fn point_of_view_looks_from_the_eyes() {
        let solved = solve(r#"{"id": "1", "subject": "MARA", "from": "JOE"}"#);
        assert!(
            solved.camera.problems.is_empty(),
            "{:?}",
            solved.camera.problems
        );
        let state = solved.state(0.0);
        assert!(close(state.position.y, 1.8 * figure::EYE, 1e-4));
        assert!(state.position.z < 1.5 && state.position.z > 1.2);
        let (x, y) = solved.project(Vec3::new(0.0, 1.7 * figure::EYE, 0.0));
        assert!(close(x, 0.0, 1e-4) && close(y, 0.0, 1e-4));
    }

    #[test]
    fn says_when_something_is_in_the_way() {
        // A wall half a metre behind MARA.
        let wall = r#", {"id": "wall", "type": "wall", "length": 4, "height": 3, "position": [0, 0, -0.6]}"#;
        let blocked = solve_with(
            wall,
            r#"{"id": "1", "subject": "MARA", "size": "medium", "side": "back"}"#,
        );
        assert!(
            blocked.camera.problems[0].contains("\"wall\" is between the camera and \"MARA\""),
            "{:?}",
            blocked.camera.problems
        );
        // From the side there is nothing in the way.
        let clear = solve_with(
            wall,
            r#"{"id": "1", "subject": "MARA", "size": "medium", "side": "profile-left"}"#,
        );
        assert!(
            clear.camera.problems.is_empty(),
            "{:?}",
            clear.camera.problems
        );
        // A pillar just where the camera needs to stand.
        let pillar =
            r#", {"id": "pillar", "type": "box", "size": [1, 3, 1], "position": [0, 0, -2.4]}"#;
        let inside = solve_with(
            pillar,
            r#"{"id": "1", "subject": "MARA", "size": "medium", "side": "back"}"#,
        );
        assert!(
            inside.camera.problems[0].contains("inside \"pillar\""),
            "{:?}",
            inside.camera.problems
        );
        // In front of her stands JOE.
        let joe = solve(r#"{"id": "1", "subject": "MARA", "size": "full"}"#);
        assert!(joe.camera.problems[0].contains("\"JOE\" is between"));
    }

    #[test]
    fn moves_start_from_the_framing_and_travel_as_asked() {
        let solved = solve(
            r#"{"id": "1", "subject": "MARA", "size": "medium", "seconds": 4,
                "move": {"type": "push-in", "distance_m": 1.0, "ease": "linear"}}"#,
        );
        let start = solved.state(0.0);
        let half = solved.state(48.0);
        let end = solved.state(96.0);
        assert!(close(start.position.z - half.position.z, 0.5, 1e-4));
        assert!(close(start.position.z - end.position.z, 1.0, 1e-4));
        // Focus follows the subject as the camera closes in.
        assert!(close(
            (start.focus_m.unwrap() - end.focus_m.unwrap()) as f32,
            1.0,
            1e-4
        ));

        let arc = solve(
            r#"{"id": "1", "subject": "MARA", "size": "medium", "seconds": 2,
                "move": {"type": "arc-left", "angle_deg": 90, "ease": "linear"}}"#,
        );
        let (start, end) = (arc.state(0.0), arc.state(48.0));
        // From in front of her (+Z) round to the camera's left. Looking
        // along -Z, that is -X.
        assert!(
            close(end.position.z, 0.0, 1e-3) && end.position.x < -1.0,
            "{}",
            end.position
        );
        assert!(close(start.position.length(), end.position.length(), 1e-3));
        // Still aimed at her.
        assert!(close(end.forward().x, 1.0, 1e-3));

        let pan = solve(
            r#"{"id": "1", "subject": "MARA", "size": "medium",
                "move": {"type": "pan-right", "angle_deg": 30, "start_s": 1, "duration_s": 0.5, "ease": "linear"}}"#,
        );
        assert_eq!(pan.state(24.0).rotation, pan.state(0.0).rotation);
        let turned = pan.state(36.0).forward();
        assert!(
            close(turned.x, 30.0_f32.to_radians().sin(), 1e-4),
            "{turned}"
        );
    }

    #[test]
    fn a_camera_placed_by_hand_reports_what_it_sees() {
        let solved = solve(
            r#"{"id": "1", "subject": "MARA",
                "camera": {"position": {"keys": [{"frame": 0, "value": [-2, 1.6, 4]}, {"frame": 24, "value": [2, 1.6, 4]}]}}}"#,
        );
        assert!(
            solved.camera.problems.is_empty(),
            "{:?}",
            solved.camera.problems
        );
        assert_eq!(solved.state(12.0).position, Vec3::new(0.0, 1.6, 4.0));
        // It keeps looking at her eyes.
        let (x, y) = solved.project(Vec3::new(0.0, 1.7 * figure::EYE, 0.0));
        assert!(close(x, 0.0, 1e-4) && close(y, 0.0, 1e-4));
    }

    #[test]
    fn things_are_framed_by_their_own_size() {
        let cup = r#", {"id": "cup", "type": "box", "size": [0.08, 0.1, 0.08], "position": [3, 0.75, 0]}"#;
        let solved = solve_with(
            cup,
            r#"{"id": "1", "subject": "cup", "size": "insert", "lens_mm": 85}"#,
        );
        let (_, bottom) = solved.project(Vec3::new(3.0, 0.75, 0.0));
        let (_, top) = solved.project(Vec3::new(3.0, 0.85, 0.0));
        assert!(close(top - bottom, 1.6, 2e-2), "{}", top - bottom);
    }
}
