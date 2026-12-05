use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use onlydiffs_core::contract::{FileChange, RepoDiff};
use onlydiffs_core::services::repository::Repository;
use tokio::runtime::Runtime;

use crate::engine::{self, FileDiff};
use crate::syntax::{self, Highlights};

pub fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::new().expect("start the repository runtime"))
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

pub fn load_repo(root: &str) -> Result<RepoDiff, String> {
    runtime()
        .block_on(Repository::local(PathBuf::from(root)).diff())
        .map_err(|error| error.message().to_owned())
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

pub fn load_patch(root: &Path, file: &FileChange) -> Result<Patch, String> {
    if let Some(error) = &file.error {
        return Err(error.clone());
    }
    if file.binary {
        return Ok(Patch::Binary);
    }

    let contents = runtime()
        .block_on(Repository::local(root.to_owned()).file_contents(
            &file.path,
            file.old_path.as_deref(),
            file.status,
            file.staged,
        ))
        .map_err(|error| error.message().to_owned())?;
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
        let repo = load_repo(&root).unwrap();
        assert_eq!(repo.files.len(), 2);
        for (staged, removed, added) in
            [(true, "original", "indexed"), (false, "indexed", "working")]
        {
            let file = repo.files.iter().find(|f| f.staged == staged).unwrap();
            let Patch::Text(diff) = load_patch(Path::new(&repo.repo_path), file).unwrap() else {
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
