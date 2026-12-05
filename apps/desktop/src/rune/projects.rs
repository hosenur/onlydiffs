//! Projects: a name and one or more Git folders, kept in one JSON file that the app and
//! the `projects` CLI share.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

const FILE: &str = "rune-projects.json";
const LOCK: &str = "rune-projects.lock";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub folders: Vec<String>,
}

impl Project {
    /// A project of one folder, named after it.
    pub fn single(root: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: folder_name(&root).to_owned(),
            folders: vec![root],
        }
    }

    /// A project of `folders`, named `name` or, when that is blank, after its first folder.
    pub fn named(name: &str, folders: Vec<String>) -> Option<Self> {
        let mut project = Self::single(folders.first()?.clone());
        if !name.trim().is_empty() {
            project.name = name.trim().to_owned();
        }
        project.folders = folders;
        Some(project)
    }

    pub fn from_paths(name: &str, paths: &[String]) -> Result<Self, String> {
        let mut roots = Vec::new();
        for path in paths {
            let root = crate::review::resolve(path)?;
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        Self::named(name, roots).ok_or_else(|| "Choose at least one Git folder.".to_owned())
    }
}

/// A project by ID, or by a name only one project has.
fn find(projects: &[Project], selector: &str) -> io::Result<usize> {
    if let Some(index) = projects.iter().position(|project| project.id == selector) {
        return Ok(index);
    }
    let mut matches = projects
        .iter()
        .enumerate()
        .filter(|(_, project)| project.name == selector);
    let (index, _) = matches
        .next()
        .ok_or_else(|| io::Error::other(format!("Unknown project: {selector}")))?;
    if matches.next().is_some() {
        return Err(io::Error::other(format!(
            "More than one project is named {selector}; use its ID."
        )));
    }
    Ok(index)
}

pub fn folder_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

#[derive(Clone)]
pub struct Projects {
    dir: PathBuf,
}

impl Projects {
    pub fn current() -> Option<Self> {
        let dir = std::env::var_os("ONLYDIFFS_STATE_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".onlydiffs"))
            })?;
        Some(Self { dir })
    }

    pub fn list(&self) -> Vec<Project> {
        self.try_list().unwrap_or_default()
    }

    /// The saved projects, each with only the folders that still exist; a project with
    /// none left is hidden but kept, in case its disk comes back.
    pub fn try_list(&self) -> io::Result<Vec<Project>> {
        Ok(self
            .saved()?
            .into_iter()
            .filter_map(|mut project| {
                project.folders.retain(|path| Path::new(path).is_dir());
                (!project.folders.is_empty()).then_some(project)
            })
            .collect())
    }

    pub fn watch(&self, changed: impl Fn() + Send + 'static) -> notify::Result<RecommendedWatcher> {
        std::fs::create_dir_all(&self.dir)?;
        let mut watcher =
            notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
                if let Ok(event) = result
                    && !matches!(event.kind, EventKind::Access(_))
                    && event
                        .paths
                        .iter()
                        .any(|path| path.file_name().and_then(|name| name.to_str()) == Some(FILE))
                {
                    changed();
                }
            })?;
        watcher.watch(&self.dir, RecursiveMode::NonRecursive)?;
        Ok(watcher)
    }

    pub fn remember(&self, project: &Project) -> io::Result<()> {
        self.change(|projects| {
            if !projects.iter().any(|known| known.id == project.id) {
                projects.push(project.clone());
            }
            Ok(())
        })
    }

    pub fn edit(
        &self,
        selector: &str,
        change: impl FnOnce(&mut Project) -> io::Result<()>,
    ) -> io::Result<Project> {
        self.change(|projects| {
            let index = find(projects, selector)?;
            change(&mut projects[index])?;
            Ok(projects[index].clone())
        })
    }

    /// Forgets a project. Its folders on disk are not touched.
    pub fn remove(&self, selector: &str) -> io::Result<Project> {
        self.change(|projects| {
            let index = find(projects, selector)?;
            Ok(projects.remove(index))
        })
    }

    fn change<T>(&self, edit: impl FnOnce(&mut Vec<Project>) -> io::Result<T>) -> io::Result<T> {
        std::fs::create_dir_all(&self.dir)?;
        let lock = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(self.dir.join(LOCK))?;
        lock.lock()?;
        let mut projects = self.saved()?;
        let result = edit(&mut projects)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer_pretty(&mut file, &projects)?;
        file.write_all(b"\n")?;
        file.persist(self.dir.join(FILE))?;
        Ok(result)
    }

    fn saved(&self) -> io::Result<Vec<Project>> {
        match std::fs::read(self.dir.join(FILE)) {
            Ok(file) => Ok(serde_json::from_slice(&file)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Projects, String, String) {
        let temp = tempfile::tempdir().unwrap();
        let [a, b] = ["a", "b"].map(|name| {
            let path = temp.path().join(name);
            std::fs::create_dir(&path).unwrap();
            path.to_string_lossy().into_owned()
        });
        let store = Projects {
            dir: temp.path().join("state"),
        };
        (temp, store, a, b)
    }

    #[test]
    fn projects_are_saved_edited_and_removed() {
        let (_temp, store, a, b) = store();
        assert!(store.list().is_empty());
        let project = Project::named("Work", vec![a.clone(), b.clone()]).unwrap();
        store.remember(&project).unwrap();
        store.remember(&project).unwrap();
        assert_eq!(store.list(), [project.clone()]);

        let renamed = store
            .edit("Work", |project| {
                project.name = "Play".into();
                Ok(())
            })
            .unwrap();
        assert_eq!(renamed.id, project.id);
        assert_eq!(store.list()[0].name, "Play");

        let removed = store.remove(&project.id).unwrap();
        assert_eq!(removed.folders, [a.clone(), b]);
        assert!(store.list().is_empty());
        assert!(Path::new(&a).is_dir(), "the folder itself stays");
        assert!(store.remove("Play").is_err());
    }

    #[test]
    fn a_missing_folder_is_hidden_not_forgotten() {
        let (_temp, store, a, b) = store();
        store
            .remember(&Project::named("", vec![a.clone(), b.clone()]).unwrap())
            .unwrap();
        std::fs::remove_dir(&b).unwrap();
        assert_eq!(store.list()[0].folders, [a.clone()]);
        assert_eq!(store.list()[0].name, "a");
        std::fs::create_dir(&b).unwrap();
        assert_eq!(store.list()[0].folders, [a, b]);
    }
}
