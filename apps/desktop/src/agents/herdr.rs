//! Discover and prompt live agents through Herdr TUI and herdr-core.
//! These are separate servers with different socket APIs. Neither is started by discovery.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::Command;

use super::{Agent, SessionChoice, Tie, find_binary, run_with_timeout};
use crate::review::Place;
use onlydiffs_core::services::paths;

const QUERY_TIMEOUT: Duration = Duration::from_secs(4);
const SEND_TIMEOUT: Duration = Duration::from_secs(75);
const BLOCKED: &str = "The agent is waiting for input in Herdr. Answer it there before sending.";
const NO_STATUS: &str = "This agent isn't reporting that it's ready to receive input in Herdr.";
const CHANGED: &str =
    "The selected agent is no longer running in that Herdr terminal in this folder.";

#[derive(Clone, Debug)]
pub enum Target {
    Tui {
        socket: PathBuf,
        pane: String,
        terminal: String,
    },
    Core {
        socket: PathBuf,
        address: String,
        created_ms: u64,
    },
}

impl Target {
    pub fn address(&self) -> &str {
        match self {
            Self::Tui { pane, .. } => pane,
            Self::Core { address, .. } => address,
        }
    }
}

async fn rpc<T: DeserializeOwned>(
    socket: &Path,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<T, String> {
    let call = async {
        let mut stream = UnixStream::connect(socket).await?;
        let mut request =
            json!({"id": "onlydiffs", "method": method, "params": params}).to_string();
        request.push('\n');
        stream.write_all(request.as_bytes()).await?;
        // Keep the write side open until the reply: core cancels pending sends on disconnect.
        let mut line = Vec::new();
        BufReader::new(stream.take(8 * 1024 * 1024))
            .read_until(b'\n', &mut line)
            .await?;
        Ok::<_, std::io::Error>(line)
    };
    let line = tokio::time::timeout(timeout, call)
        .await
        .map_err(|_| {
            if matches!(method, "terminal.send" | "agent.prompt") {
                "Herdr didn't confirm submission. Check the terminal before retrying.".to_owned()
            } else {
                "Herdr didn't respond.".to_owned()
            }
        })?
        .map_err(|error| format!("Couldn't reach Herdr: {error}"))?;
    let reply: Value =
        serde_json::from_slice(&line).map_err(|_| "Herdr returned no valid reply.".to_owned())?;
    if let Some(error) = reply.get("error") {
        if matches!(error["code"].as_str(), Some("blocked" | "agent_blocked")) {
            return Err(BLOCKED.into());
        }
        return Err(format!(
            "Herdr: {}",
            error["message"].as_str().unwrap_or("request failed")
        ));
    }
    if reply["id"] != "onlydiffs" {
        return Err("Herdr returned an unexpected reply.".into());
    }
    let result = reply.get("result").ok_or("Herdr returned no result.")?;
    serde_json::from_value(result.clone())
        .map_err(|_| "Herdr returned an unexpected result.".into())
}

#[derive(Deserialize)]
struct Process {
    pid: u32,
    name: String,
    argv0: Option<String>,
    #[serde(default)]
    argv: Vec<String>,
    cwd: Option<PathBuf>,
}

impl Process {
    fn agent(&self) -> Option<Agent> {
        let executable = |path: &str| {
            Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(agent)
        };
        [
            self.argv0.as_deref(),
            self.argv.first().map(String::as_str),
            Some(self.name.as_str()),
        ]
        .into_iter()
        .flatten()
        .find_map(executable)
        .or_else(|| {
            // npm launchers run under Node; don't identify arbitrary JS files as agents.
            self.argv.get(1).and_then(|script| {
                let program = self.argv.first().map(Path::new)?.file_name()?.to_str()?;
                if !matches!(program, "node" | "nodejs" | "bun") {
                    return None;
                }
                match Path::new(script).file_name()?.to_str()? {
                    "cli.js" if script.contains("/@anthropic-ai/claude-code/") => {
                        Some(Agent::Claude)
                    }
                    "codex.js" if script.contains("/@openai/codex/") => Some(Agent::Codex),
                    "opencode" if script.contains("/opencode-ai/") => Some(Agent::OpenCode),
                    _ => None,
                }
            })
        })
    }

    fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref().filter(|cwd| cwd.is_absolute())
    }

    fn matches(&self, tie: &Tie) -> bool {
        self.pid == tie.pid
            && self.agent() == Some(tie.agent)
            && self
                .cwd()
                .is_some_and(|cwd| paths::normalize(cwd) == paths::normalize(&tie.cwd))
    }
}

