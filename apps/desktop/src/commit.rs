//! Commit the index by default. Adding all remaining changes requires an explicit choice.

use std::time::{Duration, Instant};

use rune::TextEdit;

use crate::State;
use crate::review::Place;

/// How long the toolbar keeps the outcome up.
const NOTE_FOR: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Staged,
    All,
}

/// The dialog that asks for a commit message and makes the scope explicit.
pub struct Dialog {
    pub message: TextEdit,
    pub mode: Mode,
    place: Place,
    pub error: Option<String>,
}

/// What a commit attempt did, for the toolbar.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A composer message went to this session.
    Sent(String),
    /// The app committed; the short hash and the message's first line.
    Committed { hash: String, subject: String },
}

pub struct Done {
    place: Place,
    result: Result<Outcome, String>,
}

impl State {
    pub fn has_staged_changes(&self) -> bool {
        self.repo.as_ref().is_some_and(|repo| repo.files.iter().any(|file| file.staged))
    }

    pub fn commit(&mut self) {
        self.open_commit_dialog(Mode::Staged);
    }

    pub fn commit_all_changes(&mut self) {
        self.open_commit_dialog(Mode::All);
    }

    pub fn open_commit_dialog(&mut self, mode: Mode) {
        let Some(place) = self.place() else { return };
        if self.committing || self.accepting.is_some() {
            return;
        }
        self.palette = None;
        if let Some(dialog) = self.commit_dialog.as_mut().filter(|dialog| dialog.place == place) {
            dialog.mode = mode;
            dialog.error = None;
        } else {
            self.commit_dialog = Some(Dialog { message: TextEdit::new(""), mode, place, error: None });
        }
    }

    pub fn close_commit_dialog(&mut self) {
        if !self.committing {
            self.commit_dialog = None;
        }
    }

    pub fn commit_with_message(&mut self) {
        let Some(place) = self.place() else { return };
        let staged = self.has_staged_changes();
        let Some(dialog) = &mut self.commit_dialog else { return };
        if self.committing || self.accepting.is_some() || dialog.place != place {
            return;
        }
        if dialog.mode == Mode::Staged && !staged {
            dialog.error = Some("Nothing staged. Accept the files you want to commit first.".into());
            return;
        }
        let message = dialog.message.text.trim().to_owned();
        if message.is_empty() {
            dialog.error = Some("Write a commit message first.".into());
            return;
        }
        dialog.error = None;
        self.committing = true;
        self.commit_jobs.request((place, message, dialog.mode), |(place, message, mode)| {
            let result = commit_on(&place, &message, mode);
            Done { place, result }
        });
    }

    /// Takes a finished attempt; true when something changed.
    pub fn poll_commit(&mut self) -> bool {
        let mut changed = false;
        if let Some(done) = self.commit_jobs.take() {
            self.committing = false;
            match done.result {
                Ok(outcome) => {
                    self.commit_dialog = None;
                    self.note(Ok(outcome));
                    if self.place().as_ref() == Some(&done.place) {
                        self.refresh();
                    }
                }
                Err(error) => match &mut self.commit_dialog {
                    Some(dialog) => dialog.error = Some(error),
                    None => self.note(Err(error)),
                },
            }
            changed = true;
        }
        if self.commit_note.as_ref().is_some_and(|(_, at)| at.elapsed() >= NOTE_FOR) {
            self.commit_note = None;
            changed = true;
        }
        changed
    }

    /// Puts the outcome in the toolbar and wakes the window to take it down again.
    pub fn note(&mut self, outcome: Result<Outcome, String>) {
        self.commit_note = Some((outcome, Instant::now()));
        if let Some(waker) = self.waker.clone() {
            std::thread::spawn(move || {
                std::thread::sleep(NOTE_FOR);
                waker();
            });
        }
    }
}

/// Use the same Git operations locally and over SSH. No other agent can change the scope.
fn commit_on(place: &Place, message: &str, mode: Mode) -> Result<Outcome, String> {
    let head = crate::review::runtime()
        .block_on(async {
            let repo = place.repository().await?;
            if mode == Mode::All {
                return repo.commit_all(message).await;
            }
            repo.git(&["commit", "-m", message]).await?;
            repo.git(&["log", "-1", "--pretty=%h %s"]).await.map(|head| head.trim().to_owned())
        })
        .map_err(|error| format!("Couldn't commit: {}", error.message()))?;
    // `abc1234 Subject`, as `git log -1 --pretty='%h %s'` prints it.
    let (hash, subject) = head.split_once(' ').unwrap_or((head.as_str(), ""));
    Ok(Outcome::Committed { hash: hash.to_owned(), subject: subject.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, process::Command};

    fn run(root: &Path, args: &[&str]) {
        assert!(Command::new("git").arg("-C").arg(root).args(args).status().unwrap().success());
    }

    #[test]
    fn commits_every_change_with_the_message() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        run(root, &["init", "-q"]);
        run(root, &["config", "user.email", "test@example.com"]);
        run(root, &["config", "user.name", "Test"]);
        std::fs::write(root.join("a.txt"), "a").unwrap();
        run(root, &["add", "a.txt"]);
        run(root, &["commit", "-qm", "first"]);
        std::fs::write(root.join("a.txt"), "changed").unwrap();
        std::fs::write(root.join("new.txt"), "new").unwrap();

        let place = Place::local(root.to_string_lossy().into_owned());
        let outcome = commit_on(&place, "Change a, add new\n\nBody", Mode::All).unwrap();
        let Outcome::Committed { hash, subject } = outcome else { panic!("committed") };
        assert_eq!(subject, "Change a, add new");
        assert!(!hash.is_empty());
        let status = Command::new("git").arg("-C").arg(root).args(["status", "--porcelain"]).output().unwrap();
        assert!(status.stdout.is_empty(), "everything is committed");

        assert!(commit_on(&place, "nothing", Mode::All).is_err());
    }

    #[test]
    fn staged_commit_leaves_unstaged_edits_and_untracked_files_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        run(root, &["init", "-q"]);
        run(root, &["config", "user.email", "test@example.com"]);
        run(root, &["config", "user.name", "Test"]);
        std::fs::write(root.join("both.txt"), "original").unwrap();
        run(root, &["add", "both.txt"]);
        run(root, &["commit", "-qm", "first"]);
        std::fs::write(root.join("both.txt"), "staged").unwrap();
        run(root, &["add", "both.txt"]);
        std::fs::write(root.join("both.txt"), "edited again").unwrap();
        std::fs::write(root.join("untracked.txt"), "not part of this commit").unwrap();

        let place = Place::local(root.to_string_lossy().into_owned());
        commit_on(&place, "Only staged", Mode::Staged).unwrap();
        let git = |args: &[&str]| Command::new("git").arg("-C").arg(root).args(args).output().unwrap().stdout;
        assert_eq!(git(&["show", "HEAD:both.txt"]), b"staged");
        assert_eq!(git(&["status", "--porcelain"]), b" M both.txt\n?? untracked.txt\n");
        assert!(commit_on(&place, "No staged files", Mode::Staged).is_err());
    }
}
