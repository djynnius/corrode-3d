//! Choosing a file to open, from a list of what is in a folder.

use std::path::{Path, PathBuf};

/// What the viewer opens, by the ends of the names.
fn can_open(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    ["json", "glb", "gltf", "usd", "usda", "usdc", "usdz"].contains(&end)
        && !name.ends_with(".notes.json")
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    path: PathBuf,
    shown: String,
    is_folder: bool,
}

/// A folder and the place in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    folder: PathBuf,
    entries: Vec<Entry>,
    chosen: usize,
    /// Why the folder could not be listed.
    problem: Option<String>,
}

impl Picker {
    pub fn new(folder: &Path) -> Self {
        let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
        let mut entries = Vec::new();
        let mut problem = None;
        match std::fs::read_dir(&folder) {
            Ok(listing) => {
                for entry in listing.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    // Through links, so that a linked folder opens too.
                    let path = entry.path();
                    let is_folder = path.is_dir();
                    if name.starts_with('.') || !(is_folder || can_open(&name)) {
                        continue;
                    }
                    entries.push(Entry {
                        shown: if is_folder { format!("{name}/") } else { name },
                        path,
                        is_folder,
                    });
                }
            }
            Err(error) => problem = Some(error.to_string()),
        }
        entries.sort_by_key(|entry| (!entry.is_folder, entry.shown.to_lowercase()));
        if let Some(above) = folder.parent() {
            entries.insert(
                0,
                Entry {
                    path: above.to_owned(),
                    shown: "../".into(),
                    is_folder: true,
                },
            );
        }
        // Start at the first file, if there is one to open.
        let chosen = entries.iter().position(|e| !e.is_folder).unwrap_or(0);
        Self {
            folder,
            entries,
            chosen,
            problem,
        }
    }

    pub fn title(&self) -> String {
        match &self.problem {
            Some(problem) => format!("{}: {problem}", self.folder.display()),
            None => self.folder.display().to_string(),
        }
    }

    pub fn lines(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.shown.clone()).collect()
    }

    pub fn chosen(&self) -> usize {
        self.chosen
    }

    /// Go down the list, or up it.
    pub fn step(&mut self, by: i32) {
        let last = self.entries.len().saturating_sub(1);
        self.chosen = self.chosen.saturating_add_signed(by as isize).min(last);
    }

    pub fn choose(&mut self, index: usize) {
        self.chosen = index.min(self.entries.len().saturating_sub(1));
    }

    /// Go into the chosen folder, or give back the chosen file.
    pub fn open(&mut self) -> Option<PathBuf> {
        let entry = self.entries.get(self.chosen)?.clone();
        if entry.is_folder {
            *self = Self::new(&entry.path);
            None
        } else {
            Some(entry.path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_folders_then_what_can_be_opened_and_goes_in_and_out() {
        let top = std::env::temp_dir().join(format!("corrode-picker-{}", std::process::id()));
        std::fs::create_dir_all(top.join("models")).unwrap();
        for name in [
            "film.json",
            "film.notes.json",
            "Set.GLB",
            "readme.txt",
            ".hidden.json",
        ] {
            std::fs::write(top.join(name), "").unwrap();
        }
        std::fs::write(top.join("models/chair.usdz"), "").unwrap();

        let mut picker = Picker::new(&top);
        assert_eq!(picker.lines(), ["../", "models/", "film.json", "Set.GLB"]);
        assert_eq!(picker.chosen(), 2);
        picker.step(-1);
        assert_eq!(picker.open(), None);
        assert_eq!(picker.lines(), ["../", "chair.usdz"]);
        picker.step(50);
        let file = picker.open().unwrap();
        assert!(file.ends_with("models/chair.usdz"));
        picker.step(-50);
        picker.open();
        assert_eq!(picker.lines().len(), 4);

        let missing = Picker::new(&top.join("nowhere"));
        assert!(missing.problem.is_some());
        std::fs::remove_dir_all(top).unwrap();
    }
}
