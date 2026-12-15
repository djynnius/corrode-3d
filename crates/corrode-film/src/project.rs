//! The project file: sets, and the sequences, scenes and shots filmed on
//! them.
//!
//! Lengths are in metres, with Y up. Angles are in degrees. Figures and
//! other objects face along positive Z when not turned.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use corrode_core::time::FrameRate;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use corrode_core::glam::Vec3;
use corrode_core::grade::Encoding;

use crate::animate::{Animated, Ease};
use crate::filmbacks;

/// A small project that shows the format: one set and six shots.
pub const EXAMPLE: &str = include_str!("example.json");

/// The version of the project format this build reads and writes.
pub const FORMAT_VERSION: u32 = 1;

/// A film project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Version of the project format. Must be 1.
    pub corrode: u32,
    pub name: String,
    /// Frames per second: a whole number, a fraction such as `30000/1001`,
    /// or 23.976, 29.97 or 59.94.
    #[serde(default = "default_frame_rate")]
    pub frame_rate: String,
    /// Size of the finished picture in pixels.
    #[serde(default)]
    pub picture: Picture,
    /// Camera settings shared by every shot unless the shot says otherwise.
    #[serde(default)]
    pub camera: CameraDefaults,
    /// Timecode of the first frame, as `HH:MM:SS:FF`, or `HH:MM:SS;FF` for
    /// drop-frame.
    #[serde(default = "default_start_timecode")]
    pub start_timecode: String,
    /// The places shots are filmed in, by name.
    pub sets: BTreeMap<String, Set>,
    #[serde(default)]
    pub sequences: Vec<Sequence>,
    /// Pictures and films to work from.
    #[serde(default)]
    pub references: Vec<Reference>,
    /// How pictures are written for the show's colour pipeline.
    #[serde(default)]
    pub look: Option<LookSpec>,
}

/// The show's colour pipeline: what the camera records, and the table
/// that turns that into the picture people watch.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookSpec {
    /// What pictures are written as: `display` (the default), or a
    /// camera's log recording, with no tone curve: `acescct`, `logc3`,
    /// `logc4`, `slog3` or `log3g10`.
    #[serde(default)]
    pub encoding: Option<String>,
    /// A `.cube` file with a 3D table, relative to the project file, that
    /// every picture is put through after its encoding: a show LUT.
    #[serde(default)]
    pub lut: Option<String>,
}

impl LookSpec {
    /// The encoding asked for.
    pub fn encoding(&self) -> Encoding {
        self.encoding
            .as_deref()
            .and_then(Encoding::from_name)
            .unwrap_or_default()
    }
}

fn default_frame_rate() -> String {
    "24".into()
}

fn default_start_timecode() -> String {
    "01:00:00:00".into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
}

impl Default for Picture {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraDefaults {
    /// A name from `corrode filmbacks`, or a size in millimetres such as
    /// `27.99x19.22`.
    #[serde(default = "default_filmback")]
    pub filmback: String,
    /// Focal length in millimetres for shots that do not give one.
    #[serde(default = "default_lens")]
    pub lens_mm: f64,
    /// Stop for shots that do not give one. With a focus, it sets depth of
    /// field; with an ISO, exposure.
    #[serde(default)]
    pub t_stop: Option<f64>,
    /// Sensor sensitivity. When set, pictures are exposed as a camera would
    /// expose them, and lights need real strengths.
    #[serde(default)]
    pub iso: Option<f64>,
    #[serde(default = "default_shutter_angle")]
    pub shutter_angle: f64,
    /// How much the lenses squeeze the picture sideways: 1 for spherical
    /// lenses, 1.3, 1.5, 1.8 or 2 for anamorphic ones. A squeezed lens
    /// takes in that many times more across for the same focal length,
    /// and its out-of-focus lights are upright ovals.
    #[serde(default = "default_squeeze")]
    pub squeeze: f64,
}

fn default_squeeze() -> f64 {
    1.0
}

fn default_filmback() -> String {
    filmbacks::DEFAULT.into()
}

fn default_lens() -> f64 {
    35.0
}

fn default_shutter_angle() -> f64 {
    180.0
}

impl Default for CameraDefaults {
    fn default() -> Self {
        Self {
            filmback: default_filmback(),
            lens_mm: default_lens(),
            t_stop: None,
            iso: None,
            shutter_angle: default_shutter_angle(),
            squeeze: default_squeeze(),
        }
    }
}

/// A place: its objects and its lighting. Every shot filmed on a set sees
/// the same set, so changing it changes them all.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Set {
    #[serde(default)]
    pub objects: Vec<Object>,
    #[serde(default)]
    pub lights: Vec<LightSpec>,
    #[serde(default)]
    pub surroundings: Surroundings,
}

/// Soft light from all around, and what shows behind everything. Colours
/// are linear red, green and blue, in candela per square metre when lights
/// have real strengths.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Surroundings {
    /// Light arriving from straight above.
    #[serde(default)]
    pub sky: Option<[f32; 3]>,
    /// Light arriving from straight below.
    #[serde(default)]
    pub ground: Option<[f32; 3]>,
    /// What the camera sees where there is nothing.
    #[serde(default)]
    pub background: Option<[f32; 3]>,
    /// Daylight: a sun where it would be, as strong and as warm as it
    /// would be under a clear sky, and a sky to match unless `sky` and
    /// `ground` are given. It is in real units, so the camera needs an
    /// `iso` and a `t_stop`.
    #[serde(default)]
    pub sun: Option<SunSpec>,
    /// A panorama photograph of the light all around (an HDRI) to light
    /// the set by, in place of `sky` and `ground`.
    #[serde(default)]
    pub hdri: Option<HdriSpec>,
}

/// A high dynamic range panorama that lights a set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HdriSpec {
    /// A Radiance `.hdr` file, relative to the project file: a panorama
    /// twice as wide as it is high, with the horizon along its middle.
    /// Its middle faces along -Z.
    pub file: String,
    /// Degrees to turn it about the upright: positive brings what was
    /// ahead round to the left.
    #[serde(default)]
    pub turn_deg: f32,
    /// What its light is multiplied by. Defaults to 1.
    #[serde(default)]
    pub strength: Option<f32>,
    /// Instead of `strength`: scale it so that level ground in the open
    /// gets this many lux, for a camera with an `iso`.
    #[serde(default)]
    pub lux: Option<f32>,
    /// Whether the camera sees it behind the set. Defaults to true,
    /// unless the surroundings give a `background` colour.
    #[serde(default)]
    pub backdrop: Option<bool>,
}

impl HdriSpec {
    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.file.trim().is_empty() {
            problems.push("file: needs the name of a .hdr file".into());
        }
        if !self.turn_deg.is_finite() {
            problems.push("turn_deg: must be a number".into());
        }
        for (field, value) in [("strength", self.strength), ("lux", self.lux)] {
            if value.is_some_and(|value| !(value > 0.0 && value.is_finite())) {
                problems.push(format!("{field}: must be greater than 0"));
            }
        }
        if self.strength.is_some() && self.lux.is_some() {
            problems.push("give \"strength\" or \"lux\", not both".into());
        }
        problems
    }
}

/// Where the sun is: either worked out from a place, date and time, or
/// given as a direction.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SunSpec {
    /// Degrees north of the equator; south is negative.
    #[serde(default)]
    pub latitude: Option<f64>,
    /// Degrees east of Greenwich; west is negative.
    #[serde(default)]
    pub longitude: Option<f64>,
    /// The day, as `2026-06-21`.
    #[serde(default)]
    pub date: Option<String>,
    /// Clock time there, as `17:30`.
    #[serde(default)]
    pub time: Option<String>,
    /// Hours the clock there is ahead of UTC: 1 for Paris in winter, -7
    /// for Los Angeles in summer.
    #[serde(default)]
    pub utc_offset: f64,
    /// Instead of a place and time: degrees clockwise from north.
    #[serde(default)]
    pub azimuth_deg: Option<f64>,
    /// Instead of a place and time: degrees above the horizon.
    #[serde(default)]
    pub elevation_deg: Option<f64>,
    /// Which way north is on the set: degrees clockwise, seen from above,
    /// from the -Z axis. At 0, north is -Z and east is +X.
    #[serde(default)]
    pub north_deg: f64,
}

