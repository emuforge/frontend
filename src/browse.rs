//! **Choosing a folder**, for a system's games: where it is, the folders in it, and how many of
//! the system's games are right there. It is what is shown and what each choice does, and draws
//! nothing (`crate::setup_view` draws it).
//!
//! It starts at the player's home folder. Above the top of the file system are **places**: home,
//! the drives that are plugged in (`/media`, `/run/media`, `/mnt`) and the whole computer. Hidden
//! folders are not shown. A path can also be typed: one that starts with `/` or `~` is gone to,
//! and other text chooses the first folder whose name starts with it.

use std::path::{Path, PathBuf};

/// A row of the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// Choose the folder that is open.
    Use,
    /// Go to the folder above, or to the places from the top.
    Up,
    /// A folder in the one that is open, or a place.
    Folder {
        /// What it is called here.
        name: String,
        /// Where it is.
        path: PathBuf,
    },
}

/// What a choice did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// The browser shows another folder, or nothing changed.
    Moved,
    /// The player chose this folder.
    Use(PathBuf),
}

/// The browser.
#[derive(Clone, Debug)]
pub struct Browser {
    /// The folder that is open, or `None` for the places.
    pub at: Option<PathBuf>,
    /// Its rows.
    pub rows: Vec<Row>,
    /// The chosen row.
    pub chosen: usize,
    /// How many of the system's games are right in the open folder.
    pub games_here: usize,
    /// What was typed, while something is typed.
    pub typed: String,
    /// Why the last folder could not be opened.
    pub error: Option<String>,
    /// The ends of the names of the system's games.
    kinds: Vec<String>,
}

/// The player's home folder.
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

impl Browser {
    /// A browser for games whose names end as `kinds` says, open at `start` if it is a folder,
    /// or else at the home folder.
    pub fn new(start: Option<&Path>, kinds: &[&str]) -> Self {
        let mut browser = Self {
            at: None,
            rows: Vec::new(),
            chosen: 0,
            games_here: 0,
            typed: String::new(),
            error: None,
            kinds: kinds.iter().map(|k| k.to_lowercase()).collect(),
        };
        let start = start.filter(|s| s.is_dir()).map(Path::to_owned).or_else(home);
        browser.go(start);
        browser
    }

    /// **The places**: home, each drive that is plugged in, and the whole computer.
    pub fn places() -> Vec<Row> {
        let mut places = Vec::new();
        if let Some(home) = home() {
            places.push(Row::Folder { name: "Home".into(), path: home });
        }
        let user = std::env::var("USER").unwrap_or_default();
        let mut drives: Vec<PathBuf> = Vec::new();
        for parent in [format!("/media/{user}"), format!("/run/media/{user}"), "/mnt".into()] {
            drives.extend(folders_in(Path::new(&parent)).into_iter().map(|(_, path)| path));
        }
        for path in drives {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            places.push(Row::Folder { name: format!("Drive: {name}"), path });
        }
        places.push(Row::Folder { name: "Computer".into(), path: PathBuf::from("/") });
        places
    }

