//! Accept: the file is reviewed, so it goes into git's staging area. Accepting a staged row
//! takes it back out. Each file's title bar has the button, so there's never a doubt which
//! file it applies to; there's deliberately no keyboard shortcut, which with several panes
//! open could hit the wrong one.

use onlydiffs_core::contract::FileChange;
use onlydiffs_core::services::diff;

use crate::State;
use crate::review::Place;

impl State {
    /// Accepts the file row `file_id`, or un-accepts it when it's already staged.
    pub fn toggle_accept(&mut self, file_id: &str) {
        let (Some(repo), Some(place), None) = (&self.repo, self.place(), &self.accepting) else { return };
        let Some(file) = repo.files.iter().find(|file| file.id == file_id).cloned() else { return };
        self.accepting = Some(file.id.clone());
        // Accepting closes the file's extra panes once it's staged; taking it back doesn't.
        self.close_on_accept = (!file.staged).then(|| file.path.clone());
        self.accepts.request((place, file), |(place, file)| {
            if file.staged { unstage(&place, &file) } else { stage(&place, &file) }
        });
    }

    /// Takes a finished accept; true when something changed.
    pub fn poll_accept(&mut self) -> bool {
        let Some(result) = self.accepts.take() else { return false };
        self.accepting = None;
        let accepted = self.close_on_accept.take();
        match result {
            Ok(()) => {
                if let Some(path) = accepted {
                    let done: Vec<u64> =
                        self.panes.iter().filter(|pane| pane.path == path).map(|pane| pane.id).collect();
                    for id in done {
                        self.close_pane(id);
                    }
                }
                self.refresh();
            }
            Err(error) => self.error = Some(error),
        }
        true
    }
}

fn stage(place: &Place, file: &FileChange) -> Result<(), String> {
    crate::review::runtime()
        .block_on(async {
            diff::stage_file(&place.repository().await?, &file.path, file.old_path.as_deref()).await
        })
        .map_err(|error| format!("Couldn't accept {}: {}", file.path, error.message()))
}

/// `git reset` rather than `git restore --staged`, so it works before the first commit too.
fn unstage(place: &Place, file: &FileChange) -> Result<(), String> {
    let mut args = vec!["reset", "-q", "--", file.path.as_str()];
    if let Some(old) = file.old_path.as_deref().filter(|old| *old != file.path) {
        args.push(old);
    }
    crate::review::runtime()
        .block_on(async { place.repository().await?.git(&args).await })
        .map(drop)
        .map_err(|error| format!("Couldn't un-accept {}: {}", file.path, error.message()))
}

/// The row now showing `id`'s file: the same row, or after an accept the same path on the
/// other side of the index.
pub fn follow<'a>(files: &'a [FileChange], id: &str, path: &str) -> Option<&'a FileChange> {
    files.iter().find(|file| file.id == id).or_else(|| files.iter().find(|file| file.path == path))
}
