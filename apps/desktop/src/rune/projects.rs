use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub folders: Vec<String>,
}

impl Project {
    pub fn single(root: String) -> Self {
        Self::legacy(root.clone(), vec![root])
    }

    fn legacy(root: String, folders: Vec<String>) -> Self {
        Self {
            id: format!("folder:{root}"),
            name: folder_name(&root).to_owned(),
            folders,
        }
    }

    pub fn named(name: &str, folders: Vec<String>) -> Option<Self> {
        let name = if name.trim().is_empty() {
            folder_name(folders.first()?)
        } else {
            name.trim()
        };
        folders.first()?;
        let id = uuid::Uuid::new_v4().to_string();
        Some(Self {
            id,
            name: name.to_owned(),
            folders,
        })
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

    pub fn try_list(&self) -> io::Result<Vec<Project>> {
        Ok(self
            .merged()?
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
                    && event.paths.iter().any(|path| {
                        matches!(
                            path.file_name().and_then(|name| name.to_str()),
                            Some(
                                "rune-projects.json"
                                    | "projects.json"
                                    | "native-project-folders.json"
                            )
                        )
                    })
                {
                    changed();
                }
            })?;
        watcher.watch(&self.dir, RecursiveMode::NonRecursive)?;
        Ok(watcher)
    }

    fn merged(&self) -> io::Result<Vec<Project>> {
        let legacy = self.read_legacy("projects.json");
        let groups = self.read_legacy("native-project-folders.json");
        let mut projects = self.saved(groups.as_ref())?;
        if let Some(entries) = legacy
            .as_ref()
            .and_then(|value| value["projects"].as_array())
        {
            for entry in entries.iter().filter(|entry| entry["host"].is_null()) {
                let Some(path) = entry["path"].as_str() else {
                    continue;
                };
                let mut folders = vec![path.to_owned()];
                let extra = groups
                    .as_ref()
                    .and_then(|groups| groups["projects"].get(path))
                    .and_then(Value::as_array)
                    .or_else(|| entry["folders"].as_array());
                for folder in extra.into_iter().flatten().filter_map(Value::as_str) {
                    if !folders.iter().any(|known| known == folder) {
                        folders.push(folder.to_owned());
                    }
                }
                let project = Project::legacy(path.to_owned(), folders);
                if !projects.iter().any(|saved| saved.id == project.id) {
                    projects.push(project);
                }
            }
        }
        Ok(projects)
    }

    /// Leave the shared GPUI/Tauri file untouched. Record Rune opens separately.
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
            let index =
                if let Some(index) = projects.iter().position(|project| project.id == selector) {
                    index
                } else {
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
                    index
                };
            change(&mut projects[index])?;
            Ok(projects[index].clone())
        })
    }

    fn change<T>(&self, edit: impl FnOnce(&mut Vec<Project>) -> io::Result<T>) -> io::Result<T> {
        std::fs::create_dir_all(&self.dir)?;
        let lock = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(self.dir.join("rune-projects.lock"))?;
        lock.lock()?;
        let mut projects = self.merged()?;
        let result = edit(&mut projects)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer_pretty(&mut file, &projects)?;
        file.write_all(b"\n")?;
        file.persist(self.dir.join("rune-projects.json"))?;
        Ok(result)
    }

    fn read_legacy(&self, filename: &str) -> Option<Value> {
        std::fs::read(self.dir.join(filename))
            .ok()
            .and_then(|file| serde_json::from_slice(&file).ok())
    }

    fn saved(&self, groups: Option<&Value>) -> io::Result<Vec<Project>> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Entry {
            Project(Project),
            Path(String),
        }
        match std::fs::read(self.dir.join("rune-projects.json")) {
            Ok(file) => Ok(serde_json::from_slice::<Vec<Entry>>(&file)?
                .into_iter()
                .map(|entry| match entry {
                    Entry::Project(project) => project,
                    Entry::Path(root) => {
                        let mut project = Project::single(root.clone());
                        for folder in groups
                            .and_then(|groups| groups["projects"].get(&root))
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                        {
                            if !project.folders.iter().any(|known| known == folder) {
                                project.folders.push(folder.to_owned());
                            }
                        }
                        project
                    }
                })
                .collect()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_old_local_projects_and_remembers_new_ones_without_touching_the_old_store() {
        let temp = tempfile::tempdir().unwrap();
        let store = Projects {
            dir: temp.path().into(),
        };
        let old = temp.path().join("old");
        let new = temp.path().join("new");
        let remote = temp.path().join("remote");
        let second = temp.path().join("second");
        for dir in [&old, &new, &remote, &second] {
            std::fs::create_dir(dir).unwrap();
        }
        let legacy = json!({ "projects": [
            { "path": old, "icon": { "custom": true } },
            { "path": remote, "host": "work" }
        ] });
        let legacy_file = temp.path().join("projects.json");
        std::fs::write(&legacy_file, legacy.to_string()).unwrap();
        std::fs::write(
            store.dir.join("rune-projects.json"),
            json!([old]).to_string(),
        )
        .unwrap();
        std::fs::write(
            store.dir.join("native-project-folders.json"),
            json!({ "projects": { old.to_str().unwrap(): [old, second] } }).to_string(),
        )
        .unwrap();
        let new_project = Project::named(
            "Client work",
            vec![
                new.to_str().unwrap().into(),
                second.to_str().unwrap().into(),
            ],
        )
        .unwrap();
        store.remember(&new_project).unwrap();
        let projects = store.list();
        assert_eq!(projects.len(), 2);
        assert_eq!(
            projects[0].folders,
            [old.to_str().unwrap(), second.to_str().unwrap()]
        );
        assert_eq!(projects[1], new_project);
        assert_eq!(
            std::fs::read_to_string(legacy_file).unwrap(),
            legacy.to_string()
        );
    }
}
