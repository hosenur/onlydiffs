//! The coding agents running in the open repository.
//!
//! On this Mac, sessions are found in its process table, sockets and CLIs, and in its
//! Rex and Herdr terminals. Remote discovery uses hosts connected through Rex or herdr-core.

pub mod claude;
pub mod codex;
pub mod herdr;
pub mod rex;
pub mod summary;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use onlydiffs_core::services::paths;
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::review::Place;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
    /// Reached through a supported terminal.
    OpenCode,
    /// Google's `agy`, reached through a supported terminal.
    Antigravity,
}

impl Agent {
    pub const ALL: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::OpenCode, Agent::Antigravity];

    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude",
            Agent::Codex => "Codex",
            Agent::OpenCode => "OpenCode",
            Agent::Antigravity => "Antigravity",
        }
    }

    fn terminal_required(self) -> String {
        format!("{} takes messages through a supported terminal such as Rex or Herdr.", self.name())
    }
}

impl From<rex::Agent> for Agent {
    fn from(agent: rex::Agent) -> Self {
        match agent {
            rex::Agent::Claude => Agent::Claude,
            rex::Agent::Codex => Agent::Codex,
            rex::Agent::OpenCode => Agent::OpenCode,
            rex::Agent::Antigravity => Agent::Antigravity,
        }
    }
}

/// What a message is about: a line in a diff, or a whole file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineReference {
    /// Repository-relative path.
    pub path: String,
    /// One-based, counted in the new version — or in the old one when
    /// `removed`, because a removed line has no number in the new file.
    /// `None` refers to the whole file.
    pub line: Option<u32>,
    /// The last line of a selection across several lines, counted like `line`.
    pub end: Option<u32>,
    pub removed: bool,
    /// The line as shown.
    pub text: String,
    /// The exact text selected, when the reference is a selection rather than a clicked line.
    pub excerpt: Option<String>,
}

impl LineReference {
    /// The whole of `path`.
    pub fn file(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            line: None,
            end: None,
            removed: false,
            text: String::new(),
            excerpt: None,
        }
    }

    pub fn is_whole_file(&self) -> bool {
        self.line.is_none()
    }

    /// `src/app.rs:42`, `src/app.rs:42 (removed)`, or `src/app.rs` for the
    /// whole file.
    pub fn label(&self) -> String {
        self.label_in(None)
    }

    /// The label with the path under `base` when there is one:
    /// `/Users/me/repo/src/app.rs:42`. A session working in another folder
    /// would read a relative path against its own.
    pub fn label_in(&self, base: Option<&Path>) -> String {
        let path = match base {
            Some(base) => base.join(&self.path).display().to_string(),
            None => self.path.clone(),
        };
        let Some(line) = self.line else {
            return path;
        };
        let at = match self.end.filter(|end| *end != line) {
            Some(end) => format!("{path}:{line}-{end}"),
            None => format!("{path}:{line}"),
        };
        if self.removed {
            format!("{at} (removed)")
        } else {
            at
        }
    }
}

/// One piece of a composed message: what the user typed, or a reference where they put it.
#[derive(Clone, Copy, Debug)]
pub enum Part<'a> {
    Text(&'a str),
    Reference(&'a LineReference),
}

/// The text an agent receives: the message as written, each reference at its place as its
/// label (`src/app.rs:42`), so "replace this with that" keeps its order. A reference that
/// needs more than a line number (a selection, quoted exactly; a removed line, whose number
/// alone would be read against the current file) is marked `[1]`, `[2]`… and spelled out
/// below the message in the same order.
///
/// `base` is the repository's root, given when the session works somewhere else, so paths
/// arrive in full.
pub fn compose_message(parts: &[Part], base: Option<&Path>) -> String {
    let mut message = String::new();
    let mut notes = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) => message.push_str(text),
            Part::Reference(reference) => {
                let label = reference.label_in(base);
                message.push_str(&label);
                if let Some(note) = note(reference, &label) {
                    notes.push(note);
                    message.push_str(&format!(" [{}]", notes.len()));
                }
            }
        }
    }
    // One space between words however the pills and typing met.
    let mut message = message.split(' ').filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    for (index, note) in notes.iter().enumerate() {
        message.push_str(&format!("\n\n[{}] {note}", index + 1));
    }
    message
}

