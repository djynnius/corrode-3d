//! `corrode continuity`: whether the shots of each scene cut together.

use std::path::PathBuf;

use corrode_film::continuity::{self, SceneContinuity};
use serde::Serialize;

use crate::Report;
use crate::film::{self, Stages};

#[derive(clap::Args)]
pub struct ContinuityArgs {
    /// The project file
    project: PathBuf,

    /// Check this scene only, by name
    #[arg(long)]
    scene: Option<String>,

    /// Fail when anything is found
    #[arg(long)]
    strict: bool,
}

#[derive(Serialize)]
struct SceneFound {
    sequence: String,
    #[serde(flatten)]
    found: SceneContinuity,
}

#[derive(Serialize)]
pub struct Continuity {
    project: String,
    /// How many things were found, over every scene.
    issues: usize,
    scenes: Vec<SceneFound>,
    #[serde(skip)]
    strict: bool,
}

impl Report for Continuity {
    fn print_text(&self) {
        for scene in &self.scenes {
            let found = &scene.found;
            let line = match &found.line {
                Some([one, other]) => format!("line between {one} and {other}"),
                None => "no line of action".into(),
            };
            println!("Scene {} ({}): {line}", found.scene, scene.sequence);
            for side in &found.sides {
                println!("  {:<8} {}", side.shot, side.side);
            }
            for issue in &found.issues {
                println!("  {}: {}", issue.kind, issue.message);
            }
            for skipped in &found.skipped {
                println!("  left out: {skipped}");
            }
        }
        match self.issues {
            0 => println!("Every scene cuts together."),
            1 => println!("1 thing will not cut together."),
            many => println!("{many} things will not cut together."),
        }
    }

    fn succeeded(&self) -> bool {
        !self.strict || self.issues == 0
    }
}

pub fn run(args: &ContinuityArgs) -> Result<Continuity, String> {
    let project = film::load(&args.project)?;
    let mut stages = Stages::new(&project, &args.project);
    let mut scenes = Vec::new();
    for sequence in &project.sequences {
        for scene in &sequence.scenes {
            if args.scene.as_ref().is_some_and(|name| name != &scene.name) {
                continue;
            }
            let stage = stages.set(&scene.set)?;
            scenes.push(SceneFound {
                sequence: sequence.name.clone(),
                found: continuity::check_scene(&project, scene, stage),
            });
        }
    }
    if scenes.is_empty() {
        let names: Vec<&str> = project
            .sequences
            .iter()
            .flat_map(|sequence| &sequence.scenes)
            .map(|scene| scene.name.as_str())
            .collect();
        return Err(match &args.scene {
            Some(name) => format!(
                "there is no scene \"{name}\". Scenes: {}.",
                names.join(", ")
            ),
            None => "the project has no scenes to check".into(),
        });
    }
    Ok(Continuity {
        project: args.project.display().to_string(),
        issues: scenes.iter().map(|scene| scene.found.issues.len()).sum(),
        scenes,
        strict: args.strict,
    })
}
