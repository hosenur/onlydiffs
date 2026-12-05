//! Accept: the file is reviewed, so it goes into git's staging area. Accepting a staged row
//! takes it back out. Each file's title bar has the button, so there's never a doubt which
//! file it applies to; there's deliberately no keyboard shortcut, which with several panes
//! open could hit the wrong one.

use std::path::Path;
use std::process::Command;

use onlydiffs_core::contract::FileChange;
use onlydiffs_core::services::{diff, repository::Repository};

use crate::State;

impl State {
    /// Accepts the file row `file_id`, or un-accepts it when it's already staged.
    pub fn toggle_accept(&mut self, file_id: &str) {
        let (Some(repo), None) = (&self.repo, &self.accepting) else { return };
        let Some(file) = repo.files.iter().find(|file| file.id == file_id).cloned() else { return };
        self.accepting = Some(file.id.clone());
        self.accepts.request((repo.repo_path.clone(), file), |(root, file)| {
            if file.staged { unstage(Path::new(&root), &file) } else { stage(&root, &file) }
        });
    }

    /// Takes a finished accept; true when something changed.
    pub fn poll_accept(&mut self) -> bool {
        let Some(result) = self.accepts.take() else { return false };
        self.accepting = None;
        match result {
            Ok(()) => self.refresh(),
            Err(error) => self.error = Some(error),
        }
        true
    }
}

fn stage(root: &str, file: &FileChange) -> Result<(), String> {
    let repo = Repository::local(root.into());
    crate::review::runtime()
        .block_on(diff::stage_file(&repo, &file.path, file.old_path.as_deref()))
        .map_err(|error| format!("Couldn't accept {}: {}", file.path, error.message()))
}

/// `git reset` rather than `git restore --staged`, so it works before the first commit too.
fn unstage(root: &Path, file: &FileChange) -> Result<(), String> {
    let mut command = Command::new("git");
    command.arg("-C").arg(root).args(["reset", "-q", "--", &file.path]);
    if let Some(old) = file.old_path.as_deref().filter(|old| *old != file.path) {
        command.arg(old);
    }
    let output = command.output().map_err(|e| format!("Couldn't run git: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("Couldn't un-accept {}: {}", file.path, String::from_utf8_lossy(&output.stderr).trim()))
    }
}

/// The row now showing `id`'s file: the same row, or after an accept the same path on the
/// other side of the index.
pub fn follow<'a>(files: &'a [FileChange], id: &str, path: &str) -> Option<&'a FileChange> {
    files.iter().find(|file| file.id == id).or_else(|| files.iter().find(|file| file.path == path))
}