fn agent(name: &str) -> Option<Agent> {
    match name {
        "claude" | "claude-code" => Some(Agent::Claude),
        "codex" => Some(Agent::Codex),
        "opencode" => Some(Agent::OpenCode),
        "agy" | "antigravity" | "antigravity-cli" => Some(Agent::Antigravity),
        _ => None,
    }
}

#[derive(Deserialize)]
struct TuiAgent {
    pane_id: String,
    terminal_id: String,
    agent: Option<String>,
    agent_status: String,
    #[serde(default)]
    launch_pending: bool,
    name: Option<String>,
    title: Option<String>,
}

impl TuiAgent {
    fn unavailable(&self) -> Option<&'static str> {
        if self.agent_status == "blocked" {
            Some(BLOCKED)
        } else if self.launch_pending {
            Some(NO_STATUS)
        } else {
            None
        }
    }
}

async fn processes(socket: &Path, pane: &str) -> Result<Vec<Process>, String> {
    #[derive(Deserialize)]
    struct Reply {
        process_info: ProcessInfo,
    }
    #[derive(Deserialize)]
    struct ProcessInfo {
        #[serde(default)]
        foreground_processes: Vec<Process>,
    }
    let reply: Reply = rpc(
        socket,
        "pane.process_info",
        json!({"pane_id": pane}),
        QUERY_TIMEOUT,
    )
    .await?;
    Ok(reply.process_info.foreground_processes)
}

async fn tui_sockets() -> Vec<PathBuf> {
    #[derive(Deserialize)]
    struct Sessions {
        sessions: Vec<Session>,
    }
    #[derive(Deserialize)]
    struct Session {
        running: bool,
        socket_path: PathBuf,
    }
    let mut sockets = Vec::new();
    if let Some(socket) = std::env::var_os("HERDR_SOCKET_PATH")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        sockets.push(socket);
    }
    if let Some(binary) = find_binary(
        "herdr",
        &[".local/bin/herdr", ".cargo/bin/herdr"],
        &["/opt/homebrew/bin/herdr", "/usr/local/bin/herdr"],
    ) {
        let mut command = Command::new(binary);
        command
            .args(["session", "list", "--json"])
            .env_remove("HERDR_SOCKET_PATH");
        if let Ok(output) = run_with_timeout(command, QUERY_TIMEOUT).await
            && let Ok(sessions) = serde_json::from_slice::<Sessions>(&output)
        {
            sockets.extend(
                sessions
                    .sessions
                    .into_iter()
                    .filter(|s| s.running)
                    .map(|s| s.socket_path),
            );
        }
    }
    sockets.sort();
    sockets.dedup();
    sockets
}