impl SunSpec {
    /// Where the sun is in the sky.
    pub fn position(&self) -> Result<corrode_core::sun::SunPosition, String> {
        use corrode_core::sun::{self, SunPosition};
        let by_place = [
            self.latitude.is_some(),
            self.longitude.is_some(),
            self.date.is_some(),
            self.time.is_some(),
        ];
        match (self.azimuth_deg, self.elevation_deg) {
            (Some(azimuth_deg), Some(elevation_deg)) => {
                if by_place.contains(&true) {
                    return Err(
                        "give a place, date and time, or an azimuth and elevation, not both".into(),
                    );
                }
                if !(-90.0..=90.0).contains(&elevation_deg) || !azimuth_deg.is_finite() {
                    return Err("elevation_deg: must be from -90 to 90".into());
                }
                return Ok(SunPosition {
                    azimuth_deg: azimuth_deg.rem_euclid(360.0),
                    elevation_deg,
                });
            }
            (None, None) => {}
            _ => return Err("give both \"azimuth_deg\" and \"elevation_deg\"".into()),
        }
        let (Some(latitude), Some(longitude), Some(date), Some(time)) =
            (self.latitude, self.longitude, &self.date, &self.time)
        else {
            return Err(
                "needs \"latitude\", \"longitude\", \"date\" and \"time\", or \"azimuth_deg\" \
                 and \"elevation_deg\""
                    .into(),
            );
        };
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            return Err("latitude is from -90 to 90 and longitude from -180 to 180".into());
        }
        if !(-14.0..=14.0).contains(&self.utc_offset) {
            return Err("utc_offset: must be from -14 to 14 hours".into());
        }
        let parts = |text: &str, by: char| -> Option<Vec<u32>> {
            text.split(by)
                .map(|part| part.trim().parse().ok())
                .collect()
        };
        let (year, month, day) = match parts(date, '-').as_deref() {
            Some(&[year, month, day])
                if (1..=12).contains(&month) && (1..=31).contains(&day) && year >= 1 =>
            {
                (year as i32, month, day)
            }
            _ => return Err(format!("date: \"{date}\" should be like 2026-06-21")),
        };
        let hours = match parts(time, ':').as_deref() {
            Some(&[hour, minute]) if hour < 24 && minute < 60 => {
                f64::from(hour) + f64::from(minute) / 60.0
            }
            Some(&[hour, minute, second]) if hour < 24 && minute < 60 && second < 60 => {
                f64::from(hour) + f64::from(minute) / 60.0 + f64::from(second) / 3600.0
            }
            _ => return Err(format!("time: \"{time}\" should be like 17:30")),
        };
        Ok(sun::position(
            latitude,
            longitude,
            year,
            month,
            day,
            hours - self.utc_offset,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ObjectType {
    /// A box. Needs `size` as [width, height, depth].
    Box,
    /// A ball. Needs `radius`.
    Sphere,
    /// A flat floor whose top is at `position`. Needs `size` as
    /// [width, depth].
    Floor,
    /// A wall standing on `position`, running along X when not turned.
    /// Needs `length` and `height`; `thickness` defaults to 0.1.
    Wall,
    /// A standing person. `height` defaults to 1.7.
    Figure,
    /// A glTF or USD model. Needs `file`, a path relative to the project file.
    Model,
}

/// Something on a set. `position` is where it rests: the middle of its
/// underside (for a model, its own origin).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Object {
    /// A name unique within the set, used by shots to refer to it.
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ObjectType,
    #[serde(default)]
    pub position: [f32; 3],
    /// Turn about the X, Y and Z axes. Turning about Y by a positive angle
    /// turns something facing +Z towards +X.
    #[serde(default)]
    pub rotation_deg: [f32; 3],
    /// [width, height, depth] for a box; [width, depth] for a floor.
    #[serde(default)]
    pub size: Option<Vec<f32>>,
    #[serde(default)]
    pub radius: Option<f32>,
    /// Height of a wall or a figure.
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub length: Option<f32>,
    #[serde(default)]
    pub thickness: Option<f32>,
    /// Path of a model, relative to the project file.
    #[serde(default)]
    pub file: Option<String>,
    /// Enlarges or shrinks a model.
    #[serde(default)]
    pub scale: Option<f32>,
    /// Linear red, green and blue from 0 to 1. Not used by models.
    #[serde(default)]
    pub color: Option<[f32; 3]>,
    /// 0 is mirror-smooth and 1 is fully matte.
    #[serde(default)]
    pub roughness: Option<f32>,
    /// Light the surface gives off itself.
    #[serde(default)]
    pub glow: Option<[f32; 3]>,
    /// How a figure holds itself: standing unless said.
    #[serde(default)]
    pub pose: Option<crate::figure::PoseName>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LightType {
    /// Parallel rays, as from the sun. Strength in `lux`.
    Sun,
    /// Shines all around. Strength in `candela` or `lumens`.
    Point,
    /// A cone of light. Strength in `candela` or `lumens`.
    Spot,
}

/// A light. It shines from `position` towards `aim`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightSpec {
    pub id: String,
    /// What kind of light it is. Needed unless a `fixture` says.
    #[serde(rename = "type", default)]
    pub kind: Option<LightType>,
    /// A lamp from `corrode fixtures`, such as `fresnel-1k`: it gives the
    /// type, the output, the spread and the colour, each of which the
    /// light's own fields can change.
    #[serde(default)]
    pub fixture: Option<String>,
    /// How far up the lamp is turned, from 0 to 1. Defaults to 1.
    #[serde(default)]
    pub dim: Option<f32>,
    /// Where the light is. For a sun only the direction to `aim` matters.
    pub position: [f32; 3],
    /// The point the light is aimed at. Not needed for a point light.
    #[serde(default)]
    pub aim: [f32; 3],
    /// Illuminance of a sun on a surface facing it.
    #[serde(default)]
    pub lux: Option<f32>,
    /// Luminous intensity of a point or spot light.
    #[serde(default)]
    pub candela: Option<f32>,
    /// Total light output of a point or spot light, as on a lamp's box.
    #[serde(default)]
    pub lumens: Option<f32>,
    /// Colour temperature: 3200 for tungsten, 5600 for daylight.
    #[serde(default)]
    pub kelvin: Option<f32>,
    /// Linear red, green and blue, instead of `kelvin`.
    #[serde(default)]
    pub color: Option<[f32; 3]>,
    /// Full width of a spot light's cone.
    #[serde(default)]
    pub cone_deg: Option<f32>,
    /// For a point or spot light: an IES file from the lamp's maker, a
    /// path relative to the project file. The light then shines towards
    /// `aim` (straight down if there is none) with the spread the file
    /// gives, and as strongly, unless `candela` gives its peak or
    /// `lumens` its whole output. The spread is taken as the same all the
    /// way round the axis.
    #[serde(default)]
    pub ies: Option<String>,
}

/// Something to work from: a storyboard panel, a photograph, a frame of
/// another film. Corrode does not read meaning into it; `compare` puts it
/// next to the rendered shot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    /// A PNG or JPEG picture or a film file. A path that does not start
    /// at the root is taken from the folder the project file is in.
    pub file: String,
    #[serde(default)]
    pub notes: String,
    /// For a film file: the moment that matters, in seconds from its
    /// start.
    #[serde(default)]
    pub time_s: Option<f64>,
}

impl Reference {
    fn problems(references: &[Self]) -> Vec<String> {
        let mut problems = Vec::new();
        for (index, reference) in references.iter().enumerate() {
            if reference.file.trim().is_empty() {
                problems.push(format!(
                    "references[{index}].file: give the path of a picture or film"
                ));
            }
            if reference
                .time_s
                .is_some_and(|time| !(time >= 0.0 && time.is_finite()))
            {
                problems.push(format!(
                    "references[{index}].time_s: must be 0 or more seconds"
                ));
            }
        }
        problems
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    pub name: String,
    #[serde(default)]
    pub scenes: Vec<SceneEntry>,
}

/// A scene of the script: shots filmed on one set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneEntry {
    pub name: String,
    /// The name of one of the project's sets.
    pub set: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub shots: Vec<Shot>,
    /// Pictures and films to work from.
    #[serde(default)]
    pub references: Vec<Reference>,
    /// The two objects the scene's line of action runs between, as
    /// `["MARA", "JOE"]`: the line cameras should stay to one side of.
    /// Left out, it is taken from the scene's first shot of two people.
    #[serde(default)]
    pub line: Option<[String; 2]>,
}

/// How much of the subject the picture takes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Size {
    /// The subject is small in its surroundings: a sixth of the height.
    ExtremeWide,
    /// The whole subject with room around: two fifths of the height.
    Wide,
    /// Head to toe.
    Full,
    /// From mid-thigh up.
    Cowboy,
    /// From the waist up.
    Medium,
    /// From the chest up.
    MediumCloseUp,
    /// From the shoulders up.
    CloseUp,
    /// Eyes to mouth.
    ExtremeCloseUp,
    /// A detail: the whole of a small object, close.
    Insert,
}