    /// Shows a folder, or the places for `None`.
    pub fn go(&mut self, to: Option<PathBuf>) {
        self.typed.clear();
        self.error = None;
        let came_from = self.at.take();
        match to {
            None => {
                self.rows = Self::places();
                self.games_here = 0;
            }
            Some(folder) => match std::fs::read_dir(&folder) {
                Ok(entries) => {
                    let mut rows = vec![Row::Use, Row::Up];
                    let mut games = 0;
                    let mut folders = Vec::new();
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') {
                            continue;
                        }
                        // A link to a folder is a folder.
                        let path = entry.path();
                        if path.is_dir() {
                            folders.push((name, path));
                        } else if self.is_game(&name) {
                            games += 1;
                        }
                    }
                    folders.sort_by_key(|(name, _)| name.to_lowercase());
                    rows.extend(folders.into_iter().map(|(name, path)| Row::Folder { name, path }));
                    self.rows = rows;
                    self.games_here = games;
                    self.at = Some(folder);
                }
                Err(e) => {
                    self.error = Some(match e.kind() {
                        std::io::ErrorKind::NotFound => {
                            format!("There is no folder {}", folder.display())
                        }
                        std::io::ErrorKind::PermissionDenied => {
                            format!("{} may not be read", folder.display())
                        }
                        _ => format!("{} cannot be read: {e}", folder.display()),
                    });
                    self.at = came_from.clone();
                    if self.rows.is_empty() {
                        self.rows = Self::places();
                    }
                    return;
                }
            },
        }
        // Coming up from a folder chooses it.
        self.chosen = came_from
            .and_then(|from| {
                self.rows
                    .iter()
                    .position(|r| matches!(r, Row::Folder { path, .. } if *path == from))
            })
            .unwrap_or(0);
    }

    fn is_game(&self, name: &str) -> bool {
        let end = Path::new(name).extension().unwrap_or_default().to_string_lossy().to_lowercase();
        self.kinds.contains(&end)
    }

    /// Goes to the folder above, or to the places from the top.
    pub fn up(&mut self) {
        let above = self.at.as_ref().and_then(|at| at.parent().map(Path::to_owned));
        self.go(above);
    }

    /// Chooses a row by its place.
    pub fn select(&mut self, at: usize) {
        self.chosen = at.min(self.rows.len().saturating_sub(1));
    }

    /// Moves the choice by `by` rows, and stops at the ends.
    pub fn move_by(&mut self, by: isize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.chosen = (self.chosen as isize + by).clamp(0, last) as usize;
    }

    /// **Does what the chosen row is for.**
    pub fn choose(&mut self) -> Chosen {
        if !self.typed.is_empty() && self.typed_path().is_some() {
            return self.go_typed();
        }
        match self.rows.get(self.chosen).cloned() {
            Some(Row::Use) => self.use_this(),
            Some(Row::Up) => {
                self.up();
                Chosen::Moved
            }
            Some(Row::Folder { path, .. }) => {
                self.go(Some(path));
                Chosen::Moved
            }
            None => Chosen::Moved,
        }
    }

    /// Chooses the folder that is open, if one is.
    pub fn use_this(&self) -> Chosen {
        match &self.at {
            Some(at) => Chosen::Use(at.clone()),
            None => Chosen::Moved,
        }
    }

    /// A path that was typed, with `~` as the home folder: text that does not start with `/` or
    /// `~` is a name to find.
    fn typed_path(&self) -> Option<PathBuf> {
        let typed = self.typed.trim();
        if let Some(rest) = typed.strip_prefix('~') {
            return home().map(|h| h.join(rest.trim_start_matches('/')));
        }
        typed.starts_with('/').then(|| PathBuf::from(typed))
    }

    fn go_typed(&mut self) -> Chosen {
        let Some(path) = self.typed_path() else { return Chosen::Moved };
        self.go(Some(path));
        Chosen::Moved
    }

    /// **Text that was typed:** a path, or the start of a folder's name, which is chosen.
    pub fn type_text(&mut self, text: &str) {
        if self.typed.chars().count() < 1024 {
            self.typed.push_str(text);
        }
        self.find_typed();
    }

    /// Deletes what was typed last, and says whether there was anything.
    pub fn delete(&mut self) -> bool {
        let had = self.typed.pop().is_some();
        if had {
            self.find_typed();
        }
        had
    }

    fn find_typed(&mut self) {
        if self.typed.is_empty() || self.typed_path().is_some() {
            return;
        }
        let wanted = self.typed.to_lowercase();
        let found = self.rows.iter().position(
            |r| matches!(r, Row::Folder { name, .. } if name.to_lowercase().starts_with(&wanted)),
        );
        if let Some(at) = found {
            self.chosen = at;
        }
    }

    /// Where it is, in words: the open folder, or "Places".
    pub fn location(&self) -> String {
        self.at.as_ref().map_or_else(|| "Places".into(), |at| at.display().to_string())
    }
}

/// The folders in a folder, by name, without hidden ones.
fn folders_in(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut all: Vec<(String, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    all.sort();
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_goes_into_folders_and_up_and_counts_the_games_there() {
        let home = tempfile::tempdir().expect("a folder");
        let top = home.path();
        for folder in ["Games/snes", "Games/md", "Games/.hidden", "Other"] {
            std::fs::create_dir_all(top.join(folder)).expect("folders");
        }
        std::fs::write(top.join("Games/snes/a.sfc"), "").expect("a file");
        std::fs::write(top.join("Games/snes/b.SMC"), "").expect("a file");
        std::fs::write(top.join("Games/snes/notes.txt"), "").expect("a file");
        let mut browser = Browser::new(Some(top), &["sfc", "smc"]);
        assert_eq!(browser.at.as_deref(), Some(top));
        assert_eq!(browser.rows.len(), 4, "use, up, Games and Other");
        browser.type_text("ga");
        assert_eq!(browser.choose(), Chosen::Moved);
        assert_eq!(browser.at, Some(top.join("Games")));
        let names: Vec<_> = browser
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Folder { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["md", "snes"]);
        browser.select(3);
        browser.choose();
        assert_eq!(browser.games_here, 2);
        assert_eq!(browser.use_this(), Chosen::Use(top.join("Games/snes")));
        browser.up();
        assert_eq!(browser.at, Some(top.join("Games")));
        assert_eq!(
            browser.rows[browser.chosen],
            Row::Folder { name: "snes".into(), path: top.join("Games/snes") }
        );
        let typed = top.join("Other").display().to_string();
        browser.type_text(&typed);
        browser.choose();
        assert_eq!(browser.at, Some(top.join("Other")));
        browser.go(Some(top.join("missing")));
        assert!(browser.error.is_some());
        assert_eq!(browser.at, Some(top.join("Other")), "it stays where it was");
    }
}
