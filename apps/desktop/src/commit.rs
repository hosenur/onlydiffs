//! Commit: hands the whole working tree to a commit.
//!
//! With a Claude session connected, the app asks it to stage everything and commit with a
//! message that says what changed: the agent knows why it made the changes, so it writes the
//! better message. With none, a small dialog asks for the message and the app runs
//! `git add -A` and `git commit` itself.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use rune::{PopupItem, PopupMenu, TextEdit, Tx};

use crate::agents::{self, SessionChoice};
use crate::State;
use crate::review::Place;

/// How long the toolbar keeps the outcome up.
const NOTE_FOR: Duration = Duration::from_secs(8);

/// The dialog shown when no agent can take the commit.
pub struct Dialog {
    pub message: TextEdit,
    /// Why the dialog is up instead of an agent doing it, when an agent was tried.
    pub reason: Option<String>,
    pub error: Option<String>,
}

/// What a commit attempt did, for the toolbar.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A composer message went to this session.
    Sent(String),
    /// Claude was asked; the commit is its to make.
    Asked(String),
    /// The app committed; the short hash and the message's first line.
    Committed { hash: String, subject: String },
}

pub enum Done {
    Asked(Result<String, String>),
    Committed(Result<Outcome, String>),
}

/// What the agent is asked to do. The repository is named in full, since the session may be
/// working in another folder.
pub fn request(root: &str) -> String {
    format!(
        "Please commit all the current changes in {root}: stage everything (`git add -A`), \
         including files you didn't change, and commit with a meaningful message that says \
         what changed and why. Don't push."
    )
}

impl State {
    /// The Commit button: Claude when one is connected (asking which when several are), the
    /// dialog otherwise.
    pub fn commit(&mut self, tx: &mut Tx) {
        if self.committing || self.repo.is_none() {
            return;
        }
        if let Some(target) = self.target().cloned() {
            self.ask_to_commit(target);
            return;
        }
        let ready: Vec<SessionChoice> = self.ready_sessions().into_iter().cloned().collect();
        if ready.is_empty() {
            self.open_commit_dialog(None);
            return;
        }
        let mut menu = PopupMenu::new();
        for (index, choice) in ready.iter().enumerate() {
            menu = menu.item(PopupItem::new(
                index.to_string(),
                format!("Ask {} to commit", crate::view::session_name(choice)),
            ));
        }
        menu = menu.separator().item(PopupItem::new("myself", "Write the message myself…"));
        tx.popup_menu(menu, "commit", move |s: &mut State, picked, _| match picked {
            Some("myself") => s.open_commit_dialog(None),
            Some(index) => {
                if let Some(choice) = index.parse::<usize>().ok().and_then(|index| ready.get(index)) {
                    s.choose(crate::agents::Pick::of(choice));
                    s.ask_to_commit(choice.clone());
                }
            }
            None => {}
        });
    }

    fn ask_to_commit(&mut self, choice: SessionChoice) {
        let Some(repo) = &self.repo else { return };
        let message = request(&repo.repo_path);
        self.committing = true;
        self.commit_note = None;
        self.commit_jobs.request((choice, message), |(choice, message)| {
            Done::Asked(crate::review::runtime().block_on(agents::deliver_choice(&choice, &message)))
        });
    }

    pub fn open_commit_dialog(&mut self, reason: Option<String>) {
        self.palette = None;
        self.commit_dialog = Some(Dialog { message: TextEdit::new(""), reason, error: None });
    }

    pub fn close_commit_dialog(&mut self) {
        self.commit_dialog = None;
    }

    /// The dialog's Commit: everything, with the message typed.
    pub fn commit_with_message(&mut self) {
        let (Some(dialog), Some(_)) = (&mut self.commit_dialog, &self.repo) else { return };
        if self.committing {
            return;
        }
        let message = dialog.message.text.trim().to_owned();
        if message.is_empty() {
            dialog.error = Some("Write a commit message first.".into());
            return;
        }
        dialog.error = None;
        let Some(place) = self.place() else { return };
        self.committing = true;
        self.commit_jobs.request((place, message), |(place, message)| {
            Done::Committed(commit_on(&place, &message))
        });
    }

    /// Takes a finished attempt; true when something changed.
    pub fn poll_commit(&mut self) -> bool {
        let mut changed = false;
        if let Some(done) = self.commit_jobs.take() {
            self.committing = false;
            match done {
                Done::Asked(Ok(to)) => self.note(Ok(Outcome::Asked(to))),
                // The agent didn't take it: the user can still commit by hand.
                Done::Asked(Err(error)) => {
                    self.open_commit_dialog(Some(format!("Couldn't ask Claude: {error}")))
                }
                Done::Committed(Ok(outcome)) => {
                    self.commit_dialog = None;
                    self.note(Ok(outcome));
                    self.refresh();
                }
                Done::Committed(Err(error)) => match &mut self.commit_dialog {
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

/// Commits everything where the repository is: here with `commit_all`, on a host by
/// asking its agent, which does the same there.
fn commit_on(place: &Place, message: &str) -> Result<Outcome, String> {
    if place.host.is_none() {
        return commit_all(Path::new(&place.root), message);
    }
    let head = crate::review::runtime()
        .block_on(async { place.repository().await?.commit_all(message).await })
        .map_err(|error| format!("Couldn't commit: {}", error.message()))?;
    // `abc1234 Subject`, as `git log -1 --pretty='%h %s'` prints it.
    let (hash, subject) = head.split_once(' ').unwrap_or((head.as_str(), ""));
    Ok(Outcome::Committed { hash: hash.to_owned(), subject: subject.to_owned() })
}

/// `git add -A`, then `git commit` with `message`.
pub fn commit_all(root: &Path, message: &str) -> Result<Outcome, String> {
    git(root, &["add", "-A"])?;
    git(root, &["commit", "-m", message])?;
    let hash = git(root, &["rev-parse", "--short", "HEAD"])?.trim().to_owned();
    let subject = message.lines().next().unwrap_or_default().to_owned();
    Ok(Outcome::Committed { hash, subject })
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("Couldn't run git: {e}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let said = if said.trim().is_empty() { String::from_utf8_lossy(&output.stdout) } else { said };
    Err(format!("git {} failed: {}", args[0], said.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let outcome = commit_all(root, "Change a, add new\n\nBody").unwrap();
        let Outcome::Committed { hash, subject } = outcome else { panic!("committed") };
        assert_eq!(subject, "Change a, add new");
        assert!(!hash.is_empty());
        let status = Command::new("git").arg("-C").arg(root).args(["status", "--porcelain"]).output().unwrap();
        assert!(status.stdout.is_empty(), "everything is committed");

        let error = commit_all(root, "nothing").unwrap_err();
        assert!(error.starts_with("git commit failed"), "{error}");
    }

    #[test]
    fn the_request_names_the_repository() {
        let message = request("/work/app");
        assert!(message.contains("/work/app") && message.contains("git add -A"));
    }
}