impl Size {
    pub const ALL: [Self; 9] = [
        Self::ExtremeWide,
        Self::Wide,
        Self::Full,
        Self::Cowboy,
        Self::Medium,
        Self::MediumCloseUp,
        Self::CloseUp,
        Self::ExtremeCloseUp,
        Self::Insert,
    ];

    /// The name used in project files.
    pub fn name(self) -> &'static str {
        match self {
            Self::ExtremeWide => "extreme-wide",
            Self::Wide => "wide",
            Self::Full => "full",
            Self::Cowboy => "cowboy",
            Self::Medium => "medium",
            Self::MediumCloseUp => "medium-close-up",
            Self::CloseUp => "close-up",
            Self::ExtremeCloseUp => "extreme-close-up",
            Self::Insert => "insert",
        }
    }
}

/// Whether the camera looks up, down or level at the subject.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Angle {
    /// Level with what it frames.
    #[default]
    EyeLevel,
    /// From above, looking down 25 degrees.
    High,
    /// From below, looking up 25 degrees.
    Low,
    /// From almost straight above.
    Overhead,
}

/// A camera height named after part of the subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum HeightName {
    Eye,
    Shoulder,
    Hip,
    /// Just above the floor the subject stands on.
    Ground,
}

/// How high the camera is: a named height, or metres above the floor the
/// subject stands on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Height {
    Named(HeightName),
    Metres(f32),
}

/// Which side of the subject the camera is on. Left and right are the
/// subject's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    #[default]
    Front,
    ThreeQuarterLeft,
    ThreeQuarterRight,
    ProfileLeft,
    ProfileRight,
    ThreeQuarterBackLeft,
    ThreeQuarterBackRight,
    Back,
}

impl Side {
    /// How far round the subject the camera stands, in degrees, from
    /// straight in front towards the subject's left.
    pub fn degrees(self) -> f32 {
        match self {
            Self::Front => 0.0,
            Self::ThreeQuarterLeft => 45.0,
            Self::ThreeQuarterRight => -45.0,
            Self::ProfileLeft => 90.0,
            Self::ProfileRight => -90.0,
            Self::ThreeQuarterBackLeft => 135.0,
            Self::ThreeQuarterBackRight => -135.0,
            Self::Back => 180.0,
        }
    }
}

/// Where across the picture the subject sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Thirds {
    /// On the left third line.
    Left,
    #[default]
    Center,
    /// On the right third line.
    Right,
}

/// What the lens is focused on: an object by name, or a distance in metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FocusSpec {
    On(String),
    Metres(f64),
}

/// A camera placed by hand rather than by the shot grammar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacedCamera {
    pub position: Animated<[f32; 3]>,
    /// The point the camera looks at. Leave out to look at the subject.
    #[serde(default)]
    pub look_at: Option<Animated<[f32; 3]>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MoveType {
    /// Travel towards the subject by `distance_m`.
    PushIn,
    /// Travel away from the subject by `distance_m`.
    PullOut,
    /// Travel sideways by `distance_m`.
    TruckLeft,
    TruckRight,
    /// Rise or sink by `distance_m`.
    PedestalUp,
    PedestalDown,
    /// Turn on the spot by `angle_deg`.
    PanLeft,
    PanRight,
    TiltUp,
    TiltDown,
    /// Circle the subject by `angle_deg`, keeping it framed.
    ArcLeft,
    ArcRight,
    /// Rise or sink by `distance_m` on an arm, tilting to keep the
    /// subject where it was in the picture.
    CraneUp,
    CraneDown,
    /// Travel with the subject as it moves, keeping the same distance
    /// and side. Takes no amount.
    Follow,
    /// Leave the camera where it is and shift focus to the object named
    /// by `to`. Takes no amount.
    RackFocus,
}

impl MoveType {
    /// Whether the move has no amount to give.
    pub fn is_unmeasured(self) -> bool {
        matches!(self, Self::Follow | Self::RackFocus)
    }

    /// Whether the move is measured as an angle rather than a distance.
    pub fn turns(self) -> bool {
        matches!(
            self,
            Self::PanLeft
                | Self::PanRight
                | Self::TiltUp
                | Self::TiltDown
                | Self::ArcLeft
                | Self::ArcRight
        )
    }
}

/// A camera move. The framing asked for is where the move starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Move {
    #[serde(rename = "type")]
    pub kind: MoveType,
    #[serde(default)]
    pub distance_m: Option<f32>,
    #[serde(default)]
    pub angle_deg: Option<f32>,
    /// For a rack focus: the object to bring into focus.
    #[serde(default)]
    pub to: Option<String>,
    /// Seconds into the shot at which the move begins.
    #[serde(default)]
    pub start_s: f64,
    /// How long the move takes. Defaults to the rest of the shot.
    #[serde(default)]
    pub duration_s: Option<f64>,
    #[serde(default = "smooth")]
    pub ease: Ease,
}

fn smooth() -> Ease {
    Ease::Smooth
}

/// Where an object of the set is during this shot, if not where the set
/// puts it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// The object's name.
    pub object: String,
    #[serde(default)]
    pub position: Option<Animated<[f32; 3]>>,
    #[serde(default)]
    pub rotation_deg: Option<Animated<[f32; 3]>>,
    /// A way along the ground to travel at a speed, instead of
    /// `position`. The object turns to face the way it goes, and a figure
    /// walks or runs in step with the ground.
    #[serde(default)]
    pub path: Option<PathSpec>,
    /// How a figure holds itself during this shot.
    #[serde(default)]
    pub pose: Option<crate::figure::PoseName>,
}

/// A way to travel: from point to point at a speed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathSpec {
    /// The places to pass through, in order: two or more.
    pub points: Vec<[f32; 3]>,
    /// Metres a second once up to speed. A walk is about 1.4, a run 4.
    pub speed: f32,
    /// Seconds into the shot at which to set off.
    #[serde(default)]
    pub start_s: f64,
    /// Seconds taken to get up to speed, and to stop at the end.
    #[serde(default = "default_ease_s")]
    pub ease_s: f64,
}

fn default_ease_s() -> f64 {
    0.5
}

/// Where something on a path is at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathPoint {
    pub position: [f32; 3],
    /// The way it is heading: degrees about Y, 0 facing +Z.
    pub heading_deg: f32,
    /// Metres covered so far.
    pub travelled: f32,
    /// Whether it is on its way, rather than waiting or arrived.
    pub moving: bool,
}

impl PathSpec {
    /// Length of the whole way, in metres.
    pub fn length(&self) -> f32 {
        self.points
            .windows(2)
            .map(|pair| Vec3::from(pair[0]).distance(Vec3::from(pair[1])))
            .sum()
    }

    /// Seconds spent speeding up, which is also those spent slowing.
    fn ramp_s(&self) -> f64 {
        // On a short way there is no time to reach full speed for long.
        self.ease_s
            .min(f64::from(self.length()) / f64::from(self.speed))
    }

    /// Seconds the journey takes, start to stop.
    pub fn duration_s(&self) -> f64 {
        f64::from(self.length()) / f64::from(self.speed) + self.ramp_s()
    }

    /// The point a distance along the way.
    fn along(&self, distance: f32) -> Vec3 {
        let mut left = distance.max(0.0);
        for pair in self.points.windows(2) {
            let (from, to) = (Vec3::from(pair[0]), Vec3::from(pair[1]));
            let length = from.distance(to);
            if left <= length && length > 0.0 {
                return from.lerp(to, left / length);
            }
            left -= length;
        }
        Vec3::from(*self.points.last().expect("paths have points"))
    }

