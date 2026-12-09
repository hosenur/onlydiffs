use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use onlydiffs_core::contract::{FileChange, RepoDiff};
use onlydiffs_core::error::AppError;
use onlydiffs_core::services::repository::Repository;
use tokio::runtime::Runtime;

use crate::engine::{self, FileDiff};
use crate::syntax::{self, Highlights};

pub fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::new().expect("start the repository runtime"))
}

/// The largest file read whole off a host for the unchanged-file view: the same cap the
/// diff puts on a working-tree file.
const MAX_REMOTE_FILE: u64 = 64 * 1024 * 1024;

/// Where a repository is: a root, on this machine or on an SSH host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The SSH alias the repository is on; `None` for this machine.
    pub host: Option<String>,
    /// The root, as that machine writes it.
    pub root: String,
}

/// Saved as a plain path for this machine, and as `{"host", "path"}` for a host's, so a
/// projects file with only local folders reads the same as before hosts existed.
impl serde::Serialize for Place {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        match &self.host {
            None => serializer.serialize_str(&self.root),
            Some(host) => {
                let mut place = serializer.serialize_struct("Place", 2)?;
                place.serialize_field("host", host)?;
                place.serialize_field("path", &self.root)?;
                place.end()
            }
        }
    }
}

impl<'de> serde::Deserialize<'de> for Place {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Local(String),
            Remote { host: String, path: String },
        }
        Ok(match Stored::deserialize(deserializer)? {
            Stored::Local(root) => Self { host: None, root },
            Stored::Remote { host, path } => Self { host: Some(host), root: path },
        })
    }
}

impl Place {
    pub fn local(root: impl Into<String>) -> Self {
        Self { host: None, root: root.into() }
    }

    /// The repository, dialling its host first when it is on one that isn't connected.
    pub async fn repository(&self) -> Result<Repository, AppError> {
        match &self.host {
            None => Ok(Repository::local(PathBuf::from(&self.root))),
            Some(host) => crate::ssh::hosts().repository(host, &self.root).await,
        }
    }

    /// How the root is shown: `build-box:/srv/app` for a host's.
    pub fn display(&self) -> String {
        display(self.host.as_deref(), &self.root)
    }
}

/// `root` with its machine's home directory written `~`. This Mac's is `HOME`; a host's is
/// what it reported while connected, else the usual `/home/name`, `/Users/name` or `/root`
/// the path starts with, so it reads the same before the host is reached.
pub fn short_path(host: Option<&str>, root: &str) -> String {
    let home = match host {
        None => std::env::var("HOME").ok(),
        Some(host) => crate::ssh::hosts().home(host).or_else(|| usual_home(root)),
    };
    shorten(root, home.as_deref())
}

fn shorten(root: &str, home: Option<&str>) -> String {
    let Some(home) = home.map(|home| home.trim_end_matches('/')).filter(|home| !home.is_empty()) else {
        return root.to_owned();
    };
    if root == home {
        return "~".to_owned();
    }
    match root.strip_prefix(home).and_then(|rest| rest.strip_prefix('/')) {
        Some(rest) => format!("~/{rest}"),
        None => root.to_owned(),
    }
}

/// The home directory a path is in, by where Linux and macOS put them.
fn usual_home(root: &str) -> Option<String> {
    if root == "/root" || root.starts_with("/root/") {
        return Some("/root".to_owned());
    }
    ["/home/", "/Users/"].into_iter().find_map(|base| {
        let name = root.strip_prefix(base)?.split('/').next()?;
        (!name.is_empty()).then(|| format!("{base}{name}"))
    })
}

/// A root as it is shown, with its host when it has one.
pub fn display(host: Option<&str>, root: &str) -> String {
    match host {
        Some(host) => format!("{host}:{root}"),
        None => root.to_owned(),
    }
}

/// The repository root at or above `path` on `host`, where `~` is the host's home.
pub async fn resolve_remote(host: &str, path: &str) -> Result<String, AppError> {
    let path = path.trim();
    if path.is_empty() {
        return Err(AppError::InvalidProject("Enter a path on the host.".into()));
    }
    // The connection first: it is what knows the host's home directory.
    let probe = crate::ssh::hosts().repository(host, "/").await?;
    let home = crate::ssh::hosts().home(host).unwrap_or_default();
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
        _ if path.starts_with('/') => path.to_owned(),
        // Relative, like ssh and scp read it: from the home directory.
        _ => format!("{}/{path}", home.trim_end_matches('/')),
    };
    probe.resolve_repository(&path).await?.ok_or_else(|| {
        AppError::InvalidProject(format!("Not a Git repository on {host}: {path}"))
    })
}

fn said(error: AppError) -> String {
    error.message().to_owned()
}

pub fn resolve(path: &str) -> Result<String, String> {
    let path = path.trim();
    let path = if path == "~" || path.starts_with("~/") {
        let home = std::env::var_os("HOME").ok_or("Couldn't find your home directory.")?;
        PathBuf::from(home).join(path.trim_start_matches('~').trim_start_matches('/'))
    } else {
        PathBuf::from(path)
    };
    if !path.is_dir() {
        return Err(format!("Folder not found: {}", path.display()));
    }
    runtime().block_on(async {
        let root = Repository::local(path.clone())
            .git(&["rev-parse", "--show-toplevel"])
            .await
            .map_err(|error| format!("{}: {}", path.display(), error.message()))?;
        Ok(root.trim_end_matches(['\n', '\r']).to_owned())
    })
}

