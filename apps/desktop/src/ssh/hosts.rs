//! The hosts this app has a connection to.
//!
//! One connection per host, shared by every project and folder on it — which
//! is the point of the ControlMaster underneath: two repositories on the same
//! build box cost one authentication, not two.
//!
//! A process-wide registry, because the work that needs a connection runs on
//! worker threads that have no `State`: a diff read, a file listing, an accept.
//! Each asks for a `Repository`, and the first to ask for a host that is not
//! connected (or whose connection dropped) dials it; the others wait for that
//! one rather than dialling twice.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use onlydiffs_core::error::AppError;
use onlydiffs_core::protocol::Event;
use onlydiffs_core::services::repository::{RemoteSender, Repository};
use tokio::sync::mpsc;

use crate::ssh::agent;
use crate::ssh::askpass::Prompt;
use crate::ssh::connection::SshConnection;
use crate::ssh::host_key::{self, UnknownHostKey};
use crate::ssh::target;
use crate::ssh::transport::AgentTransport;

/// What the settings page shows for a connected host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInfo {
    /// e.g. `Linux x86_64`.
    pub platform: String,
    pub git_version: String,
    /// Whether Claude Code on the host was pointed at the agent's channel.
    pub channel_registered: bool,
}

/// A question ssh is blocked on, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptView {
    pub id: u64,
    pub host: String,
    /// ssh's own words, e.g. `me@host's password:`.
    pub text: String,
    /// A password or passphrase, typed hidden; otherwise a question.
    pub secret: bool,
}

struct Connected {
    connection: SshConnection,
    transport: AgentTransport,
    info: HostInfo,
}

impl Connected {
    fn alive(&self) -> bool {
        !self.transport.calls().is_closed()
    }
}

type Announce = Arc<dyn Fn(&str, &str) + Send + Sync>;

pub struct Hosts {
    connected: Mutex<HashMap<String, Connected>>,
    /// One lock per host, held while dialling it.
    dialing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The options each host was added with, replayed on every connection.
    args: Mutex<HashMap<String, Vec<String>>>,
    prompts: Mutex<Vec<(PromptView, Prompt)>>,
    next_prompt: std::sync::atomic::AtomicU64,
    waker: Mutex<Option<rune::Waker>>,
    /// Counts changes the window shows: a host connecting or going, a prompt arriving.
    revision: std::sync::atomic::AtomicU64,
    /// Told `(host, root)` when the host says a watched repository changed.
    changed: Mutex<Option<Announce>>,
}

/// The one registry.
pub fn hosts() -> &'static Hosts {
    static HOSTS: std::sync::OnceLock<Hosts> = std::sync::OnceLock::new();
    HOSTS.get_or_init(|| Hosts {
        connected: Mutex::new(HashMap::new()),
        dialing: Mutex::new(HashMap::new()),
        args: Mutex::new(HashMap::new()),
        prompts: Mutex::new(Vec::new()),
        next_prompt: std::sync::atomic::AtomicU64::new(1),
        waker: Mutex::new(None),
        revision: std::sync::atomic::AtomicU64::new(0),
        changed: Mutex::new(None),
    })
}

impl Hosts {
    pub fn set_waker(&self, waker: rune::Waker) {
        *self.waker.lock().expect("hosts waker") = Some(waker);
    }

    /// What to do when a host reports a change in a repository it is watching.
    pub fn on_change(&self, announce: impl Fn(&str, &str) + Send + Sync + 'static) {
        *self.changed.lock().expect("hosts announce") = Some(Arc::new(announce));
    }

    /// The options `alias` is dialled with, as saved in settings.
    pub fn set_args(&self, alias: &str, args: Vec<String>) {
        self.args.lock().expect("hosts args").insert(alias.to_owned(), args);
    }

    /// Changes when anything the window shows about hosts does.
    pub fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn wake(&self) {
        self.revision.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(waker) = self.waker.lock().expect("hosts waker").clone() {
            waker();
        }
    }

    /// The host's details while it is connected.
    pub fn info(&self, alias: &str) -> Option<HostInfo> {
        let connected = self.connected.lock().expect("hosts");
        connected.get(alias).filter(|host| host.alive()).map(|host| host.info.clone())
    }

    /// The host's home directory, once connected; `~` in a path means this.
    pub fn home(&self, alias: &str) -> Option<String> {
        let connected = self.connected.lock().expect("hosts");
        connected.get(alias).map(|host| host.connection.probe().home.clone())
    }

    /// A repository at `root` on `alias`, dialling the host first if need be.
    pub async fn repository(&self, alias: &str, root: &str) -> Result<Repository, AppError> {
        let calls = self.calls(alias).await?;
        Ok(Repository::remote(alias.to_owned(), root.into(), calls))
    }