    /// Where something travelling the path is, so many seconds into the
    /// shot.
    pub fn at(&self, seconds: f64) -> PathPoint {
        let (length, speed) = (f64::from(self.length()), f64::from(self.speed));
        let (ramp, total) = (self.ramp_s(), self.duration_s());
        let time = (seconds - self.start_s).clamp(0.0, total);
        let travelled = if ramp <= 0.0 {
            speed * time
        } else if time < ramp {
            speed * time * time / (2.0 * ramp)
        } else if time <= total - ramp {
            speed * (time - ramp * 0.5)
        } else {
            length - speed * (total - time).powi(2) / (2.0 * ramp)
        }
        .clamp(0.0, length) as f32;
        // The heading is taken a little behind to a little ahead, which
        // turns corners smoothly.
        let reach = 0.2_f32.min(length as f32 * 0.5);
        let middle = travelled.clamp(reach, length as f32 - reach);
        let way = self.along(middle + reach) - self.along(middle - reach);
        PathPoint {
            position: self.along(travelled).to_array(),
            heading_deg: way.x.atan2(way.z).to_degrees(),
            travelled,
            moving: seconds > self.start_s && seconds < self.start_s + total,
        }
    }

    fn problem(&self) -> Option<String> {
        if self.points.len() < 2 {
            return Some("needs two or more \"points\"".into());
        }
        if self.points.iter().flatten().any(|value| !value.is_finite()) {
            return Some("\"points\" must be numbers".into());
        }
        if self.length() < 1e-3 {
            return Some("its \"points\" are all in one place".into());
        }
        if !(self.speed > 0.0 && self.speed.is_finite()) {
            return Some("\"speed\" must be greater than 0, in metres a second".into());
        }
        if !(self.start_s >= 0.0 && self.ease_s >= 0.0) {
            return Some("\"start_s\" and \"ease_s\" must not be negative".into());
        }
        None
    }
}

/// One shot. Describe it in film terms (`subject`, `size`, `angle` and so
/// on) and the camera is worked out, or place the camera with `camera`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    /// A name unique within the project, such as `12B`.
    pub id: String,
    #[serde(default)]
    pub notes: String,
    /// Length in frames. Give this or `seconds`; the default is 2 seconds.
    #[serde(default)]
    pub frames: Option<u32>,
    #[serde(default)]
    pub seconds: Option<f64>,

    /// The object the shot is of.
    #[serde(default)]
    pub subject: Option<String>,
    /// A second subject, making a two-shot of both.
    #[serde(default)]
    pub with: Option<String>,
    /// For an over-the-shoulder shot: whose shoulder the camera looks past.
    #[serde(default)]
    pub foreground: Option<String>,
    /// For a point-of-view shot: whose eyes the camera looks through.
    #[serde(default)]
    pub from: Option<String>,

    #[serde(default)]
    pub size: Option<Size>,
    #[serde(default)]
    pub angle: Angle,
    /// Camera height. Replaces the height that `angle` would give.
    #[serde(default)]
    pub height: Option<Height>,
    #[serde(default)]
    pub side: Side,
    #[serde(default)]
    pub thirds: Thirds,
    /// Space above the subject as a fraction of the picture's height.
    #[serde(default)]
    pub headroom: Option<f32>,
    /// Roll of the camera. Positive rolls it clockwise, seen from behind.
    #[serde(default)]
    pub dutch_deg: f32,

    /// Focal length in millimetres.
    #[serde(default)]
    pub lens_mm: Option<f64>,
    #[serde(default)]
    pub t_stop: Option<f64>,
    #[serde(default)]
    pub iso: Option<f64>,
    /// What is in focus. Defaults to the subject.
    #[serde(default)]
    pub focus: Option<FocusSpec>,

    #[serde(default)]
    pub camera: Option<PlacedCamera>,
    #[serde(default, rename = "move")]
    pub camera_move: Option<Move>,
    /// What the camera is mounted on. The shot is then checked against
    /// what that can do, and a handheld camera is given its unsteadiness.
    #[serde(default)]
    pub rig: Option<crate::rig::RigSpec>,
    #[serde(default)]
    pub action: Vec<Action>,
    /// Pictures and films to work from.
    #[serde(default)]
    pub references: Vec<Reference>,
}

/// A shot together with where it sits in the project.
#[derive(Clone, Copy, Debug)]
pub struct ShotRef<'a> {
    pub sequence: &'a Sequence,
    pub scene: &'a SceneEntry,
    pub shot: &'a Shot,
    /// Where in the file the shot is, for error messages.
    pub path: [usize; 3],
    /// Frames of the whole film before this shot.
    pub start_frame: u64,
    /// Length in frames.
    pub frames: u32,
}

impl ShotRef<'_> {
    /// Where the shot is in the project file, with its name.
    pub fn location(&self) -> String {
        let [sequence, scene, shot] = self.path;
        format!(
            "sequences[{sequence}].scenes[{scene}].shots[{shot}] (shot \"{}\")",
            self.shot.id
        )
    }
}

impl Project {
    /// Read a project from JSON text and check that it hangs together.
    pub fn from_json(text: &str) -> Result<Self, Vec<String>> {
        let project: Self = serde_json::from_str(text).map_err(|error| vec![error.to_string()])?;
        let problems = project.problems();
        if problems.is_empty() {
            Ok(project)
        } else {
            Err(problems)
        }
    }

