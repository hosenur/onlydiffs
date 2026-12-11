//! Accept stages the selected change. Staged rows have a separate Unstage action.

use onlydiffs_core::contract::FileChange;

use crate::State;
use crate::review::Place;

pub struct Done {
    place: Place,
    project: Option<String>,
    accepted: Option<String>,
    result: Result<(), String>,
}

impl State {
    /// Stages the file row `file_id`, or unstages it when it's already in the index.
    pub fn toggle_accept(&mut self, file_id: &str) {
        let (Some(repo), Some(place), None) = (&self.repo, self.place(), &self.accepting) else { return };
        if self.committing {
            return;
        }
        let Some(file) = repo.files.iter().find(|file| file.id == file_id).cloned() else { return };
        self.accepting = Some(file.id.clone());
        let project = self.active_project.clone();
        self.accepts.request((place, file, project), |(place, file, project)| {
            let result = if file.staged { unstage(&place, &file) } else { stage(&place, &file) };
            Done { place, project, accepted: (!file.staged).then_some(file.path), result }
        });
    }

    /// Takes a finished accept; true when something changed.
    pub fn poll_accept(&mut self) -> bool {
        let Some(done) = self.accepts.take() else { return false };
        self.accepting = None;
        match done.result {
            Ok(()) => {
                if let Some(path) = done.accepted {
                    if let Some(verdicts) = done.project.as_deref().and_then(|project| self.verdicts.folder_mut(project, &done.place))
                        && verdicts.remove(&path).is_some()
                    {
                        self.save_verdicts();
                    }
                    if self.place().as_ref() == Some(&done.place) {
                        let panes: Vec<_> = self.panes.iter()
                            .filter(|pane| pane.path == path && pane.file_id.starts_with("unstaged:"))
                            .map(|pane| pane.id).collect();
                        for id in panes {
                            self.close_pane(id);
                        }
                    }
                }
                if self.place().as_ref() == Some(&done.place) {
                    self.refresh();
                }
            }
            Err(error) => self.error = Some(error),
        }
        true
    }
}

fn stage(place: &Place, file: &FileChange) -> Result<(), String> {
    crate::review::runtime()
        .block_on(async {
            place.repository().await?.stage_file(&file.path, file.old_path.as_deref()).await
        })
        .map_err(|error| format!("Couldn't accept {}: {}", file.path, error.message()))
}

/// `git reset` rather than `git restore --staged`, so it works before the first commit too.
fn unstage(place: &Place, file: &FileChange) -> Result<(), String> {
    let mut args = vec!["--literal-pathspecs", "reset", "-q", "--", file.path.as_str()];
    if let Some(old) = file.old_path.as_deref().filter(|old| *old != file.path) {
        args.push(old);
    }
    crate::review::runtime()
        .block_on(async { place.repository().await?.git(&args).await })
        .map(drop)
        .map_err(|error| format!("Couldn't unstage {}: {}", file.path, error.message()))
}

/// The row now showing `id`'s file: the same row, or after an accept the same path on the
/// other side of the index.
pub fn follow<'a>(files: &'a [FileChange], id: &str, path: &str) -> Option<&'a FileChange> {
    files.iter().find(|file| file.id == id).or_else(|| files.iter().find(|file| file.path == path))
}