/// What a reference's label alone can't say.
fn note(reference: &LineReference, label: &str) -> Option<String> {
    let line = reference.line?;
    match (&reference.excerpt, reference.removed) {
        (Some(excerpt), removed) => {
            let quoted: Vec<String> = excerpt.lines().map(|line| format!("    {line}")).collect();
            Some(format!(
                "{label}{}, selected:\n{}",
                if removed { ", removed in this change and numbered in the version before" } else { "" },
                quoted.join("\n")
            ))
        }
        (None, true) => {
            let text = reference.text.trim();
            Some(format!(
                "{label}: removed in this change. {line} is its number in the version before, and it read:\n    {}",
                if text.is_empty() { "(an empty line)" } else { text }
            ))
        }
        (None, false) => None,
    }
}

/// The session picked to take a project's messages, kept with the project so it is picked
/// again after a restart. It names one process: the same agent, pid and machine. Once that
/// process is gone the pick matches nothing, and messages go nowhere until another is picked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub agent: Agent,
    pub pid: u32,
    /// The SSH host it runs on; `None` for this Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

impl Pick {
    pub fn of(choice: &SessionChoice) -> Self {
        Self { agent: choice.tie.agent, pid: choice.tie.pid, host: choice.tie.host.clone() }
    }

    /// Whether `choice` is the session picked.
    pub fn is(&self, choice: &SessionChoice) -> bool {
        self.agent == choice.tie.agent && self.pid == choice.tie.pid && self.host == choice.tie.host
    }
}

/// A session in another folder that a window has been tied to: its messages
/// go there instead of to sessions in the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tie {
    pub agent: Agent,
    pub pid: u32,
    /// On the SSH host this names; `None` for this Mac.
    pub cwd: PathBuf,
    /// The session's name (Claude) or the start of its conversation (Codex).
    pub title: Option<String>,
    /// The SSH host it runs on, by the alias its project uses; `None` for this Mac.
    pub host: Option<String>,
}