    /// Read and check a project file.
    pub fn load(path: &Path) -> Result<Self, Vec<String>> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| vec![format!("could not read {}: {error}", path.display())])?;
        Self::from_json(&text)
    }

    /// The JSON Schema of the project format.
    pub fn schema() -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(Project)).expect("schemas serialise")
    }

    pub fn frame_rate(&self) -> FrameRate {
        self.frame_rate.parse().unwrap_or(FrameRate::FPS_24)
    }

    /// How long a shot runs, in frames.
    pub fn shot_frames(&self, shot: &Shot) -> u32 {
        match (shot.frames, shot.seconds) {
            (Some(frames), _) => frames,
            (None, seconds) => {
                let frames = seconds.unwrap_or(2.0) * self.frame_rate().as_f64();
                (frames.round() as u32).max(1)
            }
        }
    }

    /// Every shot in the order it plays.
    pub fn shots(&self) -> Vec<ShotRef<'_>> {
        let mut shots = Vec::new();
        let mut start_frame = 0;
        for (s, sequence) in self.sequences.iter().enumerate() {
            for (c, scene) in sequence.scenes.iter().enumerate() {
                for (h, shot) in scene.shots.iter().enumerate() {
                    let frames = self.shot_frames(shot);
                    shots.push(ShotRef {
                        sequence,
                        scene,
                        shot,
                        path: [s, c, h],
                        start_frame,
                        frames,
                    });
                    start_frame += u64::from(frames);
                }
            }
        }
        shots
    }

    /// Find a shot by its name.
    pub fn shot(&self, id: &str) -> Result<ShotRef<'_>, String> {
        let shots = self.shots();
        shots
            .iter()
            .find(|shot| shot.shot.id == id)
            .copied()
            .ok_or_else(|| {
                let names: Vec<&str> = shots.iter().map(|shot| shot.shot.id.as_str()).collect();
                if names.is_empty() {
                    format!("there is no shot \"{id}\": the project has no shots")
                } else {
                    format!("there is no shot \"{id}\". Shots: {}.", names.join(", "))
                }
            })
    }

    /// The timecode of a frame of the film, counted from `start_timecode`.
    pub fn timecode(&self, frame: u64) -> String {
        let rate = self.frame_rate();
        let start = rate.frame_of_timecode(&self.start_timecode).unwrap_or(0);
        rate.timecode(start + frame, self.start_timecode.contains(';'))
            .to_string()
    }

    /// Everything wrong with the project that can be seen without building
    /// its sets. Each entry says where the problem is and how to fix it.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.corrode != FORMAT_VERSION {
            problems.push(format!(
                "corrode: this build reads format version {FORMAT_VERSION}, not {}",
                self.corrode
            ));
        }
        match self.frame_rate.parse::<FrameRate>() {
            Ok(rate) => {
                if let Err(error) = rate.frame_of_timecode(&self.start_timecode) {
                    problems.push(format!("start_timecode: {error}"));
                }
            }
            Err(error) => problems.push(format!("frame_rate: {error}")),
        }
        if self.picture.width == 0 || self.picture.height == 0 {
            problems.push("picture: width and height must be at least 1".into());
        }
        if let Err(error) = filmbacks::parse(&self.camera.filmback) {
            problems.push(format!("camera.filmback: {error}"));
        }
        let positive = |problems: &mut Vec<String>, place: &str, value: Option<f64>| {
            if value.is_some_and(|value| !(value > 0.0 && value.is_finite())) {
                problems.push(format!("{place}: must be greater than 0"));
            }
        };
        positive(&mut problems, "camera.lens_mm", Some(self.camera.lens_mm));
        positive(&mut problems, "camera.t_stop", self.camera.t_stop);
        positive(&mut problems, "camera.iso", self.camera.iso);
        if !(self.camera.shutter_angle > 0.0 && self.camera.shutter_angle <= 360.0) {
            problems.push("camera.shutter_angle: must be greater than 0 and at most 360".into());
        }

        if !(1.0..=2.0).contains(&self.camera.squeeze) {
            problems.push(
                "camera.squeeze: must be from 1 (spherical) to 2; anamorphic lenses are 1.3, \
                 1.5, 1.8 or 2"
                    .into(),
            );
        }

        for (name, set) in &self.sets {
            let mut seen = HashSet::new();
            for (index, object) in set.objects.iter().enumerate() {
                let place = format!("sets.{name}.objects[{index}] (\"{}\")", object.id);
                if !seen.insert(object.id.as_str()) {
                    problems.push(format!(
                        "{place}: another object in this set has the same id"
                    ));
                }
                if let Some(problem) = object.problem() {
                    problems.push(format!("{place}: {problem}"));
                }
            }
            let mut seen = HashSet::new();
            for (index, light) in set.lights.iter().enumerate() {
                let place = format!("sets.{name}.lights[{index}] (\"{}\")", light.id);
                if !seen.insert(light.id.as_str()) {
                    problems.push(format!(
                        "{place}: another light in this set has the same id"
                    ));
                }
                if let Some(problem) = light.problem() {
                    problems.push(format!("{place}: {problem}"));
                }
            }
            if let Some(hdri) = &set.surroundings.hdri {
                for problem in hdri.problems() {
                    problems.push(format!("sets.{name}.surroundings.hdri.{problem}"));
                }
            }
            if let Some(sun) = &set.surroundings.sun {
                let place = format!("sets.{name}.surroundings.sun");
                if let Err(problem) = sun.position() {
                    problems.push(format!("{place}: {problem}"));
                }
                if set.lights.iter().any(|light| light.id == "sun") {
                    problems.push(format!(
                        "{place}: the set already has a light called \"sun\"; rename that one"
                    ));
                }
                if self.camera.iso.is_none() || self.camera.t_stop.is_none() {
                    problems.push(format!(
                        "{place}: daylight is in real units, so \"camera\" needs an \"iso\" and a \
                         \"t_stop\" to expose for it"
                    ));
                }
            }
        }

        if let Some(look) = &self.look {
            if let Some(name) = &look.encoding
                && Encoding::from_name(name).is_none()
            {
                let names: Vec<&str> = Encoding::ALL.iter().map(|known| known.name()).collect();
                problems.push(format!(
                    "look.encoding: \"{name}\" is not one of {}",
                    names.join(", ")
                ));
            }
            if look.lut.as_deref().is_some_and(|lut| lut.trim().is_empty()) {
                problems.push("look.lut: needs the name of a .cube file".into());
            }
        }
        problems.extend(Reference::problems(&self.references));
        for (s, sequence) in self.sequences.iter().enumerate() {
            for (c, scene) in sequence.scenes.iter().enumerate() {
                for problem in Reference::problems(&scene.references) {
                    problems.push(format!("sequences[{s}].scenes[{c}]: {problem}"));
                }
                if let Some([one, other]) = &scene.line {
                    let place = format!("sequences[{s}].scenes[{c}].line");
                    let on_set = |id: &String| {
                        self.sets
                            .get(&scene.set)
                            .is_some_and(|set| set.objects.iter().any(|object| &object.id == id))
                    };
                    for id in [one, other] {
                        if !on_set(id) {
                            problems.push(format!(
                                "{place}: there is no object \"{id}\" on set \"{}\"",
                                scene.set
                            ));
                        }
                    }
                    if one == other {
                        problems.push(format!("{place}: needs two different objects"));
                    }
                }
            }
        }

        let mut seen = HashSet::new();
        for entry in self.shots() {
            let place = entry.location();
            let shot = entry.shot;
            if !seen.insert(shot.id.as_str()) {
                problems.push(format!("{place}: another shot has the same id"));
            }
            let Some(set) = self.sets.get(&entry.scene.set) else {
                let names: Vec<&str> = self.sets.keys().map(String::as_str).collect();
                problems.push(format!(
                    "{place}: its scene is on set \"{}\", which does not exist. Sets: {}.",
                    entry.scene.set,
                    names.join(", ")
                ));
                continue;
            };
            for problem in Reference::problems(&shot.references) {
                problems.push(format!("{place}: {problem}"));
            }
            for problem in shot.problems(set) {
                problems.push(format!("{place}: {problem}"));
            }
            if shot.iso.or(self.camera.iso).is_some()
                && shot.t_stop.or(self.camera.t_stop).is_none()
            {
                problems.push(format!(
                    "{place}: an ISO sets exposure from the camera, which also needs \"t_stop\", on the shot or in the project's \"camera\""
                ));
            }
        }
        problems
    }
}

impl Object {
    fn problem(&self) -> Option<String> {
        let good = |value: Option<f32>| value.is_some_and(|value| value > 0.0 && value.is_finite());
        let sized = |count: usize| {
            self.size
                .as_ref()
                .is_some_and(|size| size.len() == count && size.iter().all(|&v| good(Some(v))))
        };
        let missing = match self.kind {
            ObjectType::Box if !sized(3) => {
                "a box needs \"size\": [width, height, depth], each greater than 0"
            }
            ObjectType::Floor if !sized(2) => {
                "a floor needs \"size\": [width, depth], each greater than 0"
            }
            ObjectType::Sphere if !good(self.radius) => "a sphere needs \"radius\", greater than 0",
            ObjectType::Wall if !(good(self.length) && good(self.height)) => {
                "a wall needs \"length\" and \"height\", each greater than 0"
            }
            ObjectType::Wall if self.thickness.is_some() && !good(self.thickness) => {
                "\"thickness\" must be greater than 0"
            }
            ObjectType::Figure if self.height.is_some() && !good(self.height) => {
                "\"height\" must be greater than 0"
            }
            ObjectType::Model if self.file.is_none() => {
                "a model needs \"file\", the path of a glTF or USD file"
            }
            ObjectType::Model if self.scale.is_some() && !good(self.scale) => {
                "\"scale\" must be greater than 0"
            }
            _ if self.pose.is_some() && self.kind != ObjectType::Figure => {
                "only a figure has a \"pose\""
            }
            _ => return None,
        };
        Some(missing.into())
    }
}

impl LightSpec {
    /// The light with everything its fixture gives filled in, and its
    /// kind settled.
    pub fn filled(&self) -> Result<Self, String> {
        let mut light = self.clone();
        if let Some(name) = &self.fixture {
            let fixture = crate::fixtures::find(name)?;
            light.kind.get_or_insert(fixture.kind);
            if light.kind == Some(LightType::Sun) {
                return Err(format!(
                    "a sun cannot be the fixture \"{name}\"; leave out \"type\""
                ));
            }
            if light.candela.is_none() && light.lumens.is_none() && light.ies.is_none() {
                light.lumens = Some(fixture.lumens);
            }
            if light.kelvin.is_none() && light.color.is_none() {
                light.kelvin = Some(fixture.kelvin);
            }
            if light.kind == Some(LightType::Spot)
                && light.cone_deg.is_none()
                && light.ies.is_none()
            {
                light.cone_deg = fixture.cone_deg;
            }
        }
        if light.kind.is_none() {
            return Err("needs a \"type\" (sun, point or spot) or a \"fixture\"".into());
        }
        Ok(light)
    }

    /// What kind of light it is, once its fixture has had its say.
    pub fn kind(&self) -> LightType {
        self.kind
            .or_else(|| {
                let fixture = crate::fixtures::find(self.fixture.as_deref()?).ok()?;
                Some(fixture.kind)
            })
            .unwrap_or(LightType::Point)
    }