pub fn load_repo(place: &Place) -> Result<RepoDiff, String> {
    runtime().block_on(async { place.repository().await?.diff().await }).map_err(said)
}

/// A text diff, with each side highlighted whole so a line inside a block comment or a
/// string is coloured as part of it.
pub struct Text {
    pub diff: FileDiff,
    pub old: Option<Arc<Highlights>>,
    pub new: Option<Arc<Highlights>>,
}

impl std::ops::Deref for Text {
    type Target = FileDiff;

    fn deref(&self) -> &FileDiff {
        &self.diff
    }
}

pub enum Patch {
    Text(Text),
    Binary,
}

impl Patch {
    /// A diff drawn without syntax colours.
    pub fn plain(diff: FileDiff) -> Self {
        Self::Text(Text {
            diff,
            old: None,
            new: None,
        })
    }
}

/// Every file in the repository, tracked or untracked, minus what `.gitignore` leaves out.
pub fn list_files(place: &Place) -> Result<Vec<String>, String> {
    runtime()
        .block_on(async {
            onlydiffs_core::services::file_tree::list_files(&place.repository().await?).await
        })
        .map_err(said)
}

/// An unchanged file whole, every line numbered and highlighted, as the working tree has it.
pub fn load_unchanged(place: &Place, path: &str) -> Result<Patch, String> {
    let bytes = match &place.host {
        None => std::fs::read(Path::new(&place.root).join(path))
            .map_err(|error| format!("Couldn't read {path}: {error}"))?,
        Some(_) => runtime()
            .block_on(async {
                place.repository().await?.read_file(Path::new(path), MAX_REMOTE_FILE).await
            })
            .map_err(|error| format!("Couldn't read {path}: {}", error.message()))?,
    };
    if bytes.contains(&0) {
        return Ok(Patch::Binary);
    }
    let Ok(text) = String::from_utf8(bytes) else { return Ok(Patch::Binary) };
    let highlights = syntax::highlight(path, &text);
    Ok(Patch::Text(Text { diff: engine::plain(&text), old: highlights.clone(), new: highlights }))
}

pub fn load_patch(place: &Place, file: &FileChange) -> Result<Patch, String> {
    if let Some(error) = &file.error {
        return Err(error.clone());
    }
    if file.binary {
        return Ok(Patch::Binary);
    }

    let contents = runtime()
        .block_on(async {
            place
                .repository()
                .await?
                .file_contents(&file.path, file.old_path.as_deref(), file.status, file.staged)
                .await
        })
        .map_err(said)?;
    let old = contents.old_contents.as_deref().unwrap_or_default();
    let new = contents.new_contents.as_deref().unwrap_or_default();
    let old_path = file.old_path.as_deref().unwrap_or(&file.path);
    Ok(Patch::Text(Text {
        diff: engine::diff_texts(old, new, engine::CONTEXT_LINES),
        old: syntax::highlight(old_path, old),
        new: syntax::highlight(&file.path, new),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn a_home_directory_is_written_as_a_tilde_and_nothing_else_is() {
        let home = Some("/Users/me");
        assert_eq!(shorten("/Users/me/code/app", home), "~/code/app");
        assert_eq!(shorten("/Users/me", home), "~");
        assert_eq!(shorten("/Users/me/app", Some("/Users/me/")), "~/app", "a home given with a trailing slash");
        assert_eq!(shorten("/Users/meadow/app", home), "/Users/meadow/app", "a longer name isn't the same home");
        assert_eq!(shorten("/srv/app", home), "/srv/app");
        assert_eq!(shorten("/srv/app", None), "/srv/app");
    }

    #[test]
    fn a_hosts_home_is_recognised_before_it_is_connected() {
        assert_eq!(usual_home("/home/hosenur/Lab/app").as_deref(), Some("/home/hosenur"));
        assert_eq!(usual_home("/Users/me/code").as_deref(), Some("/Users/me"));
        assert_eq!(usual_home("/root/app").as_deref(), Some("/root"));
        assert_eq!(usual_home("/srv/app"), None);
        assert_eq!(usual_home("/home/"), None);
    }

    #[test]
    fn staged_and_unstaged_rows_compare_different_snapshots() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(output.status.success(), "{:?}: {:?}", args, output);
        };
        git(&["init", "-q"]);
        fs::write(root.join("notes.txt"), "original\n").unwrap();
        git(&["add", "notes.txt"]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "initial",
        ]);
        fs::write(root.join("notes.txt"), "indexed\n").unwrap();
        git(&["add", "notes.txt"]);
        fs::write(root.join("notes.txt"), "working\n").unwrap();
        fs::create_dir(root.join("nested")).unwrap();

        let root = resolve(root.join("nested").to_str().unwrap()).unwrap();
        let place = Place::local(root);
        let repo = load_repo(&place).unwrap();
        assert_eq!(repo.files.len(), 2);
        for (staged, removed, added) in
            [(true, "original", "indexed"), (false, "indexed", "working")]
        {
            let file = repo.files.iter().find(|f| f.staged == staged).unwrap();
            let Patch::Text(diff) = load_patch(&place, file).unwrap() else {
                panic!("expected a text diff");
            };
            let lines: Vec<_> = diff
                .rows
                .iter()
                .filter_map(|row| match row {
                    engine::Row::Line(line) => Some(line.text.as_str()),
                    engine::Row::Fold { .. } => None,
                })
                .collect();
            assert_eq!(lines, [removed, added]);
        }
    }
}
