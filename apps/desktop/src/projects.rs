//! Projects: a name and one or more Git folders, kept in one JSON file that the app and
//! the `projects` CLI share. Each folder is on this machine or on an SSH host, so one
//! project can span several machines.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::review::Place;

const FILE: &str = "projects.json";
const LOCK: &str = "projects.lock";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub folders: Vec<Place>,
    /// When the app last opened it, in milliseconds since the epoch; 0 if never.
    pub opened: u64,
    /// The agent session last picked to take its messages, picked again on opening while
    /// it is still running.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agents::Pick>,
}

/// A project as the file holds it. Projects saved before folders had their own hosts name
/// one `host` for all of them.
#[derive(Deserialize)]
struct Stored {
    id: String,
    name: String,
    folders: Vec<Place>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    opened: u64,
    #[serde(default)]
    agent: Option<crate::agents::Pick>,
}

impl From<Stored> for Project {
    fn from(stored: Stored) -> Self {
        let folders = stored
            .folders
            .into_iter()
            .map(|folder| Place { host: folder.host.or_else(|| stored.host.clone()), root: folder.root })
            .collect();
        Self { id: stored.id, name: stored.name, folders, opened: stored.opened, agent: stored.agent }
    }
}

impl Project {
    /// A project of one folder, named after it.
    pub fn single(root: String) -> Self {
        Self::at(Place::local(root))
    }