    fn problem(&self) -> Option<String> {
        if self.dim.is_some_and(|dim| !(0.0..=1.0).contains(&dim)) {
            return Some("\"dim\" must be from 0 to 1".into());
        }
        match self.filled() {
            Ok(filled) => filled.problem_once_filled(),
            Err(problem) => Some(problem),
        }
    }

    fn problem_once_filled(&self) -> Option<String> {
        let given =
            |value: Option<f32>| value.is_some_and(|value| value >= 0.0 && value.is_finite());
        let message = match self.kind() {
            LightType::Sun if !given(self.lux) => {
                "a sun needs \"lux\" (about 100000 for direct sunlight)"
            }
            LightType::Sun if self.position == self.aim => {
                "a sun needs \"position\" and \"aim\" to differ, to give its direction"
            }
            LightType::Sun if self.ies.is_some() => {
                "a sun cannot take an \"ies\" file; make it a point or spot light"
            }
            _ if self
                .ies
                .as_deref()
                .is_some_and(|file| file.trim().is_empty()) =>
            {
                "\"ies\" is empty"
            }
            LightType::Point | LightType::Spot
                if self.ies.is_some()
                    && (self
                        .candela
                        .is_some_and(|value| !(value > 0.0 && value.is_finite()))
                        || self
                            .lumens
                            .is_some_and(|value| !(value > 0.0 && value.is_finite()))) =>
            {
                "\"candela\" or \"lumens\" with an \"ies\" file must be greater than 0"
            }
            LightType::Spot if self.ies.is_some() && self.cone_deg.is_some() => {
                "give \"ies\" or \"cone_deg\", not both: the file gives the spread"
            }
            LightType::Point | LightType::Spot
                if self.ies.is_none() && !(given(self.candela) || given(self.lumens)) =>
            {
                "needs \"candela\" or \"lumens\" (a 60 W household bulb gives about 800 lumens)"
            }
            LightType::Spot if self.ies.is_none() && self.position == self.aim => {
                "a spot needs \"position\" and \"aim\" to differ, to give its direction"
            }
            LightType::Spot
                if self
                    .cone_deg
                    .is_some_and(|cone| !(cone > 0.0 && cone < 180.0)) =>
            {
                "\"cone_deg\" must be greater than 0 and less than 180"
            }
            _ if self.kelvin.is_some() && self.color.is_some() => {
                "give \"kelvin\" or \"color\", not both"
            }
            _ if self
                .kelvin
                .is_some_and(|kelvin| !(1000.0..=40_000.0).contains(&kelvin)) =>
            {
                "\"kelvin\" must be from 1000 to 40000"
            }
            _ => return None,
        };
        Some(message.into())
    }
}

impl Shot {
    /// Whether the shot is still to be blocked: it names neither a subject
    /// nor a camera, so there is nothing to film yet.
    pub fn is_stub(&self) -> bool {
        self.subject.is_none() && self.camera.is_none()
    }