async fn tui_choices(socket: &Path, folders: &[Place]) -> Result<Vec<SessionChoice>, String> {
    #[derive(Deserialize)]
    struct Reply {
        agents: Vec<TuiAgent>,
    }
    let reply: Reply = rpc(socket, "agent.list", json!({}), QUERY_TIMEOUT).await?;
    let mut choices = Vec::new();
    for entry in reply.agents {
        let Some(kind) = entry.agent.as_deref().and_then(agent) else {
            continue;
        };
        let Ok(foreground) = processes(socket, &entry.pane_id).await else {
            continue;
        };
        // If both an npm launcher and its binary are visible, prefer the actual executable.
        let Some(process) = foreground
            .iter()
            .filter(|p| p.agent() == Some(kind) && p.cwd().is_some())
            .max_by_key(|p| (agent(&p.name) == Some(kind), p.pid))
        else {
            continue;
        };
        let cwd = process.cwd().expect("filtered to an absolute cwd");
        if in_project(cwd, None, folders) {
            choices.push(SessionChoice {
                unavailable: entry.unavailable(),
                channel: false,
                rex: None,
                herdr: Some(Target::Tui {
                    socket: socket.to_owned(),
                    pane: entry.pane_id,
                    terminal: entry.terminal_id,
                }),
                tie: Tie {
                    agent: kind,
                    pid: process.pid,
                    cwd: cwd.into(),
                    title: entry.title.or(entry.name),
                    host: None,
                },
            });
        }
    }
    Ok(choices)
}

#[derive(Deserialize)]
struct CoreTerminal {
    address: String,
    created_ms: u64,
    state: String,
    foreground: Option<Process>,
    status: Option<CoreStatus>,
    title: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct CoreStatus {
    app: Option<String>,
    state: String,
}

impl CoreTerminal {
    fn unavailable(&self, kind: Agent) -> Option<&'static str> {
        match self.status.as_ref() {
            Some(status) if status.state == "blocked" => Some(BLOCKED),
            Some(status)
                if status.app.as_deref().and_then(agent) == Some(kind)
                    && matches!(status.state.as_str(), "idle" | "done" | "working") =>
            {
                None
            }
            _ => Some(NO_STATUS),
        }
    }
}

fn core_sockets() -> Vec<PathBuf> {
    if let Some(socket) = std::env::var_os("HC_SOCKET")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return vec![socket];
    }
    let root = std::env::var_os("XDG_STATE_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")));
    let Some(root) = root else { return Vec::new() };
    // The core records its actual socket here, including when config or the runtime directory overrides it.
    // Only connect to existing sockets. Unlike `hc ls`, this won't start a stopped core.
    let mut sockets: Vec<_> = std::fs::read_dir(root.join("herdr-core"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            use std::os::unix::ffi::OsStringExt;
            let bytes = std::fs::read(entry.path().join("core.lock")).ok()?;
            let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
            path.is_absolute().then_some(path)
        })
        .collect();
    sockets.sort();
    sockets.dedup();
    sockets
}

#[derive(Deserialize)]
struct Machine {
    name: String,
    host: Option<String>,
    target: Option<String>,
}

fn machine_for<'a>(machines: &'a [Machine], host: &str) -> Option<&'a str> {
    if let Some(machine) = machines.iter().find(|m| m.name == host) {
        return Some(&machine.name);
    }
    let mut found = machines
        .iter()
        .filter(|m| m.target.as_deref() == Some(host) || m.host.as_deref() == Some(host));
    let machine = found.next()?;
    found.next().is_none().then_some(machine.name.as_str())
}

fn in_project(cwd: &Path, host: Option<&str>, folders: &[Place]) -> bool {
    (folders.is_empty() && host.is_none())
        || folders.iter().any(|place| {
            place.host.as_deref() == host && paths::is_within(cwd, Path::new(&place.root))
        })
}