    /// A project of the one folder `folder`, named after it.
    pub fn at(folder: Place) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: folder_name(&folder.root).to_owned(),
            folders: vec![folder],
            opened: 0,
            agent: None,
        }
    }

    /// A project of one folder on SSH host `host`.
    pub fn remote(host: String, root: String) -> Self {
        Self::at(Place { host: Some(host), root })
    }

    /// A project of `folders`, named `name` or, when that is blank, after its first folder.
    pub fn named(name: &str, folders: Vec<Place>) -> Option<Self> {
        let mut project = Self::at(folders.first()?.clone());
        if !name.trim().is_empty() {
            project.name = name.trim().to_owned();
        }
        project.folders = folders;
        Some(project)
    }

    pub fn from_paths(name: &str, paths: &[String]) -> Result<Self, String> {
        let mut roots = Vec::new();
        for path in paths {
            let root = Place::local(crate::review::resolve(path)?);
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

/// The `count` projects opened most recently, newest first; never-opened ones go last, in
/// the order they were added.
pub fn recent(projects: &[Project], count: usize) -> Vec<&Project> {
    let mut sorted: Vec<&Project> = projects.iter().collect();
    sorted.sort_by_key(|project| std::cmp::Reverse(project.opened));
    sorted.truncate(count);
    sorted
}

pub fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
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
        let dir = std::env::var_os("ONLYDIFFS_STATE_DIR").map(PathBuf::from);
        // Tests open and create projects; without a state directory of their own they keep
        // none, rather than writing into the real one.
        #[cfg(not(test))]
        let dir = dir.or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".onlydiffs")));
        Some(Self { dir: dir? })
    }

    pub fn list(&self) -> Vec<Project> {
        self.try_list().unwrap_or_default()
    }

    /// The saved projects, each with only the folders that still exist; a project with
    /// none left is hidden but kept, in case its disk comes back. A host's folders can't
    /// be checked from here, so they are all listed.
    pub fn try_list(&self) -> io::Result<Vec<Project>> {
        Ok(self
            .saved()?
            .into_iter()
            .filter_map(|mut project| {
                // A host's folders can't be checked from here; they stay.
                project.folders.retain(|folder| folder.host.is_some() || Path::new(&folder.root).is_dir());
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
        let project = Project::named("Work", vec![Place::local(&*a), Place::local(&*b)]).unwrap();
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
        assert_eq!(removed.folders, [Place::local(&*a), Place::local(b)]);
        assert!(store.list().is_empty());
        assert!(Path::new(&a).is_dir(), "the folder itself stays");
        assert!(store.remove("Play").is_err());
    }

    #[test]
    fn a_hosts_folders_are_kept_though_they_are_not_on_this_machine() {
        let (_temp, store, _, _) = store();
        let project = Project::remote("build-box".into(), "/srv/app".into());
        store.remember(&project).unwrap();
        assert_eq!(store.list(), [project]);
        let saved = std::fs::read_to_string(store.dir.join(FILE)).unwrap();
        assert!(saved.contains("\"host\": \"build-box\""), "{saved}");
    }

    #[test]
    fn one_project_keeps_folders_from_several_machines() {
        let (_temp, store, a, _) = store();
        let folders = vec![
            Place::local(&*a),
            Place { host: Some("build-box".into()), root: "/srv/api".into() },
            Place { host: Some("gpu-box".into()), root: "/home/me/model".into() },
        ];
        let project = Project::named("Everywhere", folders.clone()).unwrap();
        store.remember(&project).unwrap();
        assert_eq!(store.list()[0].folders, folders);
        let saved = std::fs::read_to_string(store.dir.join(FILE)).unwrap();
        assert!(saved.contains(&format!("\"{a}\"")), "a local folder is a plain path: {saved}");
    }

    #[test]
    fn a_file_with_one_host_for_the_whole_project_puts_every_folder_there() {
        let (_temp, store, _, _) = store();
        std::fs::create_dir_all(&store.dir).unwrap();
        std::fs::write(
            store.dir.join(FILE),
            r#"[{"id": "1", "name": "api", "folders": ["/srv/api", "/srv/web"], "host": "build-box"}]"#,
        )
        .unwrap();
        let host = Some("build-box".to_owned());
        assert_eq!(
            store.list()[0].folders,
            [Place { host: host.clone(), root: "/srv/api".into() }, Place { host, root: "/srv/web".into() }]
        );
    }

    #[test]
    fn a_project_on_this_machine_is_saved_without_a_host() {
        let (_temp, store, a, _) = store();
        store.remember(&Project::single(a)).unwrap();
        let saved = std::fs::read_to_string(store.dir.join(FILE)).unwrap();
        assert!(!saved.contains("host"), "{saved}");
    }

    #[test]
    fn a_projects_picked_session_is_kept_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Projects { dir: dir.path().to_owned() };
        let project = Project::remote("rig".into(), "/home/me/app".into());
        store.remember(&project).unwrap();
        let file = || std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!file().contains("agent"), "nothing picked, nothing written");

        let pick = crate::agents::Pick { agent: crate::Agent::Antigravity, pid: 380041, host: Some("rig".into()) };
        store
            .edit(&project.id, |saved| {
                saved.agent = Some(pick.clone());
                Ok(())
            })
            .unwrap();
        let saved: serde_json::Value = serde_json::from_str(&file()).unwrap();
        assert_eq!(saved[0]["agent"], serde_json::json!({"agent": "antigravity", "pid": 380041, "host": "rig"}));
        assert_eq!(store.list()[0].agent, Some(pick));
    }

    #[test]
    fn the_most_recently_opened_come_first_and_the_rest_are_left_out() {
        let project = |name: &str, opened| Project { opened, ..Project::single(format!("/{name}")) };
        let projects =
            [project("a", 0), project("b", 30), project("c", 10), project("d", 0), project("e", 20)];
        let names: Vec<_> = recent(&projects, 4).iter().map(|project| project.name.as_str()).collect();
        assert_eq!(names, ["b", "e", "c", "a"]);
    }

    #[test]
    fn a_missing_folder_is_hidden_not_forgotten() {
        let (_temp, store, a, b) = store();
        store
            .remember(&Project::named("", vec![Place::local(&*a), Place::local(&*b)]).unwrap())
            .unwrap();
        std::fs::remove_dir(&b).unwrap();
        assert_eq!(store.list()[0].folders, [Place::local(&*a)]);
        assert_eq!(store.list()[0].name, "a");
        std::fs::create_dir(&b).unwrap();
        assert_eq!(store.list()[0].folders, [Place::local(a), Place::local(b)]);
    }
}
