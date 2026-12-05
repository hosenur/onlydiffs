//! Read-only discovery of coding agents running directly in local Rex panes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, de::DeserializeOwned};
use tokio::process::Command;

use super::{find_binary, run_with_timeout};

const TERMINAL_CREATOR: &str = "com.superlogical.terminal";
const TIMEOUT: Duration = Duration::from_secs(3);
const APP_BINARY: &str = "Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    OpenCode,
}

impl Agent {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Session {
    pub agent: Agent,
    pub cwd: PathBuf,
    pub pid: u32,
    pub session_id: String,
    pub session_label: Option<String>,
    pub block_id: String,
    pub block_label: Option<String>,
}

#[derive(Deserialize)]
struct Server {
    host_id: String,
}

#[derive(Deserialize)]
struct Sessions {
    sessions: Vec<RexSession>,
}

#[derive(Deserialize)]
struct RexSession {
    session_id: String,
    label: Option<String>,
}

#[derive(Deserialize)]
struct Blocks {
    blocks: Vec<Block>,
}

#[derive(Deserialize)]
struct Block {
    block_id: String,
    creator_name: String,
    host_id: Option<String>,
    label: Option<String>,
}

impl Block {
    fn is_local_terminal(&self, host_id: &str) -> bool {
        self.creator_name == TERMINAL_CREATOR && self.host_id.as_deref() == Some(host_id)
    }
}

#[derive(Deserialize)]
struct Process {
    last_exit: Option<serde_json::Value>,
    foreground: Option<Foreground>,
}

#[derive(Deserialize)]
struct Foreground {
    pid: u32,
    name: String,
    cwd: Option<PathBuf>,
    script: Option<String>,
    invoked_path: Option<String>,
    path: Option<String>,
    argv0: Option<String>,
}

impl Foreground {
    fn agent(&self) -> Option<Agent> {
        if let Some(script) = &self.script {
            // An interpreter can run any script. Do not identify the agent by
            // its interpreter's name or by a generic cli.js filename.
            return match Path::new(script).file_name()?.to_str()? {
                "cli.js" if script.contains("/@anthropic-ai/claude-code/") => Some(Agent::Claude),
                "codex.js" if script.contains("/@openai/codex/") => Some(Agent::Codex),
                "opencode" if script.contains("/opencode-ai/") => Some(Agent::OpenCode),
                _ => None,
            };
        }

        let program = self
            .invoked_path
            .as_deref()
            .or(self.argv0.as_deref())
            .or(self.path.as_deref())
            .unwrap_or(&self.name);
        match Path::new(program).file_name()?.to_str()? {
            "claude" => Some(Agent::Claude),
            "codex" => Some(Agent::Codex),
            "opencode" => Some(Agent::OpenCode),
            _ => None,
        }
    }
}

fn detected(session: &RexSession, block: Block, process: Process) -> Option<Session> {
    if process.last_exit.is_some() {
        return None;
    }
    let foreground = process.foreground?;
    let agent = foreground.agent()?;
    let cwd = foreground.cwd.filter(|cwd| cwd.is_absolute())?;
    Some(Session {
        agent,
        cwd,
        pid: foreground.pid,
        session_id: session.session_id.clone(),
        session_label: session.label.clone(),
        block_id: block.block_id,
        block_label: block.label,
    })
}

async fn rex_json<T: DeserializeOwned>(binary: &Path, args: &[&str]) -> Result<T, String> {
    let mut command = Command::new(binary);
    command
        .args(["--autostart=false", "--timeout=2s"])
        .args(args)
        .env_remove("REX_SERVER")
        .env_remove("REX_SESSION")
        .env_remove("REX_BLOCK")
        .env_remove("REX_CLIENT");
    let output = run_with_timeout(command, TIMEOUT)
        .await
        .map_err(|error| format!("Rex {}: {error}", args.join(" ")))?;
    serde_json::from_slice(&output)
        .map_err(|error| format!("Rex {} returned invalid JSON: {error}", args.join(" ")))
}

/// List recognized foreground agents without starting Rex or inspecting pane
/// contents. A pane that goes away while being inspected is skipped.
pub async fn discover() -> Result<Vec<Session>, String> {
    let binary = find_binary(
        "rex",
        &[".local/bin/rex", APP_BINARY],
        &[
            "/opt/homebrew/bin/rex",
            "/usr/local/bin/rex",
            concat!(
                "/Applications/Rex.app/Contents/Helpers/",
                "Rex Server.rex/Contents/MacOS/rex"
            ),
        ],
    )
    .ok_or("Rex CLI not found. Install Rex or add `rex` to PATH.")?;
    discover_with(&binary).await
}

async fn discover_with(binary: &Path) -> Result<Vec<Session>, String> {
    let server: Server = rex_json(binary, &["server", "status", "--json"]).await?;
    let sessions: Sessions = rex_json(binary, &["ls", "--json"]).await?;
    let mut found = Vec::new();
    for session in sessions.sessions {
        let blocks: Blocks = rex_json(
            binary,
            &["block", "ls", "-s", &session.session_id, "--json"],
        )
        .await?;
        for block in blocks.blocks {
            if !block.is_local_terminal(&server.host_id) {
                continue;
            }
            let process = rex_json(
                binary,
                &[
                    "block",
                    "call",
                    "-s",
                    &session.session_id,
                    "-b",
                    &block.block_id,
                    "process",
                ],
            )
            .await;
            if let Ok(process) = process
                && let Some(session) = detected(&session, block, process)
            {
                found.push(session);
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_agents_by_foreground_executable() {
        for (json, expected) in [
            (
                r#"{"pid":7,"name":"2.1.337","invoked_path":"/Users/me/.local/bin/claude"}"#,
                Some(Agent::Claude),
            ),
            (
                r#"{"pid":7,"name":"node","script":"/npm/@openai/codex/bin/codex.js"}"#,
                Some(Agent::Codex),
            ),
            (
                r#"{"pid":7,"name":"opencode","argv0":"/bin/opencode"}"#,
                Some(Agent::OpenCode),
            ),
            (
                r#"{"pid":7,"name":"node","script":"/project/codex.js"}"#,
                None,
            ),
            (r#"{"pid":7,"name":"tmux"}"#, None),
            (r#"{"pid":7,"name":"zellij"}"#, None),
            (r#"{"pid":7,"name":"zsh"}"#, None),
        ] {
            assert_eq!(
                serde_json::from_str::<Foreground>(json).unwrap().agent(),
                expected
            );
        }
    }

    #[test]
    fn requires_a_local_terminal_even_when_labels_look_like_agents() {
        let block = |host_id: &str, creator_name: &str| Block {
            block_id: "block:1".into(),
            creator_name: creator_name.into(),
            host_id: Some(host_id.into()),
            label: Some("claude".into()),
        };
        assert!(block("local", TERMINAL_CREATOR).is_local_terminal("local"));
        assert!(!block("remote", TERMINAL_CREATOR).is_local_terminal("local"));
        assert!(!block("local", "other").is_local_terminal("local"));
        assert!(
            !Block {
                host_id: None,
                ..block("local", TERMINAL_CREATOR)
            }
            .is_local_terminal("local")
        );
    }

    #[test]
    fn keeps_target_ids_and_requires_a_live_foreground_agent_with_a_cwd() {
        let session = RexSession {
            session_id: "session:1".into(),
            label: Some("work".into()),
        };
        let block = || Block {
            block_id: "block:1".into(),
            creator_name: TERMINAL_CREATOR.into(),
            host_id: Some("local".into()),
            label: Some("shell".into()),
        };
        let parse = |json| serde_json::from_str(json).unwrap();
        let live = detected(
            &session,
            block(),
            parse(r#"{"last_exit":null,"foreground":{"pid":7,"name":"codex","cwd":"/repo"}}"#),
        )
        .unwrap();
        assert_eq!(live.session_id, "session:1");
        assert_eq!(live.block_id, "block:1");
        assert_eq!(live.cwd, Path::new("/repo"));
        assert!(detected(&session, block(), parse(r#"{"last_exit":null}"#)).is_none());
        assert!(
            detected(
                &session,
                block(),
                parse(r#"{"last_exit":null,"foreground":{"pid":7,"name":"codex"}}"#,)
            )
            .is_none()
        );
        assert!(detected(&session, block(), parse(
            r#"{"last_exit":{"exit_code":0},"foreground":{"pid":7,"name":"codex","cwd":"/repo"}}"#,
        )).is_none());
    }
}