async fn core_choices(socket: &Path, folders: &[Place]) -> Result<Vec<SessionChoice>, String> {
    #[derive(Deserialize)]
    struct Reply {
        terminals: Vec<CoreTerminal>,
        #[serde(default)]
        machines: Vec<Machine>,
    }
    let reply: Reply = rpc(socket, "terminal.list", json!({}), QUERY_TIMEOUT).await?;
    let mut choices = Vec::new();
    for terminal in reply
        .terminals
        .into_iter()
        .filter(|terminal| terminal.state == "live")
    {
        let Some(process) = terminal.foreground.as_ref() else {
            continue;
        };
        let (Some(kind), Some(cwd)) = (process.agent(), process.cwd()) else {
            continue;
        };
        let choice = |host: Option<&str>| SessionChoice {
            unavailable: terminal.unavailable(kind),
            channel: false,
            rex: None,
            herdr: Some(Target::Core {
                socket: socket.to_owned(),
                address: terminal.address.clone(),
                created_ms: terminal.created_ms,
            }),
            tie: Tie {
                agent: kind,
                pid: process.pid,
                cwd: cwd.into(),
                title: terminal.title.clone().or_else(|| terminal.name.clone()),
                host: host.map(str::to_owned),
            },
        };
        if let Some((machine, _)) = terminal.address.split_once('/') {
            let mut hosts: Vec<_> = folders
                .iter()
                .filter_map(|place| place.host.as_deref())
                .collect();
            hosts.sort_unstable();
            hosts.dedup();
            for host in hosts {
                if machine_for(&reply.machines, host) == Some(machine)
                    && in_project(cwd, Some(host), folders)
                {
                    choices.push(choice(Some(host)));
                }
            }
        } else if in_project(cwd, None, folders) {
            choices.push(choice(None));
        }
    }
    Ok(choices)
}

pub async fn discover(folders: &[Place]) -> Vec<SessionChoice> {
    let tui = async {
        let mut found = Vec::new();
        if folders.is_empty() || folders.iter().any(|p| p.host.is_none()) {
            for socket in tui_sockets().await {
                if let Ok(choices) = tui_choices(&socket, folders).await {
                    found.extend(choices);
                }
            }
        }
        found
    };
    let core = async {
        let mut found = Vec::new();
        for socket in core_sockets() {
            if let Ok(choices) = core_choices(&socket, folders).await {
                found.extend(choices);
            }
        }
        found
    };
    let (mut tui, core) = tokio::join!(tui, core);
    tui.extend(core);
    tui
}