    /// The object a named field refers to, or what is wrong.
    fn problems(&self, set: &Set) -> Vec<String> {
        let mut problems = Vec::new();
        let names = || {
            let names: Vec<&str> = set
                .objects
                .iter()
                .map(|object| object.id.as_str())
                .collect();
            names.join(", ")
        };
        let known = |problems: &mut Vec<String>, field: &str, id: &Option<String>| {
            if let Some(id) = id
                && !set.objects.iter().any(|object| &object.id == id)
            {
                problems.push(format!(
                    "{field}: there is no object \"{id}\" on this set. Objects: {}.",
                    names()
                ));
            }
        };
        known(&mut problems, "subject", &self.subject);
        known(&mut problems, "with", &self.with);
        known(&mut problems, "foreground", &self.foreground);
        known(&mut problems, "from", &self.from);
        if let Some(FocusSpec::On(id)) = &self.focus {
            known(&mut problems, "focus", &Some(id.clone()));
        }
        for (index, action) in self.action.iter().enumerate() {
            known(
                &mut problems,
                &format!("action[{index}].object"),
                &Some(action.object.clone()),
            );
            let keys = [
                (
                    "position",
                    action.position.as_ref().and_then(Animated::problem),
                ),
                (
                    "rotation_deg",
                    action.rotation_deg.as_ref().and_then(Animated::problem),
                ),
            ];
            for (field, problem) in keys {
                if let Some(problem) = problem {
                    problems.push(format!("action[{index}].{field}: {problem}"));
                }
            }
            if let Some(path) = &action.path {
                if let Some(problem) = path.problem() {
                    problems.push(format!("action[{index}].path: {problem}"));
                }
                if action.position.is_some() {
                    problems.push(format!(
                        "action[{index}]: give \"path\" or \"position\", not both"
                    ));
                }
            }
            let is_figure = set
                .objects
                .iter()
                .any(|object| object.id == action.object && object.kind == ObjectType::Figure);
            if action.pose.is_some() && !is_figure {
                problems.push(format!(
                    "action[{index}].pose: \"{}\" is not a figure, and only figures have poses",
                    action.object
                ));
            }
        }

        // A shot with neither a subject nor a camera is a stub still to be
        // blocked, as shot lists make. It can be kept in a project, and
        // says what it lacks when it is asked for.
        if self.subject.is_none() && self.camera.is_some() {
            for (field, given) in [
                ("with", self.with.is_some()),
                ("foreground", self.foreground.is_some()),
                ("from", self.from.is_some()),
                ("size", self.size.is_some()),
            ] {
                if given {
                    problems.push(format!("{field}: needs a \"subject\" as well"));
                }
            }
            if self
                .camera
                .as_ref()
                .is_some_and(|camera| camera.look_at.is_none())
            {
                problems.push("camera: needs \"look_at\", or the shot needs a \"subject\"".into());
            }
        }
        let relations = [
            self.with.is_some(),
            self.foreground.is_some(),
            self.from.is_some(),
            self.camera.is_some(),
        ];
        if relations.iter().filter(|given| **given).count() > 1 {
            problems
                .push("use only one of \"with\", \"foreground\", \"from\" and \"camera\"".into());
        }
        for (field, other) in [
            ("with", &self.with),
            ("foreground", &self.foreground),
            ("from", &self.from),
        ] {
            if other.is_some() && other == &self.subject {
                problems.push(format!(
                    "{field}: must be a different object from the subject"
                ));
            }
        }
        if self.from.is_some() && self.size.is_some() {
            problems.push(
                "size: a point-of-view shot is taken from where the person stands, so its size cannot be chosen; leave \"size\" out and change \"lens_mm\"".into(),
            );
        }
        if self.camera.is_some() && self.size.is_some() {
            problems.push(
                "size: the camera is placed by hand, so its size cannot be chosen; leave \"size\" out".into(),
            );
        }
        if let Some(camera) = &self.camera {
            if let Some(problem) = camera.position.problem() {
                problems.push(format!("camera.position: {problem}"));
            }
            if let Some(problem) = camera.look_at.as_ref().and_then(Animated::problem) {
                problems.push(format!("camera.look_at: {problem}"));
            }
            if self.camera_move.is_some() {
                problems.push(
                    "move: a camera placed by hand moves by its keyframes; leave \"move\" out"
                        .into(),
                );
            }
        }

        if self.frames == Some(0) {
            problems.push("frames: must be at least 1".into());
        }
        if self.frames.is_some() && self.seconds.is_some() {
            problems.push("give \"frames\" or \"seconds\", not both".into());
        }
        let positive = |problems: &mut Vec<String>, field: &str, value: Option<f64>| {
            if value.is_some_and(|value| !(value > 0.0 && value.is_finite())) {
                problems.push(format!("{field}: must be greater than 0"));
            }
        };
        positive(&mut problems, "seconds", self.seconds);
        positive(&mut problems, "lens_mm", self.lens_mm);
        positive(&mut problems, "t_stop", self.t_stop);
        positive(&mut problems, "iso", self.iso);
        if let Some(FocusSpec::Metres(distance)) = self.focus {
            positive(&mut problems, "focus", Some(distance));
        }
        if self
            .headroom
            .is_some_and(|headroom| !(0.0..0.5).contains(&headroom))
        {
            problems.push("headroom: must be from 0 to 0.5 of the picture's height".into());
        }
        if let Some(camera_move) = &self.camera_move {
            let amount = if camera_move.kind.turns() {
                (
                    "angle_deg",
                    camera_move.angle_deg,
                    "distance_m",
                    camera_move.distance_m,
                )
            } else {
                (
                    "distance_m",
                    camera_move.distance_m,
                    "angle_deg",
                    camera_move.angle_deg,
                )
            };
            let (wanted, value, unwanted, other) = amount;
            // A stub may name its move before anyone has said how far it
            // goes, as shot lists do.
            let unsaid = value.is_none() && self.is_stub();
            let unmeasured = camera_move.kind.is_unmeasured();
            if unmeasured && value.is_some() {
                problems.push(format!("move: this kind of move does not use \"{wanted}\""));
            }
            if !unmeasured
                && !unsaid
                && !value.is_some_and(|value| value > 0.0 && value.is_finite())
            {
                problems.push(format!(
                    "move: this kind of move needs \"{wanted}\", greater than 0"
                ));
            }
            match (camera_move.kind, &camera_move.to) {
                (MoveType::RackFocus, None) if !self.is_stub() => problems
                    .push("move: a rack focus needs \"to\", the object to bring into focus".into()),
                (MoveType::RackFocus, Some(_)) => known(&mut problems, "move.to", &camera_move.to),
                (_, Some(_)) => {
                    problems.push("move: only a rack focus uses \"to\"".into());
                }
                _ => {}
            }
            if camera_move.kind == MoveType::Follow && self.camera.is_some() {
                problems.push(
                    "move: a camera placed by hand does not follow; give \"camera.position\" \
                     keys instead, or describe the shot by its subject"
                        .into(),
                );
            }
            if other.is_some() {
                problems.push(format!(
                    "move: this kind of move does not use \"{unwanted}\""
                ));
            }
            if camera_move.start_s < 0.0 {
                problems.push("move.start_s: must not be negative".into());
            }
            positive(&mut problems, "move.duration_s", camera_move.duration_s);
        }
        if let Some(problem) = self.rig.as_ref().and_then(|rig| rig.problem()) {
            problems.push(format!("rig: {problem}"));
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_needs_a_type_or_a_fixture_that_is_known() {
        for (light, expected) in [
            (
                r#"{"id": "k", "position": [0, 3, 0]}"#,
                "needs a \"type\" (sun, point or spot) or a \"fixture\"",
            ),
            (
                r#"{"id": "k", "fixture": "arc", "position": [0, 3, 0]}"#,
                "there is no fixture \"arc\". Fixtures: fresnel-300",
            ),
            (
                r#"{"id": "k", "fixture": "hmi-575", "type": "sun", "position": [0, 3, 0]}"#,
                "a sun cannot be the fixture",
            ),
            (
                r#"{"id": "k", "fixture": "hmi-575", "position": [0, 3, 0], "dim": 1.5}"#,
                "\"dim\" must be from 0 to 1",
            ),
            // A fresnel aimed nowhere: its fixture makes it a spot.
            (
                r#"{"id": "k", "fixture": "hmi-575", "position": [0, 0, 0]}"#,
                "a spot needs \"position\" and \"aim\" to differ",
            ),
        ] {
            let text = format!(
                r#"{{"corrode": 1, "name": "t", "sets": {{"s": {{"lights": [{light}]}}}}}}"#
            );
            let problems = Project::from_json(&text).unwrap_err().join("\n");
            assert!(
                problems.contains(expected),
                "wanted {expected:?} in {problems}"
            );
        }
        let text = r#"{"corrode": 1, "name": "t", "sets": {"s": {"lights": [
            {"id": "k", "fixture": "led-panel-1x1", "position": [0, 3, 0]}]}}}"#;
        let project = Project::from_json(text).unwrap();
        let light = project.sets["s"].lights[0].filled().unwrap();
        assert_eq!(
            (light.kind, light.lumens, light.cone_deg),
            (Some(LightType::Spot), Some(4300.0), Some(110.0))
        );
    }
    use crate::solve::ShotCamera;
    use crate::stage::Stage;

    fn problems_of(change: impl Fn(&mut serde_json::Value)) -> Vec<String> {
        let mut value: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
        change(&mut value);
        Project::from_json(&value.to_string())
            .err()
            .unwrap_or_default()
    }

    #[test]
    fn the_example_is_sound_and_every_shot_can_be_filmed() {
        let project = Project::from_json(EXAMPLE).unwrap_or_else(|problems| panic!("{problems:?}"));
        let shots = project.shots();
        assert_eq!(shots.len(), 6);
        assert_eq!(shots[1].start_frame, 72);
        assert_eq!(shots.iter().map(|shot| shot.frames).sum::<u32>(), 372);
        assert_eq!(project.timecode(372), "01:00:15:12");
        for entry in &shots {
            let mut stage = Stage::build(&project.sets["diner"], Path::new(".")).unwrap();
            stage.pose(entry.shot, 0.0);
            let camera = ShotCamera::resolve(&project, entry.shot, &stage).unwrap();
            assert!(
                camera.problems.is_empty(),
                "{}: {:?}",
                entry.shot.id,
                camera.problems
            );
            assert!(stage.warnings.is_empty());
        }
    }

    #[test]
    fn the_schema_describes_the_format() {
        let schema = Project::schema();
        assert_eq!(schema["title"], "Project");
        assert!(schema["properties"]["sets"].is_object());
        let text = schema.to_string();
        for word in [
            "medium-close-up",
            "push-in",
            "three-quarter-left",
            "lens_mm",
            "kelvin",
        ] {
            assert!(text.contains(word), "{word}");
        }
    }

    #[test]
    fn writes_back_what_it_reads() {
        let project = Project::from_json(EXAMPLE).unwrap();
        let text = serde_json::to_string(&project).unwrap();
        assert_eq!(Project::from_json(&text).unwrap(), project);
    }

    #[test]
    fn unknown_fields_are_refused_by_name() {
        let problems =
            problems_of(|project| project["sets"]["diner"]["objects"][0]["colour"] = "red".into());
        assert!(
            problems[0].contains("unknown field `colour`"),
            "{problems:?}"
        );
        let problems = problems_of(|project| {
            project["sequences"][0]["scenes"][0]["shots"][1]["size"] = "medium-wide".into();
        });
        assert!(
            problems[0].contains("medium-wide") && problems[0].contains("cowboy"),
            "{problems:?}"
        );
    }

    #[test]
    fn problems_say_where_and_what_to_do() {
        type Change<'a> = &'a dyn Fn(&mut serde_json::Value);
        let cases: [(Change, &str); 9] = [
            (
                &|p| p["corrode"] = 2.into(),
                "corrode: this build reads format version 1",
            ),
            (
                &|p| p["frame_rate"] = "fast".into(),
                "frame_rate: \"fast\" is not a frame rate",
            ),
            (
                &|p| p["camera"]["filmback"] = "imaxx".into(),
                "camera.filmback: \"imaxx\" is not a known filmback",
            ),
            (
                &|p| p["sets"]["diner"]["objects"][3]["size"] = serde_json::json!([4, 1]),
                "sets.diner.objects[3] (\"counter\"): a box needs \"size\": [width, height, depth]",
            ),
            (
                &|p| p["sets"]["diner"]["lights"][2]["lux"] = serde_json::Value::Null,
                "sets.diner.lights[2] (\"window\"): a sun needs \"lux\"",
            ),
            (
                &|p| p["sequences"][0]["scenes"][0]["shots"][1]["subject"] = "MARIA".into(),
                "sequences[0].scenes[0].shots[1] (shot \"1B\"): subject: there is no object \"MARIA\" on this set. Objects: floor, back wall",
            ),
            (
                &|p| p["sequences"][0]["scenes"][0]["set"] = "bar".into(),
                "its scene is on set \"bar\", which does not exist. Sets: diner.",
            ),
            (
                &|p| {
                    p["sequences"][0]["scenes"][0]["shots"][4]["move"]["distance_m"] =
                        serde_json::Value::Null
                },
                "(shot \"1E\"): move: this kind of move needs \"distance_m\"",
            ),
            (
                &|p| p["camera"]["t_stop"] = serde_json::Value::Null,
                "(shot \"1A\"): an ISO sets exposure from the camera, which also needs \"t_stop\"",
            ),
        ];
        for (change, expected) in cases {
            let problems = problems_of(change);
            assert!(
                problems.iter().any(|problem| problem.contains(expected)),
                "wanted {expected:?} in {problems:?}"
            );
        }
        // Two shots with one name, and one that asks for too much at once.
        let problems = problems_of(|p| {
            let shots = &mut p["sequences"][0]["scenes"][0]["shots"];
            shots[1]["id"] = "1A".into();
            shots[2]["from"] = "JOE".into();
        });
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("another shot has the same id"))
        );
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("use only one of"))
        );
    }

    #[test]
    fn shot_lengths_and_timecode() {
        let mut project = Project::from_json(EXAMPLE).unwrap();
        project.frame_rate = "23.976".into();
        let shot = Shot {
            seconds: Some(10.0),
            ..Shot::default()
        };
        // 239.76 frames, to the nearest whole frame.
        assert_eq!(project.shot_frames(&shot), 240);
        assert_eq!(
            project.shot_frames(&Shot {
                frames: Some(7),
                ..Shot::default()
            }),
            7
        );
        assert_eq!(project.shot_frames(&Shot::default()), 48);
        project.frame_rate = "29.97".into();
        project.start_timecode = "00:59:00;02".into();
        assert_eq!(project.timecode(1798), "01:00:00;00");
        assert!(
            project
                .shot("9Z")
                .unwrap_err()
                .contains("Shots: 1A, 1B, 1C, 1D, 1E, 1F.")
        );
    }

    #[test]
    fn a_stub_may_be_kept_and_references_are_checked() {
        let mut value: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
        // What a shot list gives: a size and a move, but nobody to frame
        // and no distance.
        value["sequences"][0]["scenes"][0]["shots"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "9Z",
                "size": "close-up",
                "move": { "type": "push-in" },
                "references": [{ "file": "boards/9z.png", "notes": "panel 4" }],
            }));
        value["references"] = serde_json::json!([{ "file": "ref.mp4", "time_s": 12.5 }]);
        let project = Project::from_json(&value.to_string()).unwrap();
        let stub = project.shot("9Z").unwrap().shot;
        assert!(stub.is_stub());
        assert_eq!(stub.references[0].file, "boards/9z.png");
        assert_eq!(project.references[0].time_s, Some(12.5));
        assert!(!project.shot("1A").unwrap().shot.is_stub());

        // Once it has a subject it is a shot like any other, and must say
        // how far the move goes.
        value["sequences"][0]["scenes"][0]["shots"][6]["subject"] = "MARA".into();
        let problems = Project::from_json(&value.to_string()).unwrap_err();
        assert!(problems[0].contains("needs \"distance_m\""), "{problems:?}");

        value["sequences"][0]["scenes"][0]["shots"][6]["move"]["distance_m"] = 0.3.into();
        value["sequences"][0]["scenes"][0]["shots"][6]["references"][0]["file"] = " ".into();
        value["references"][0]["time_s"] = (-1).into();
        value["sequences"][0]["scenes"][0]["references"] =
            serde_json::json!([{ "file": "a.png" }, { "file": "" }]);
        let problems = Project::from_json(&value.to_string())
            .unwrap_err()
            .join("\n");
        for expected in [
            "references[0].time_s: must be 0 or more",
            "sequences[0].scenes[0]: references[1].file: give the path",
            "(shot \"9Z\"): references[0].file: give the path",
        ] {
            assert!(
                problems.contains(expected),
                "wanted {expected:?} in {problems}"
            );
        }
    }

    #[test]
    fn daylight_puts_a_sun_where_it_would_be() {
        let mut value: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
        value["camera"]["iso"] = 800.into();
        value["camera"]["t_stop"] = 8.into();
        // Greenwich, midsummer, mid-afternoon by the clock (BST).
        value["sets"]["diner"]["surroundings"] = serde_json::json!({
            "sun": {
                "latitude": 51.48, "longitude": 0.0,
                "date": "2026-06-21", "time": "16:00", "utc_offset": 1,
            }
        });
        let project = Project::from_json(&value.to_string()).unwrap();
        let sun = project.sets["diner"].surroundings.sun.as_ref().unwrap();
        let at = sun.position().unwrap();
        // In the south-west, well up.
        assert!(at.azimuth_deg > 235.0 && at.azimuth_deg < 255.0, "{at:?}");
        assert!(at.elevation_deg > 40.0 && at.elevation_deg < 50.0, "{at:?}");

        let stage = Stage::build(&project.sets["diner"], Path::new(".")).unwrap();
        let light = stage.lights.iter().find(|light| light.id == "sun").unwrap();
        assert_eq!(light.kind, LightType::Sun);
        assert!(light.intensity > 80_000.0 && light.intensity < 100_000.0);
        // It shines down, towards the north-east: -Z is north, +X east.
        let way = light.direction;
        assert!(way.y < -0.6 && way.x > 0.3 && way.z < -0.1, "{way}");
        // The sky is blue and bright, the ground lit by sun and sky.
        let around = stage.scene.environment;
        assert!(around.sky[2] > around.sky[0] * 1.5, "{around:?}");
        assert!(
            around.sky[1] > 2000.0 && around.ground[1] > 3000.0,
            "{around:?}"
        );
        assert_eq!(around.background, around.sky);
        // The set's own lights are still there, and no default was added.
        assert_eq!(stage.lights.len(), 4);
        assert!(stage.warnings.is_empty(), "{:?}", stage.warnings);

        // Turning the set turns the sun with it; a direction can be given
        // outright; a sky that is given is kept.
        value["sets"]["diner"]["surroundings"] = serde_json::json!({
            "sun": { "azimuth_deg": 90, "elevation_deg": 30, "north_deg": 90 },
            "sky": [1, 2, 3],
        });
        let project = Project::from_json(&value.to_string()).unwrap();
        let stage = Stage::build(&project.sets["diner"], Path::new(".")).unwrap();
        let way = stage
            .lights
            .iter()
            .find(|light| light.id == "sun")
            .unwrap()
            .direction;
        assert!(
            (way - corrode_core::glam::Vec3::new(0.0, -0.5, -0.866)).length() < 1e-3,
            "{way}"
        );
        assert_eq!(stage.scene.environment.sky, [1.0, 2.0, 3.0]);

        // At night there is no sun, only what is left of the sky.
        value["sets"]["diner"]["surroundings"] =
            serde_json::json!({ "sun": { "azimuth_deg": 0, "elevation_deg": -4 } });
        let project = Project::from_json(&value.to_string()).unwrap();
        let stage = Stage::build(&project.sets["diner"], Path::new(".")).unwrap();
        assert!(stage.lights.iter().all(|light| light.id != "sun"));
        assert!(stage.warnings[0].contains("4.0 degrees below the horizon"));
        assert!(stage.scene.environment.sky[1] < 20.0);
    }

    #[test]
    fn daylight_that_cannot_be_worked_out_is_refused() {
        let with = |sun: serde_json::Value, iso: bool| {
            let mut value: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
            if !iso {
                value["camera"]["iso"] = serde_json::Value::Null;
            }
            value["sets"]["diner"]["surroundings"] = serde_json::json!({ "sun": sun });
            Project::from_json(&value.to_string())
                .unwrap_err()
                .join("\n")
        };
        let place = serde_json::json!({
            "latitude": 40.7, "longitude": -74.0, "date": "2026-03-01", "time": "09:15",
        });
        // The place and time above, with one thing changed.
        let but = |key: &str, value: serde_json::Value| {
            let mut sun = place.clone();
            sun[key] = value;
            sun
        };
        for (sun, expected) in [
            (
                serde_json::json!({}),
                "needs \"latitude\", \"longitude\", \"date\" and \"time\"",
            ),
            (serde_json::json!({ "azimuth_deg": 10 }), "give both"),
            (
                but("date", "1 March".into()),
                "date: \"1 March\" should be like 2026-06-21",
            ),
            (
                but("time", "9.15".into()),
                "time: \"9.15\" should be like 17:30",
            ),
            (but("time", "25:00".into()), "should be like 17:30"),
            (but("latitude", 140.into()), "latitude is from -90 to 90"),
            (
                serde_json::json!({
                    "azimuth_deg": 1, "elevation_deg": 2, "date": "2026-03-01",
                }),
                "not both",
            ),
        ] {
            let problems = with(sun, true);
            assert!(
                problems.contains(expected),
                "wanted {expected:?} in {problems}"
            );
            assert!(problems.contains("sets.diner.surroundings.sun: "));
        }
        // Real light needs a camera set for it.
        assert!(with(place, false).contains("needs an \"iso\" and a \"t_stop\""));
    }
}
