use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use pulse_core::{FileSet, Place, group_files};

use crate::{
    app::open::{self, Found, Origin},
    input::Input,
    paths,
};

#[derive(Clone, Debug)]
pub enum Kind {
    Up,
    Folder,
    Log { set: Box<FileSet>, likely: bool },
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
}

#[derive(Default)]
pub struct Browser {
    pub folder: PathBuf,
    pub input: Input,
    entries: Vec<Entry>,
    pub at: usize,
    pub ticked: BTreeSet<String>,
    pub problem: Option<String>,
}

impl Browser {
    pub fn new(folder: PathBuf, files: &dyn Place) -> Self {
        let mut browser = Self::default();
        browser.go(folder, files);
        browser
    }

    pub fn go(&mut self, folder: PathBuf, files: &dyn Place) {
        let folder = fs::canonicalize(&folder).unwrap_or(folder);
        let came_from = self
            .folder
            .parent()
            .filter(|parent| **parent == folder)
            .and_then(|_| self.folder.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        self.entries.clear();
        self.ticked.clear();
        self.input = Input::default();
        self.problem = None;
        if folder.parent().is_some() {
            self.entries.push(Entry {
                name: "..".into(),
                kind: Kind::Up,
            });
        }
        match fs::read_dir(&folder) {
            Ok(found) => {
                let mut folders: Vec<String> = found
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().is_dir())
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .filter(|name| !name.starts_with('.'))
                    .collect();
                folders.sort_by_key(|name| name.to_lowercase());
                self.entries.extend(folders.into_iter().map(|name| Entry {
                    name,
                    kind: Kind::Folder,
                }));
            }
            Err(error) => {
                self.problem = Some(format!("This folder can’t be opened: {error}."));
            }
        }
        if self.problem.is_none() {
            match files.list(&folder.to_string_lossy()) {
                Ok(listed) => {
                    let mut logs: Vec<Entry> = group_files(listed)
                        .into_iter()
                        .filter(|set| !set.name.starts_with('.'))
                        .filter(|set| set.files.iter().any(|file| file.can_read))
                        .map(|set| Entry {
                            name: set.name.clone(),
                            kind: Kind::Log {
                                likely: open::likely_log(&set.name),
                                set: Box::new(set),
                            },
                        })
                        .collect();
                    logs.sort_by_key(|entry| {
                        let likely = matches!(entry.kind, Kind::Log { likely: true, .. });
                        (!likely, entry.name.to_lowercase())
                    });
                    self.entries.extend(logs);
                }
                Err(problem) => self.problem = Some(problem.to_string()),
            }
        }
        self.folder = folder;
        self.at = came_from
            .and_then(|name| self.shown().iter().position(|entry| entry.name == name))
            .unwrap_or_else(|| usize::from(self.entries.len() > 1 && self.has_up()));
    }

    fn has_up(&self) -> bool {
        self.entries
            .first()
            .is_some_and(|entry| matches!(entry.kind, Kind::Up))
    }

    pub fn shown(&self) -> Vec<&Entry> {
        let typed = self.input.text().to_lowercase();
        if typed.is_empty() || self.is_path() {
            return self.entries.iter().collect();
        }
        self.entries
            .iter()
            .filter(|entry| {
                !matches!(entry.kind, Kind::Up) && entry.name.to_lowercase().contains(&typed)
            })
            .collect()
    }

    pub fn is_path(&self) -> bool {
        let typed = self.input.text();
        typed.starts_with(['/', '~', '.']) || typed.contains(':') || typed.contains('/')
    }

    pub fn current(&self) -> Option<Entry> {
        self.shown().get(self.at).map(|entry| (*entry).clone())
    }

    pub fn step(&mut self, delta: isize) {
        let count = self.shown().len();
        self.at = self
            .at
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
    }

    pub fn tick(&mut self, at: usize) {
        let Some(entry) = self.shown().get(at).map(|entry| (*entry).clone()) else {
            return;
        };
        if matches!(entry.kind, Kind::Log { .. }) && !self.ticked.remove(&entry.name) {
            self.ticked.insert(entry.name);
        }
    }

    pub fn tick_all(&mut self) {
        let logs: Vec<String> = self
            .shown()
            .iter()
            .filter(|entry| matches!(entry.kind, Kind::Log { likely: true, .. }))
            .map(|entry| entry.name.clone())
            .collect();
        if logs.iter().all(|name| self.ticked.contains(name)) {
            self.ticked.clear();
        } else {
            self.ticked.extend(logs);
        }
    }

    pub fn found(&self) -> Vec<Found> {
        let at = self.current().map(|entry| entry.name);
        self.entries
            .iter()
            .filter(|entry| {
                if self.ticked.is_empty() {
                    at.as_deref() == Some(entry.name.as_str())
                } else {
                    self.ticked.contains(&entry.name)
                }
            })
            .filter_map(|entry| match &entry.kind {
                Kind::Log { set, .. } => Some(Found {
                    origin: Origin::Computer,
                    folder: self.folder.to_string_lossy().into_owned(),
                    set: (**set).clone(),
                    likely: true,
                }),
                _ => None,
            })
            .collect()
    }

    pub fn path(&self, name: &str) -> String {
        self.folder.join(name).to_string_lossy().into_owned()
    }

    pub fn parent(&self) -> Option<PathBuf> {
        self.folder.parent().map(Path::to_path_buf)
    }

    pub fn typed_folder(&self) -> Option<PathBuf> {
        let typed = self.input.text().trim();
        if typed.is_empty() {
            return None;
        }
        let path = paths::expanded(typed);
        let path = if path.is_absolute() {
            path
        } else {
            self.folder.join(path)
        };
        path.is_dir().then_some(path)
    }
}

#[cfg(test)]
mod tests {
    use pulse_sources::LocalFiles;

    use super::*;

    fn names(browser: &Browser) -> Vec<String> {
        browser
            .shown()
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    }

    #[test]
    fn folders_come_first_then_logs_grouped_with_their_rotations() {
        let root = std::env::temp_dir().join(format!("pulse-tui-browse-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("web")).unwrap();
        for name in ["api.log", "api.log.1", "notes.bin", ".hidden.log"] {
            fs::write(root.join(name), "x\n").unwrap();
        }
        let mut browser = Browser::new(root.clone(), &LocalFiles::new());
        assert_eq!(names(&browser), ["..", "web", "api.log", "notes.bin"]);
        assert_eq!(browser.at, 1);
        assert!(matches!(
            &browser.shown()[2].kind,
            Kind::Log { set, likely: true } if set.files.len() == 2
        ));
        browser.tick(1);
        assert!(browser.ticked.is_empty());
        browser.tick_all();
        assert_eq!(browser.ticked.iter().collect::<Vec<_>>(), ["api.log"]);
        assert_eq!(browser.found()[0].set.files.len(), 2);
        browser.input.insert("no");
        assert_eq!(names(&browser), ["notes.bin"]);
        let web = root.join("web");
        browser.go(web.clone(), &LocalFiles::new());
        assert_eq!(names(&browser), [".."]);
        browser.go(root.clone(), &LocalFiles::new());
        assert_eq!(
            browser.current().map(|entry| entry.name),
            Some("web".into())
        );
        browser.input.insert("web/");
        assert!(browser.typed_folder().is_some());
        let _ = fs::remove_dir_all(root);
    }
}
