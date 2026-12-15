//! Notes on shots, as given by whoever is watching.
//!
//! They are kept beside the project, not in it: `film.json` has its notes
//! in `film.notes.json`. The viewer can then add one while an agent is
//! changing the project, without either undoing the other's work.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// One remark about a moment of a shot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// What the note is called by. Numbers are not used twice.
    pub number: u32,
    /// The shot's id.
    pub shot: String,
    /// The frame of the shot that was being looked at, from 0.
    #[serde(default)]
    pub frame: u32,
    pub text: String,
    /// Set once it has been dealt with.
    #[serde(default)]
    pub done: bool,
}

/// All the notes on a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notes {
    pub notes: Vec<Note>,
}

impl Notes {
    /// Where the notes on a project are kept.
    pub fn path_for(project: &Path) -> PathBuf {
        project.with_extension("notes.json")
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("JSON always serialises") + "\n"
    }

    /// Read a file of notes. One that is not there holds none.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text)
                .map_err(|error| format!("{} does not hold notes: {error}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("could not read {}: {error}", path.display())),
        }
    }

    /// Write the file whole or not at all.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let failed = |error| format!("could not write {}: {error}", path.display());
        let beside = path.with_extension("json.part");
        std::fs::write(&beside, self.to_json()).map_err(failed)?;
        std::fs::rename(&beside, path).map_err(failed)
    }

    /// Add a note and say what its number is.
    pub fn add(&mut self, shot: &str, frame: u32, text: &str) -> u32 {
        let number = self.notes.iter().map(|note| note.number).max().unwrap_or(0) + 1;
        self.notes.push(Note {
            number,
            shot: shot.to_owned(),
            frame,
            text: text.trim().to_owned(),
            done: false,
        });
        number
    }

    /// Mark notes as dealt with, or not.
    pub fn mark(&mut self, numbers: &[u32], done: bool) -> Result<(), String> {
        for number in numbers {
            if !self.notes.iter().any(|note| note.number == *number) {
                return Err(format!("there is no note {number}"));
            }
        }
        for note in &mut self.notes {
            if numbers.contains(&note.number) {
                note.done = done;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_numbered_kept_beside_the_project_and_marked_done() {
        assert_eq!(
            Notes::path_for(Path::new("a/film.json")),
            Path::new("a/film.notes.json")
        );
        let folder = std::env::temp_dir().join(format!("corrode-notes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("film.notes.json");
        let mut notes = Notes::load(&path).unwrap();
        assert!(notes.notes.is_empty());
        assert_eq!(notes.add("1A", 12, " Too dark. "), 1);
        assert_eq!(notes.add("1B", 0, "Hold longer"), 2);
        assert!(notes.mark(&[1, 9], true).unwrap_err().contains('9'));
        assert!(!notes.notes[0].done, "all or nothing");
        notes.mark(&[1], true).unwrap();
        notes.save(&path).unwrap();
        let back = Notes::load(&path).unwrap();
        assert_eq!(back, notes);
        assert_eq!(back.notes[0].text, "Too dark.");
        assert!(back.notes[0].done);
        std::fs::write(&path, "{").unwrap();
        assert!(Notes::load(&path).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