pub async fn send(target: &Target, tie: &Tie, message: &str) -> Result<(), String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("The message is empty.".into());
    }
    if message
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err("The message contains a terminal control character.".into());
    }
    match target {
        Target::Tui {
            socket,
            pane,
            terminal,
        } => {
            #[derive(Deserialize)]
            struct Reply {
                agent: TuiAgent,
            }
            let reply: Reply =
                rpc(socket, "agent.get", json!({"target": pane}), QUERY_TIMEOUT).await?;
            let current = reply.agent;
            if current.terminal_id != *terminal
                || current.agent.as_deref().and_then(agent) != Some(tie.agent)
                || !processes(socket, pane)
                    .await?
                    .iter()
                    .any(|p| p.matches(tie))
            {
                return Err(CHANGED.into());
            }
            if let Some(error) = current.unavailable() {
                return Err(error.into());
            }
            let _: Value = rpc(
                socket,
                "agent.prompt",
                json!({"target": pane, "text": message}),
                QUERY_TIMEOUT,
            )
            .await?;
        }
        Target::Core {
            socket,
            address,
            created_ms,
        } => {
            let current: CoreTerminal = rpc(
                socket,
                "terminal.get",
                json!({"terminal": address}),
                QUERY_TIMEOUT,
            )
            .await?;
            if current.state != "live"
                || current.address != *address
                || current.created_ms != *created_ms
                || !current.foreground.as_ref().is_some_and(|p| p.matches(tie))
            {
                return Err(CHANGED.into());
            }
            if let Some(error) = current.unavailable(tie.agent) {
                return Err(error.into());
            }
            // Core checks this again at delivery, after waiting out any draft. Its API
            // only accepts idle/working as guards, and independently always refuses blocked.
            let state = current.status.as_ref().map(|status| status.state.as_str());
            let guard = state.filter(|status| matches!(*status, "idle" | "working"));
            let _: Value = rpc(
                socket,
                "terminal.send",
                json!({"terminal": address, "text": message, "if": guard}),
                SEND_TIMEOUT,
            )
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::UnixListener;

    /// A scripted socket checks the same requests the real daemons see. Extra calls
    /// fail because the listener closes after the last expected request.
    fn server(
        dir: &tempfile::TempDir,
        steps: Vec<(&'static str, Value, Value)>,
    ) -> (PathBuf, tokio::task::JoinHandle<()>) {
        let socket = dir.path().join("herdr.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let task = tokio::spawn(async move {
            for (method, params, result) in steps {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut request = String::new();
                stream.read_line(&mut request).await.unwrap();
                let request: Value = serde_json::from_str(&request).unwrap();
                assert_eq!(request["method"], method);
                assert_eq!(request["params"], params);
                let response = json!({"id": request["id"], "result": result});
                stream
                    .get_mut()
                    .write_all(format!("{response}\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        (socket, task)
    }

    fn process(pid: u32, cwd: &str) -> Value {
        json!({"pid": pid, "name": "2.1.339", "argv": ["claude"], "cwd": cwd})
    }

    fn core_terminal(address: &str, pid: u32, cwd: &str, status: &str) -> Value {
        json!({
            "address": address,
            "state": "live",
            "created_ms": 3456,
            "cwd": "/work/terminal-start",
            "foreground": process(pid, cwd),
            "status": {"app": "claude-code", "state": status}
        })
    }

    #[tokio::test]
    async fn core_discovers_by_foreground_folder_and_submits_to_the_remote_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let terminal = core_terminal("box/t7", 22, "/work/project/sub", "idle");
        let (socket, server) = server(
            &dir,
            vec![
                (
                    "terminal.list",
                    json!({}),
                    json!({
                        "terminals": [terminal.clone(), core_terminal("t7", 22, "/work/project/sub", "idle")],
                        "machines": [{"name": "box", "target": "review-box"}]
                    }),
                ),
                ("terminal.get", json!({"terminal": "box/t7"}), terminal),
                (
                    "terminal.send",
                    json!({"terminal": "box/t7", "text": "Check this\nline", "if": "idle"}),
                    json!({"turn": 7}),
                ),
            ],
        );
        let mut choices = core_choices(
            &socket,
            &[Place {
                host: Some("review-box".into()),
                root: "/work/project".into(),
            }],
        )
        .await
        .unwrap();
        assert_eq!(choices.len(), 1);
        let choice = choices.pop().unwrap();
        assert_eq!(choice.tie.host.as_deref(), Some("review-box"));
        assert_eq!(choice.tie.cwd, Path::new("/work/project/sub"));
        assert_eq!(choice.tie.pid, 22);
        assert_eq!(choice.route(), "Herdr");
        assert!(
            super::super::deliver_choice(&choice, " Check this\nline ")
                .await
                .unwrap()
                .contains("submitted via Herdr")
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn core_never_sends_after_the_foreground_changes_or_becomes_blocked() {
        for (pid, cwd, status, expected) in [
            (23, "/work/project", "idle", CHANGED),
            (22, "/work/elsewhere", "idle", CHANGED),
            (22, "/work/project", "blocked", BLOCKED),
            (22, "/work/project", "unknown", NO_STATUS),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (socket, server) = server(
                &dir,
                vec![(
                    "terminal.get",
                    json!({"terminal": "t7"}),
                    core_terminal("t7", pid, cwd, status),
                )],
            );
            let target = Target::Core {
                socket,
                address: "t7".into(),
                created_ms: 3456,
            };
            let tie = Tie {
                pid: 22,
                agent: Agent::Claude,
                cwd: "/work/project".into(),
                title: None,
                host: None,
            };
            assert_eq!(
                send(&target, &tie, "Check this").await.unwrap_err(),
                expected
            );
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn tui_discovers_and_prompts_without_using_raw_pane_input() {
        let dir = tempfile::tempdir().unwrap();
        let pane = json!({"pane_id": "w1:p2", "terminal_id": "term_1", "agent": "claude", "agent_status": "idle"});
        let foreground =
            json!({"process_info": {"foreground_processes": [process(22, "/work/project")]}});
        let (socket, server) = server(
            &dir,
            vec![
                ("agent.list", json!({}), json!({"agents": [pane.clone()]})),
                (
                    "pane.process_info",
                    json!({"pane_id": "w1:p2"}),
                    foreground.clone(),
                ),
                (
                    "agent.get",
                    json!({"target": "w1:p2"}),
                    json!({"agent": pane}),
                ),
                ("pane.process_info", json!({"pane_id": "w1:p2"}), foreground),
                (
                    "agent.prompt",
                    json!({"target": "w1:p2", "text": "Check this"}),
                    json!({}),
                ),
            ],
        );
        let mut choices = tui_choices(
            &socket,
            &[Place {
                host: None,
                root: "/work/project".into(),
            }],
        )
        .await
        .unwrap();
        assert_eq!(choices.len(), 1);
        let choice = choices.pop().unwrap();
        assert_eq!(choice.tie.pid, 22);
        super::super::deliver_choice(&choice, "Check this")
            .await
            .unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn tui_rejects_a_replaced_terminal_even_if_the_pane_id_still_exists() {
        let dir = tempfile::tempdir().unwrap();
        let (socket, server) = server(
            &dir,
            vec![(
                "agent.get",
                json!({"target": "w1:p2"}),
                json!({
                    "agent": {"pane_id": "w1:p2", "terminal_id": "term_2", "agent": "claude", "agent_status": "idle"}
                }),
            )],
        );
        let target = Target::Tui {
            socket,
            pane: "w1:p2".into(),
            terminal: "term_1".into(),
        };
        let tie = Tie {
            pid: 22,
            agent: Agent::Claude,
            cwd: "/work/project".into(),
            title: None,
            host: None,
        };
        assert_eq!(
            send(&target, &tie, "Check this").await.unwrap_err(),
            CHANGED
        );
        server.await.unwrap();
    }

    #[test]
    fn foreground_matching_does_not_accept_a_shell_or_unrelated_script() {
        for row in [
            json!({"pid": 2, "name": "zsh", "argv": ["zsh", "claude"]}),
            json!({"pid": 2, "name": "node", "argv": ["node", "/work/cli.js"]}),
        ] {
            assert_eq!(
                serde_json::from_value::<Process>(row).unwrap().agent(),
                None
            );
        }
        assert!(!in_project(
            Path::new("/work/project-other"),
            None,
            &[Place {
                host: None,
                root: "/work/project".into()
            }]
        ));
    }

    /// Point this only at a disposable OpenCode stand-in that records its input.
    #[tokio::test]
    #[ignore = "needs a disposable agent in a running Herdr server"]
    async fn live_herdr_delivery() {
        let root = std::env::var("ONLYDIFFS_HERDR_SMOKE_ROOT").expect("disposable agent cwd");
        let address =
            std::env::var("ONLYDIFFS_HERDR_SMOKE_TARGET").expect("disposable agent address");
        let marker = Path::new(&root).join("onlydiffs-smoke-input");
        assert!(
            Path::new(&root)
                .join("onlydiffs-disposable-agent")
                .is_file()
        );
        let choices = super::super::session_choices(&[Place {
            host: None,
            root: root.clone(),
        }])
        .await;
        let choice = choices
            .iter()
            .find(|choice| {
                choice.route() == "Herdr"
                    && choice.tie.agent == Agent::OpenCode
                    && choice.tie.cwd == Path::new(&root)
                    && choice
                        .herdr
                        .as_ref()
                        .is_some_and(|target| target.address() == address)
            })
            .unwrap_or_else(|| panic!("No disposable agent at {address}: {choices:?}"));
        assert_eq!(choice.unavailable, None);
        super::super::deliver_choice(choice, "onlydiffs herdr smoke")
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if std::fs::read_to_string(&marker)
                    .is_ok_and(|text| text.contains("onlydiffs herdr smoke"))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the disposable agent received the prompt");
    }
}
