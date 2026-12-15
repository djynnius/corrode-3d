//! `corrode patch`: change a project a little at a time.

use std::io::Read;
use std::path::PathBuf;

use corrode_film::edit::{self, Changes};
use corrode_film::project::Project;
use serde::Serialize;
use serde_json::Value;

use crate::{Report, film};

#[derive(clap::Args)]
pub struct PatchArgs {
    /// The project file to change
    project: PathBuf,

    /// A file holding the patch, or - to read it from standard input
    #[arg(required_unless_present = "ops", conflicts_with = "ops")]
    patch: Option<PathBuf>,

    /// The patch itself, as JSON, instead of a file
    #[arg(long)]
    ops: Option<String>,

    /// Say what would change without changing the file
    #[arg(long)]
    dry_run: bool,

    /// Render a still of each shot the change touches into this folder
    #[arg(long)]
    render: Option<PathBuf>,

    /// Height of those stills in pixels
    #[arg(long, default_value_t = 540, value_parser = clap::value_parser!(u32).range(16..))]
    height: u32,
}

#[derive(Serialize)]
pub struct Patched {
    project: String,
    /// How many operations were applied.
    operations: usize,
    /// Whether the file was written.
    saved: bool,
    /// Shots whose pictures may differ now.
    changed: Vec<String>,
    added: Vec<String>,
    removed: Vec<String>,
    /// Whether shots now start at other frames of the film, so that an
    /// animatic made before needs making again in full.
    retimed: bool,
    /// Stills made of the shots that changed.
    rendered: Vec<String>,
    /// Shots that cannot be filmed as they now stand, with the reasons.
    problems: Vec<String>,
}

impl Report for Patched {
    fn print_text(&self) {
        let list = |shots: &[String]| shots.join(", ");
        println!(
            "{} {} operation{} to {}.",
            if self.saved { "Applied" } else { "Tried" },
            self.operations,
            if self.operations == 1 { "" } else { "s" },
            self.project
        );
        if self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty() {
            println!("No shot's picture changes.");
        }
        if !self.changed.is_empty() {
            println!("Changed: {}", list(&self.changed));
        }
        if !self.added.is_empty() {
            println!("Added: {}", list(&self.added));
        }
        if !self.removed.is_empty() {
            println!("Removed: {}", list(&self.removed));
        }
        if self.retimed {
            println!("Shots start at other frames now: an animatic needs making again in full.");
        }
        for file in &self.rendered {
            println!("Wrote {file}");
        }
        for problem in &self.problems {
            println!("Problem: {problem}");
        }
        if !self.saved {
            println!("Nothing was written (--dry-run).");
        }
    }

    fn pictures(&self) -> Vec<PathBuf> {
        self.rendered.iter().map(PathBuf::from).collect()
    }
}

pub fn run(args: &PatchArgs) -> Result<Patched, String> {
    let before = film::load(&args.project)?;
    let text = std::fs::read_to_string(&args.project)
        .map_err(|error| format!("could not read {}: {error}", args.project.display()))?;
    let mut document: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;

    let patch_text = match (&args.ops, &args.patch) {
        (Some(ops), _) => ops.clone(),
        (None, Some(path)) if path.as_os_str() == "-" => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|error| format!("could not read the patch: {error}"))?;
            text
        }
        (None, Some(path)) => std::fs::read_to_string(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?,
        (None, None) => return Err("give a patch file, or --ops with the patch itself".into()),
    };
    let patch: Value = serde_json::from_str(&patch_text)
        .map_err(|error| format!("the patch is not JSON: {error}"))?;
    edit::apply(&mut document, &patch)?;

    let text = serde_json::to_string_pretty(&document).expect("JSON always serialises") + "\n";
    let after = Project::from_json(&text).map_err(|problems| {
        format!(
            "the project would not be sound, so it was left as it was:\n- {}",
            problems.join("\n- ")
        )
    })?;
    let changes = Changes::between(&before, &after);

    // Stills are made from the changed project, wherever it ends up.
    let mut touched = changes.shots.clone();
    touched.extend(changes.added.iter().cloned());
    let problems = film::shot_problems(&after, &args.project, &touched);
    let rendered = match &args.render {
        Some(folder) => film::stills(&after, &args.project, &touched, folder, args.height)?,
        None => Vec::new(),
    };
    if !args.dry_run {
        std::fs::write(&args.project, text)
            .map_err(|error| format!("could not write {}: {error}", args.project.display()))?;
    }
    Ok(Patched {
        project: args.project.display().to_string(),
        operations: patch.as_array().map_or(0, Vec::len),
        saved: !args.dry_run,
        changed: changes.shots,
        added: changes.added,
        removed: changes.removed,
        retimed: changes.retimed,
        rendered,
        problems,
    })
}
