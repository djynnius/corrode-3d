//! `corrode notes`: what was said about a project's shots in the viewer.

use std::path::PathBuf;

use corrode_film::notes::{Note, Notes};
use serde::Serialize;

use crate::{Report, film};

#[derive(clap::Args)]
pub struct NotesArgs {
    /// A project file
    project: PathBuf,

    /// Only notes on this shot
    #[arg(long)]
    shot: Option<String>,

    /// Also list notes already dealt with
    #[arg(long)]
    all: bool,

    /// Mark these notes as dealt with, by their numbers
    #[arg(long, value_name = "NUMBER", num_args = 1.., value_delimiter = ',')]
    done: Vec<u32>,

    /// Add a note to the shot given with --shot
    #[arg(long, value_name = "TEXT", requires = "shot")]
    add: Option<String>,

    /// The frame of the shot the added note is about
    #[arg(long, requires = "add", default_value_t = 0)]
    frame: u32,
}

#[derive(Serialize)]
pub struct Listed {
    #[serde(flatten)]
    note: Note,
    /// The note's moment in the film. Left out when its shot is gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    timecode: Option<String>,
}

#[derive(Serialize)]
pub struct NotesReport {
    project: String,
    /// The file the notes are in.
    file: String,
    notes: Vec<Listed>,
    /// Notes still to deal with, on any shot.
    open: usize,
}

impl Report for NotesReport {
    fn print_text(&self) {
        if self.notes.is_empty() {
            println!("No notes to show. {} still to deal with.", self.open);
        }
        for Listed { note, timecode } in &self.notes {
            println!(
                "{}. {} at frame {} ({}){}: {}",
                note.number,
                note.shot,
                note.frame,
                timecode.as_deref().unwrap_or("no longer in the film"),
                if note.done { " [done]" } else { "" },
                note.text
            );
        }
    }
}

pub fn run(args: &NotesArgs) -> Result<NotesReport, String> {
    let project = film::load(&args.project)?;
    let path = Notes::path_for(&args.project);
    let mut notes = Notes::load(&path)?;
    let start_of = |shot: &str| {
        project
            .shots()
            .into_iter()
            .find(|entry| entry.shot.id == shot)
            .map(|entry| entry.start_frame)
    };
    if let Some(text) = &args.add {
        let shot = args.shot.as_deref().expect("required with --add");
        if start_of(shot).is_none() {
            return Err(format!("there is no shot \"{shot}\""));
        }
        if text.trim().is_empty() {
            return Err("the note is empty".into());
        }
        notes.add(shot, args.frame, text);
    }
    notes.mark(&args.done, true)?;
    if args.add.is_some() || !args.done.is_empty() {
        notes.save(&path)?;
    }
    let open = notes.notes.iter().filter(|note| !note.done).count();
    let notes = notes
        .notes
        .into_iter()
        .filter(|note| args.all || !note.done)
        .filter(|note| args.shot.as_ref().is_none_or(|shot| note.shot == *shot))
        .map(|note| Listed {
            timecode: start_of(&note.shot)
                .map(|start| project.timecode(start + u64::from(note.frame))),
            note,
        })
        .collect();
    Ok(NotesReport {
        project: args.project.display().to_string(),
        file: path.display().to_string(),
        notes,
        open,
    })
}
