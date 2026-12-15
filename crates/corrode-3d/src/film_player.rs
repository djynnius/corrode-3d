use std::collections::BTreeMap;

use corrode_core::grade::Lut;
use corrode_core::render::{Exposure, RenderSettings};
use corrode_core::scene::{Scene as RawScene, View};
use corrode_film::project::Project;
use corrode_film::query;
use corrode_film::solve::{Gate, ShotCamera};
use corrode_film::stage::Stage;

use crate::scene::Stamp;
use crate::{Error, fail};

/// One shot of a [`Film`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    pub id: String,
    /// How long it runs.
    pub frames: u32,
    /// Where it starts in the film.
    pub start: u64,
}

struct Set {
    stage: Stage,
    stamp: Stamp,
    shapes: u64,
}

/// The shots of a Corrode project, to be drawn at any frame.
pub struct Film {
    project: Project,
    gate: Gate,
    files: BTreeMap<String, Vec<u8>>,
    sets: BTreeMap<String, Set>,
    lut: Option<Lut>,
    /// Tells films apart.
    number: u64,
    /// The shot and frame everything is placed for, with the shot's camera.
    posed: Option<(String, f64, ShotCamera)>,
}

/// A frame of a shot, ready to be drawn.
pub(crate) struct Posed<'f> {
    pub scene: &'f RawScene,
    pub stamp: Stamp,
    pub view: View,
    pub settings: RenderSettings,
}

impl Film {
    /// Read a project from its text. Files it names are then handed over
    /// with [`Film::add_file`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        let project = Project::from_json(text).map_err(|problems| {
            Error(format!("the project is not sound: {}", problems.join("; ")))
        })?;
        Ok(Self {
            gate: Gate::of(&project),
            project,
            files: BTreeMap::new(),
            sets: BTreeMap::new(),
            lut: None,
            number: Stamp::new().scene,
            posed: None,
        })
    }

    /// Read a project and every file it names.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let read = |path: &std::path::Path| {
            std::fs::read(path)
                .map_err(|error| Error(format!("could not read {}: {error}", path.display())))
        };
        let text = String::from_utf8(read(path)?).map_err(fail)?;
        let mut film = Self::parse(&text)?;
        let folder = path.parent().unwrap_or(std::path::Path::new(""));
        for name in film.files() {
            let bytes = read(&folder.join(&name))?;
            film.add_file(&name, bytes)?;
        }
        Ok(film)
    }

    /// The files the project needs to be drawn, as it names them.
    pub fn files(&self) -> Vec<String> {
        let mut names: Vec<&str> = Vec::new();
        for set in self.project.sets.values() {
            names.extend(
                set.objects
                    .iter()
                    .filter_map(|object| object.file.as_deref()),
            );
            names.extend(set.lights.iter().filter_map(|light| light.ies.as_deref()));
            names.extend(set.surroundings.hdri.iter().map(|hdri| hdri.file.as_str()));
        }
        names.extend(
            self.project
                .look
                .as_ref()
                .and_then(|look| look.lut.as_deref()),
        );
        names.sort_unstable();
        names.dedup();
        names.into_iter().map(str::to_owned).collect()
    }

    /// Hand over a file the project needs.
    pub fn add_file(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), Error> {
        let look = self.project.look.as_ref();
        if look.and_then(|look| look.lut.as_deref()) == Some(name) {
            let text = std::str::from_utf8(&bytes).map_err(fail)?;
            self.lut = Some(Lut::parse(text).map_err(fail)?);
        }
        self.files.insert(name.to_owned(), bytes);
        self.sets.clear();
        self.posed = None;
        Ok(())
    }

    pub fn name(&self) -> &str {
        &self.project.name
    }

    pub fn shots(&self) -> Vec<Shot> {
        let shots = self.project.shots().into_iter();
        shots
            .map(|entry| Shot {
                id: entry.shot.id.clone(),
                frames: entry.frames,
                start: entry.start_frame,
            })
            .collect()
    }

    pub fn frame_rate(&self) -> f64 {
        self.project.frame_rate().as_f64()
    }

    /// How many times as wide as high its pictures are.
    pub fn aspect(&self) -> f64 {
        self.gate.aspect
    }

    /// The project's show LUT, if it has one, and the number of the film.
    pub(crate) fn lut(&self) -> (u64, Option<&Lut>) {
        (self.number, self.lut.as_ref())
    }

    /// Put everything where it is at a frame of a shot.
    pub(crate) fn pose(&mut self, id: &str, frame: f64) -> Result<Posed<'_>, Error> {
        let project = &self.project;
        let shots = project.shots();
        let entry = shots.iter().find(|entry| entry.shot.id == id);
        let entry = entry.ok_or_else(|| Error(format!("there is no shot {id}")))?;
        let shot = entry.shot;
        if shot.is_stub() {
            return Err(Error(format!("shot {id} is not blocked yet")));
        }
        let name = &entry.scene.set;
        if !self.sets.contains_key(name) {
            let set = project.sets.get(name);
            let set = set.ok_or_else(|| Error(format!("shot {id} has no set")))?;
            let read = |file: &str| {
                let held = self.files.get(file).cloned();
                held.ok_or_else(|| format!("{file} has not been handed over"))
            };
            let mut stage = Stage::build_from(set, &read).map_err(Error)?;
            stage.frames_per_second = project.frame_rate().as_f64();
            let set = Set {
                shapes: stage.shapes,
                stage,
                stamp: Stamp::new(),
            };
            self.sets.insert(name.clone(), set);
        }
        let set = self.sets.get_mut(name).expect("just built");
        let frame = frame.clamp(0.0, f64::from(entry.frames.saturating_sub(1)));
        let is_open = self.posed.as_ref().is_some_and(|(open, _, _)| open == id);
        if !is_open {
            // The camera is worked out from where everything starts.
            self.posed = None;
            set.stage.pose(shot, 0.0);
            let camera = ShotCamera::resolve(project, shot, &set.stage).map_err(Error)?;
            self.posed = Some((id.to_owned(), f64::NAN, camera));
        }
        let (_, at, camera) = self.posed.as_mut().expect("just opened");
        if *at != frame {
            *at = frame;
            set.stage.pose(shot, frame);
            set.stamp.places += 1;
            if set.shapes != set.stage.shapes {
                set.shapes = set.stage.shapes;
                set.stamp.shapes += 1;
            }
        }
        let exposure = query::exposure_settings(project, shot);
        Ok(Posed {
            view: camera.at(project, shot, &set.stage, frame).view(&self.gate),
            settings: RenderSettings {
                exposure: exposure.map_or(Exposure::Relative, Exposure::Physical),
                encoding: project
                    .look
                    .as_ref()
                    .map(|look| look.encoding())
                    .unwrap_or_default(),
                ..RenderSettings::default()
            },
            scene: &set.stage.scene,
            stamp: set.stamp,
        })
    }
}