impl Tie {
    /// `~/Developer/other`, or `~/app on build-box`, for showing.
    pub fn folder(&self) -> String {
        let path = crate::review::short_path(self.host.as_deref(), &self.cwd.to_string_lossy());
        match &self.host {
            Some(host) => format!("{path} on {host}"),
            None => path,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SessionChoice {
    pub tie: Tie,
    /// Why this detected session cannot take a message yet.
    pub unavailable: Option<&'static str>,
    /// Its onlydiffs channel is up: the message is handed over and acknowledged.
    pub channel: bool,
    /// The Rex pane it runs in, where a message can be typed instead.
    pub rex: Option<rex::Pane>,
    /// The Herdr terminal it runs in, where a message can be submitted instead.
    pub herdr: Option<herdr::Target>,
}

impl SessionChoice {
    /// How a message would get there, for showing.
    pub fn route(&self) -> &'static str {
        if self.channel {
            "channel"
        } else if self.rex.is_some() {
            "Rex"
        } else if self.herdr.is_some() {
            "Herdr"
        } else {
            "none"
        }
    }
}

/// Whether `cwd` is one of `folders` or inside one. No folders means anywhere.
fn in_folders(cwd: &Path, folders: &[PathBuf]) -> bool {
    folders.is_empty()
        || folders
            .iter()
            .any(|folder| paths::is_within(&paths::normalize(cwd), &paths::normalize(folder)))
}

/// The sessions working in `folders` (or in a folder below one), on whichever machine each
/// folder is, reachable or not, each agent newest first. With no folders, every reachable
/// session on this Mac.
pub async fn session_choices(folders: &[Place]) -> Vec<SessionChoice> {
    let here: Vec<PathBuf> =
        folders.iter().filter(|folder| folder.host.is_none()).map(|folder| PathBuf::from(&folder.root)).collect();
    let mut hosts: Vec<&str> = folders.iter().filter_map(|folder| folder.host.as_deref()).collect();
    hosts.sort_unstable();
    hosts.dedup();
    // A project only on hosts has nothing to look for here: no folders would mean anywhere.
    let local = async {
        if folders.is_empty() || !here.is_empty() { local_choices(&here).await } else { Vec::new() }
    };
    let remote = async {
        let mut found = Vec::new();
        for host in hosts {
            let roots: Vec<PathBuf> = folders
                .iter()
                .filter(|folder| folder.host.as_deref() == Some(host))
                .map(|folder| PathBuf::from(&folder.root))
                .collect();
            found.extend(host_choices(host, &roots).await);
        }
        found
    };
    let (mut choices, remote, herdr) = tokio::join!(local, remote, herdr::discover(folders));
    choices.extend(remote);
    for choice in herdr {
        merge_herdr(&mut choices, choice);
    }
    if folders.is_empty() {
        choices.retain(|choice| choice.unavailable.is_none());
    }
    choices
}

fn merge_herdr(choices: &mut Vec<SessionChoice>, choice: SessionChoice) {
    if let Some(existing) = choices.iter_mut().find(|existing| Pick::of(existing).is(&choice)) {
        // Two detectors can find the same process. Keep existing channel/Rex delivery
        // and prefer a ready Herdr route if more than one endpoint reports the process.
        if existing.herdr.is_none() || (existing.unavailable.is_some() && choice.unavailable.is_none()) {
            existing.herdr = choice.herdr;
            if !existing.channel && existing.rex.is_none() {
                existing.unavailable = choice.unavailable;
                // Channel discovery may report the directory the agent started in,
                // rather than where Herdr verified the foreground process is now.
                existing.tie.cwd = choice.tie.cwd;
                if existing.tie.title.is_none() {
                    existing.tie.title = choice.tie.title;
                }
            }
        }
    } else {
        choices.push(choice);
    }
}

/// The agents in Rex panes on `host` working in `roots`, which are paths there. Rex not
/// knowing the host, or not reaching it, only means there are none to find.
async fn host_choices(host: &str, roots: &[PathBuf]) -> Vec<SessionChoice> {
    let Ok(panes) = rex::discover_on(host).await else { return Vec::new() };
    panes.iter().filter(|pane| in_folders(&pane.cwd, roots)).map(|pane| typed(pane, Some(host))).collect()
}

/// A session reached only by typing into its Rex pane.
fn typed(pane: &rex::Session, host: Option<&str>) -> SessionChoice {
    SessionChoice {
        unavailable: None,
        channel: false,
        rex: Some(pane.pane()),
        herdr: None,
        tie: Tie {
            agent: pane.agent.into(),
            pid: pane.pid,
            cwd: pane.cwd.clone(),
            title: pane.session_label.clone(),
            host: host.map(str::to_owned),
        },
    }
}

/// The sessions on this Mac working in `folders`; with none, every reachable one.
async fn local_choices(folders: &[PathBuf]) -> Vec<SessionChoice> {
    let (claude, codex, panes) =
        tokio::join!(claude::detect_all(), codex::detect_all(), rex::discover());
    // Rex missing or not running only means there is no second way in.
    let panes = panes.unwrap_or_default();
    let in_rex = |pid: u32| {
        panes
            .iter()
            .find(|pane| pane.pid == pid && pane.agent == rex::Agent::Claude)
            .map(rex::Session::pane)
    };
    let mut ties = Vec::new();
    if let claude::Detection::Sessions(sessions) = claude {
        ties.extend(
            sessions
                .into_iter()
                .filter(|s| in_folders(&s.cwd, folders))
                .map(|s| SessionChoice {
                    channel: matches!(s.reach, claude::Reach::Ready { .. }),
                    rex: in_rex(s.pid),
                    herdr: None,
                    unavailable: match s.reach {
                        _ if in_rex(s.pid).is_some() => None,
                        claude::Reach::Ready { .. } => None,
                        claude::Reach::MissingFlag => {
                            Some("Start with the onlydiffs channel to send messages")
                        }
                        claude::Reach::MissingServer => {
                            Some("The onlydiffs channel is not running")
                        }
                        claude::Reach::Embedded => {
                            Some("This embedded session cannot receive messages")
                        }
                    },
                    tie: Tie {
                        agent: Agent::Claude,
                        pid: s.pid,
                        cwd: s.cwd,
                        title: s.name,
                        host: None,
                    },
                }),
        );
    }
    if let codex::Detection::Sessions(sessions) = codex {
        ties.extend(
            sessions
                .into_iter()
                .filter(|s| {
                    matches!(s.reach, codex::Reach::Ready { .. }) && in_folders(&s.cwd, folders)
                })
                .map(|s| SessionChoice {
                    unavailable: None,
                    channel: true,
                    rex: None,
                    herdr: None,
                    tie: Tie {
                        agent: Agent::Codex,
                        pid: s.pid,
                        cwd: s.cwd,
                        title: s.preview,
                        host: None,
                    },
                }),
        );
    }
    // Any agent in a Rex pane not found another way can still be typed to.
    for pane in panes.iter().filter(|pane| in_folders(&pane.cwd, folders)) {
        if !ties.iter().any(|choice: &SessionChoice| choice.tie.pid == pane.pid) {
            ties.push(typed(pane, None));
        }
    }
    ties
}

/// CLI diagnostic for sessions outside a repository.
pub async fn other_sessions(root: &Path) -> Vec<Tie> {
    let root = paths::normalize(root);
    session_choices(&[])
        .await
        .into_iter()
        .filter(|choice| {
            choice.unavailable.is_none()
                && !paths::is_within(&paths::normalize(&choice.tie.cwd), &root)
        })
        .map(|choice| choice.tie)
        .collect()
}

/// Whether the tied session still takes messages.
pub async fn tie_alive(tie: &Tie) -> bool {
    match tie.agent {
        Agent::Claude => matches!(
            claude::detect_all().await,
            claude::Detection::Sessions(s) if s.iter().any(|s| s.pid == tie.pid && matches!(s.reach, claude::Reach::Ready { .. }))
        ),
        Agent::Codex => matches!(
            codex::detect_all().await,
            codex::Detection::Sessions(s) if s.iter().any(|s| s.pid == tie.pid && matches!(s.reach, codex::Reach::Ready { .. }))
        ),
        Agent::OpenCode | Agent::Antigravity => false,
    }
}

/// Sends `message` to the tied session, checking first that it is still the
/// same one and still reachable.
pub async fn deliver_to(tie: &Tie, message: &str) -> Result<String, String> {
    let gone = || {
        format!(
            "The {} session in {} has ended.",
            tie.agent.name(),
            tie.folder()
        )
    };
    match tie.agent {
        Agent::Claude => {
            let claude::Detection::Sessions(sessions) = claude::detect_all().await else {
                return Err(gone());
            };
            let mine: Vec<_> = sessions.into_iter().filter(|s| s.pid == tie.pid).collect();
            if mine.is_empty() {
                return Err(gone());
            }
            claude::send(&mine, message).await?;
        }
        Agent::Codex => {
            let codex::Detection::Sessions(sessions) = codex::detect_all().await else {
                return Err(gone());
            };
            let mine: Vec<_> = sessions.into_iter().filter(|s| s.pid == tie.pid).collect();
            if mine.is_empty() {
                return Err(gone());
            }
            codex::send(&mine, message).await?;
        }
        Agent::OpenCode | Agent::Antigravity => return Err(tie.agent.terminal_required()),
    }
    Ok(format!("{} · {}", tie.agent.name(), tie.folder()))
}

/// Prefer the channel's acknowledgement; otherwise submit through the owning terminal.
pub async fn deliver_choice(choice: &SessionChoice, message: &str) -> Result<String, String> {
    if choice.channel {
        return deliver_to(&choice.tie, message).await;
    }
    let Some(pane) = &choice.rex else {
        if let Some(target) = &choice.herdr {
            herdr::send(target, &choice.tie, message).await?;
            return Ok(format!("{} · {} (submitted via Herdr)", choice.tie.agent.name(), choice.tie.folder()));
        }
        return Err(choice
            .unavailable
            .unwrap_or("This session can't take messages.")
            .to_owned());
    };
    let agent = match choice.tie.agent {
        Agent::Claude => rex::Agent::Claude,
        Agent::Codex => rex::Agent::Codex,
        Agent::OpenCode => rex::Agent::OpenCode,
        Agent::Antigravity => rex::Agent::Antigravity,
    };
    rex::send(pane, agent, choice.tie.pid, message).await?;
    Ok(format!(
        "{} · {} (typed in Rex)",
        choice.tie.agent.name(),
        choice.tie.folder()
    ))
}

/// Sends `message` to `agent`'s session in `root`, checking again first: the
/// session the footer showed a few seconds ago may have quit since. Resolves
/// with a description of where it went.
pub async fn deliver(agent: Agent, root: &Path, message: &str) -> Result<String, String> {
    match agent {
        Agent::Claude => match claude::detect(root).await {
            claude::Detection::Sessions(sessions) => {
                let session = claude::send(&sessions, message).await?;
                Ok(match session.name {
                    Some(name) => format!("Claude · {name}"),
                    None => "Claude".to_owned(),
                })
            }
            claude::Detection::NotInstalled => Err("Claude Code is not installed.".into()),
            claude::Detection::Failed(error) => Err(error),
        },
        Agent::Codex => match codex::detect(root).await {
            codex::Detection::Sessions(sessions) => {
                codex::send(&sessions, message).await?;
                Ok("Codex".to_owned())
            }
            codex::Detection::NotInstalled => Err("Codex is not installed.".into()),
        },
        Agent::OpenCode | Agent::Antigravity => Err(agent.terminal_required()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn herdr_adds_delivery_without_duplicating_an_existing_process() {
        let tie = Tie { agent: Agent::Claude, pid: 22, cwd: "/work/repo".into(), title: None, host: None };
        let route = || SessionChoice {
            tie: tie.clone(), unavailable: None, channel: false, rex: None,
            herdr: Some(herdr::Target::Core { socket: "/path/core.sock".into(), address: "t1".into(), created_ms: 1 }),
        };
        let mut choices = vec![SessionChoice {
            tie: tie.clone(), unavailable: Some("no channel"), channel: false, rex: None, herdr: None,
        }];
        merge_herdr(&mut choices, route());
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].unavailable, None);
        assert_eq!(choices[0].route(), "Herdr");

        choices[0].channel = true;
        let mut blocked = route();
        blocked.unavailable = Some("blocked");
        merge_herdr(&mut choices, blocked);
        assert_eq!(choices[0].route(), "channel");
        assert_eq!(choices[0].unavailable, None);

        let mut remote = route();
        remote.tie.host = Some("box".into());
        merge_herdr(&mut choices, remote);
        assert_eq!(choices.len(), 2, "remote PIDs are separate from local PIDs");
    }

    fn reference(removed: bool) -> LineReference {
        LineReference {
            path: "src/math.rs".into(),
            line: Some(6),
            end: None,
            removed,
            text: "    a * b".into(),
            excerpt: None,
        }
    }


    #[test]
    fn only_sessions_in_a_project_folder_count() {
        let folders = [PathBuf::from("/Users/me/app"), PathBuf::from("/Users/me/lib")];
        assert!(in_folders(Path::new("/Users/me/app"), &folders));
        assert!(in_folders(Path::new("/Users/me/lib/src"), &folders));
        assert!(!in_folders(Path::new("/Users/me/application"), &folders));
        assert!(!in_folders(Path::new("/Users/me"), &folders));
        assert!(!in_folders(Path::new("/Users/other"), &folders));
        assert!(in_folders(Path::new("/anywhere"), &[]));
    }

    use Part::{Reference as R, Text as T};

    #[test]
    fn a_message_leads_with_the_reference() {
        assert_eq!(
            compose_message(&[R(&reference(false)), T("  should this saturate? ")], None),
            "src/math.rs:6 should this saturate?"
        );
        assert_eq!(compose_message(&[R(&reference(false))], None), "src/math.rs:6");
    }

    #[test]
    fn a_session_in_another_folder_gets_the_full_path() {
        assert_eq!(
            compose_message(&[R(&reference(false)), T(" why?")], Some(Path::new("/Users/me/repo"))),
            "/Users/me/repo/src/math.rs:6 why?"
        );
        assert_eq!(
            compose_message(&[R(&LineReference::file("src/math.rs"))], Some(Path::new("/r"))),
            "/r/src/math.rs"
        );
    }

    #[test]
    fn a_removed_line_is_quoted() {
        assert_eq!(
            compose_message(&[R(&reference(true)), T(" why?")], None),
            "src/math.rs:6 (removed) [1] why?\n\n[1] src/math.rs:6 (removed): removed in this change. 6 is its number in the version before, and it read:\n    a * b"
        );
    }

    /// References stay where they were put, so "replace this with that" keeps its order.
    #[test]
    fn references_are_inline_and_selections_are_spelled_out_in_order() {
        let this = LineReference { line: Some(6), end: Some(7), excerpt: Some("a * b\n    + c".into()), ..reference(false) };
        let that = LineReference { path: "src/ops.rs".into(), line: Some(2), excerpt: Some("mul(a, b)".into()), ..reference(false) };
        assert_eq!(
            compose_message(&[T("Replace "), R(&this), T(" with "), R(&that), T(", and look at "), R(&LineReference::file("README.md"))], None),
            "Replace src/math.rs:6-7 [1] with src/ops.rs:2 [2], and look at README.md\n\n\
             [1] src/math.rs:6-7, selected:\n    a * b\n        + c\n\n\
             [2] src/ops.rs:2, selected:\n    mul(a, b)"
        );
    }
}

/// One row of the process table.
#[derive(Debug, Clone)]
pub struct Process {
    pub parent: u32,
    /// The full command line, arguments joined by spaces.
    pub command: String,
}

/// Every process on the machine, by pid. One `ps` call per check, shared by
/// everything that needs a command line or a parent.
pub async fn process_table() -> HashMap<u32, Process> {
    let mut table = HashMap::new();
    let mut command = Command::new("/bin/ps");
    command.args(["-axo", "pid=,ppid=,command="]);
    let Ok(output) = run_with_timeout(command, Duration::from_secs(5)).await else {
        return table;
    };
    for line in String::from_utf8_lossy(&output).lines() {
        let mut fields = line.split_whitespace();
        let (Some(pid), Some(parent)) = (fields.next(), fields.next()) else {
            continue;
        };
        let (Ok(pid), Ok(parent)) = (pid.parse(), parent.parse()) else {
            continue;
        };
        let command = fields.collect::<Vec<_>>().join(" ");
        table.insert(pid, Process { parent, command });
    }
    table
}

/// Runs `command` and returns its stdout, failing on a non-zero exit or when
/// it takes longer than `timeout`.
pub async fn run_with_timeout(mut command: Command, timeout: Duration) -> Result<Vec<u8>, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(timeout, command.output())
        .await
        .map_err(|_| format!("timed out after {}s", timeout.as_secs()))?
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("exited with {}: {}", output.status, stderr.trim()));
    }
    Ok(output.stdout)
}

/// Finds an executable: on `PATH` first, then in the places its installers
/// put it. An app started from Finder gets a minimal `PATH` that has none of
/// the user's shell setup, so the fallbacks are what make that case work.
pub fn find_binary(name: &str, in_home: &[&str], absolute: &[&str]) -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join(name));
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let under_home = in_home
        .iter()
        .filter_map(|relative| home.as_ref().map(|home| home.join(relative)));
    let fixed = absolute.iter().map(PathBuf::from);
    on_path
        .chain(under_home)
        .chain(fixed)
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}