    async fn calls(&self, alias: &str) -> Result<RemoteSender, AppError> {
        if let Some(calls) = self.live(alias) {
            return Ok(calls);
        }
        let dial = Arc::clone(
            self.dialing
                .lock()
                .expect("hosts dialing")
                .entry(alias.to_owned())
                .or_default(),
        );
        let _dialing = dial.lock().await;
        // Someone else may have connected while this waited for the lock.
        if let Some(calls) = self.live(alias) {
            return Ok(calls);
        }
        let dropped = self.connected.lock().expect("hosts").remove(alias);
        if let Some(dropped) = dropped {
            close(dropped).await;
        }
        let connected = self.connect(alias).await;
        // Whatever ssh asked while dialling is moot now, answered or not.
        self.prompts.lock().expect("hosts prompts").retain(|(view, _)| view.host != alias);
        self.wake();
        connected
    }

    fn live(&self, alias: &str) -> Option<RemoteSender> {
        let connected = self.connected.lock().expect("hosts");
        connected.get(alias).filter(|host| host.alive()).map(|host| host.transport.calls())
    }

    async fn connect(&self, alias: &str) -> Result<RemoteSender, AppError> {
        let alias = target::validate_target(alias)?.to_owned();
        let args = self.args.lock().expect("hosts args").get(&alias).cloned().unwrap_or_default();
        let resolved = target::resolve(&alias, &args).await?;
        let connection = SshConnection::connect(resolved, args, self.prompt_channel(&alias)).await?;

        let (events, mut incoming) = mpsc::unbounded_channel::<Event>();
        let host = alias.clone();
        tokio::spawn(async move {
            while let Some(Event::RepoChanged { root }) = incoming.recv().await {
                let announce = hosts().changed.lock().expect("hosts announce").clone();
                if let Some(announce) = announce {
                    announce(&host, &root);
                }
            }
        });
        let transport = AgentTransport::start(&connection, events).await?;
        // Best effort: a host without `claude` is still worth reviewing on.
        let channel_registered = agent::register_claude_channel(&connection).await;
        let probe = connection.probe();
        let info = HostInfo {
            platform: format!("{} {}", probe.os, probe.arch),
            git_version: probe.git_version.clone(),
            channel_registered,
        };
        let calls = transport.calls();
        self.connected
            .lock()
            .expect("hosts")
            .insert(alias, Connected { connection, transport, info });
        self.wake();
        Ok(calls)
    }

    /// Closes the connection to `alias`. A ControlMaster the user had already
    /// is left exactly as it was found.
    pub async fn disconnect(&self, alias: &str) {
        let host = self.connected.lock().expect("hosts").remove(alias);
        if let Some(host) = host {
            close(host).await;
        }
        self.wake();
    }

    /// The oldest question ssh is waiting on an answer to.
    pub fn prompt(&self) -> Option<PromptView> {
        self.prompts.lock().expect("hosts prompts").first().map(|(view, _)| view.clone())
    }

    /// Answers prompt `id`; `None` cancels it, which ssh reads as a refusal.
    pub fn answer(&self, id: u64, answer: Option<String>) {
        let mut prompts = self.prompts.lock().expect("hosts prompts");
        let Some(index) = prompts.iter().position(|(view, _)| view.id == id) else { return };
        let (_, prompt) = prompts.remove(index);
        drop(prompts);
        match answer {
            Some(value) => prompt.answer(value),
            None => prompt.cancel(),
        }
        self.wake();
    }

    /// Carries what ssh asks while dialling `alias` to the window.
    fn prompt_channel(&self, alias: &str) -> mpsc::UnboundedSender<Prompt> {
        let (tx, mut rx) = mpsc::unbounded_channel::<Prompt>();
        let host = alias.to_owned();
        tokio::spawn(async move {
            while let Some(prompt) = rx.recv().await {
                let hosts = hosts();
                let id = hosts.next_prompt.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let view = PromptView {
                    id,
                    host: host.clone(),
                    text: prompt.text.trim().to_owned(),
                    secret: prompt.is_secret(),
                };
                hosts.prompts.lock().expect("hosts prompts").push((view, prompt));
                hosts.wake();
            }
        });
        tx
    }
}

async fn close(mut host: Connected) {
    host.transport.shutdown().await;
    host.connection.disconnect().await;
}

/// The key `alias` offers, for the window to ask about before it is trusted.
pub async fn unknown_key(alias: &str, args: &[String]) -> Result<UnknownHostKey, AppError> {
    let resolved = target::resolve(alias, args).await?;
    host_key::fetch_unknown(&resolved.hostname, resolved.port).await
}

/// Records `key` as `alias`'s in the user's own `known_hosts`.
pub async fn trust(alias: &str, args: &[String], key: &UnknownHostKey) -> Result<(), AppError> {
    let resolved = target::resolve(alias, args).await?;
    host_key::trust(&resolved, key).await
}

impl Hosts {
    /// The saved options for `alias`.
    pub fn args(&self, alias: &str) -> Vec<String> {
        self.args.lock().expect("hosts args").get(alias).cloned().unwrap_or_default()
    }
}
