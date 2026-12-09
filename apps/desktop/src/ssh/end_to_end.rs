//! A repository on an SSH host, read, watched, staged and committed through a real
//! `sshd` and the real agent.
//!
//! Ignored by default: it starts a daemon on a loopback port and needs the agent built
//! for this machine. Run it with
//!
//! ```text
//! cargo build --release --manifest-path crates/Cargo.toml -p onlydiffs-agent
//! cargo test --manifest-path apps/desktop/Cargo.toml -- --ignored end_to_end
//! ```
//!
//! The daemon reads only its own config, keys and `known_hosts`, and every session it
//! runs gets a `HOME` inside its temp directory: the agent it installs, and anything it
//! registers with Claude Code, never touch the `~/.onlydiffs` or Claude config of
//! whoever runs it.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use onlydiffs_core::contract::ChangeStatus;
use onlydiffs_core::error::AppError;
use onlydiffs_core::services::diff;
use tempfile::TempDir;

use crate::review::{self, Place};
use crate::ssh::hosts::{self, hosts};

fn sshd_binary() -> Option<PathBuf> {
    ["/usr/sbin/sshd", "/usr/local/sbin/sshd", "/opt/homebrew/sbin/sshd"]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.exists())
}

fn keygen(path: &Path, comment: &str) {
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", comment, "-f"])
        .arg(path)
        .stdin(Stdio::null())
        .status()
        .expect("ssh-keygen runs");
    assert!(status.success(), "ssh-keygen failed for {}", path.display());
}

/// Polls the app until `done`, or for at most 20 seconds.
fn poll(state: &mut crate::State, done: impl Fn(&crate::State) -> bool) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        state.poll();
        if done(state) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

struct Sshd {
    dir: TempDir,
    port: u16,
    child: Child,
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Sshd {
    fn start() -> Option<Self> {
        let sshd = sshd_binary()?;
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        keygen(&root.join("host_ed25519"), "onlydiffs-test-host");
        keygen(&root.join("client"), "onlydiffs-test-client");
        std::fs::copy(root.join("client.pub"), root.join("authorized_keys")).unwrap();
        std::fs::create_dir(root.join("home")).unwrap();

        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let config = format!(
            "Port {port}\n\
             ListenAddress 127.0.0.1\n\
             HostKey {root}/host_ed25519\n\
             PidFile {root}/sshd.pid\n\
             AuthorizedKeysFile {root}/authorized_keys\n\
             PasswordAuthentication no\n\
             KbdInteractiveAuthentication no\n\
             UsePAM no\n\
             StrictModes no\n\
             ForceCommand HOME='{root}/home'; export HOME; eval \"$SSH_ORIGINAL_COMMAND\"\n",
            root = root.display()
        );
        std::fs::write(root.join("sshd_config"), config).unwrap();
        let child = Command::new(sshd)
            .arg("-D")
            .arg("-f")
            .arg(root.join("sshd_config"))
            .arg("-E")
            .arg(root.join("sshd.log"))
            .stdin(Stdio::null())
            .spawn()
            .ok()?;
        let daemon = Self { dir, port, child };
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", daemon.port)).is_ok() {
                return Some(daemon);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    /// This daemon's identity and `known_hosts` only, and none of the user's own config.
    fn args(&self) -> Vec<String> {
        let dir = self.dir.path();
        [
            "-F",
            "/dev/null",
            "-i",
            &dir.join("client").to_string_lossy(),
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            &format!("UserKnownHostsFile={}", dir.join("known_hosts").display()),
            "-o",
            "GlobalKnownHostsFile=/dev/null",
            "-p",
            &self.port.to_string(),
        ]
        .map(String::from)
        .to_vec()
    }
}

#[test]
#[ignore = "starts an sshd and needs the agent built; run with --ignored"]
fn end_to_end_a_hosts_repository_works_like_a_local_one() {
    let Some(daemon) = Sshd::start() else {
        eprintln!("no sshd here; skipping");
        return;
    };
    let work = daemon.home().join("work/app");
    std::fs::create_dir_all(work.join("sub")).unwrap();
    git(&work, &["init", "-q"]);
    git(&work, &["config", "user.email", "test@example.com"]);
    git(&work, &["config", "user.name", "Test"]);
    std::fs::write(work.join("a.txt"), "one\n").unwrap();
    std::fs::write(work.join("sub/keep.txt"), "kept\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-qm", "first"]);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    std::fs::write(work.join("new.txt"), "new\n").unwrap();

    let host = "127.0.0.1";
    let args = daemon.args();
    hosts().set_args(host, args.clone());
    let runtime = review::runtime();

    // A first connection is a question about the host's key, not a silent accept.
    let unknown = runtime.block_on(review::resolve_remote(host, "~/work/app")).unwrap_err();
    assert!(matches!(unknown, AppError::SshUnknownHost(_)), "{unknown:?}");
    let key = runtime.block_on(hosts::unknown_key(host, &args)).unwrap();
    assert!(key.fingerprint.starts_with("SHA256:"), "{key:?}");
    runtime.block_on(hosts::trust(host, &args, &key)).unwrap();

    // `~` is the host's home; a folder inside the repository resolves to its root.
    let root = runtime.block_on(review::resolve_remote(host, "~/work/app/sub")).unwrap();
    assert!(root.ends_with("/work/app"), "{root}");
    let missing = runtime.block_on(review::resolve_remote(host, "~")).unwrap_err();
    assert!(missing.message().contains("Not a Git repository"), "{missing:?}");
    let info = hosts().info(host).expect("connected");
    assert!(!info.git_version.is_empty());

    let place = Place { host: Some(host.into()), root: root.clone() };
    let repo = review::load_repo(&place).unwrap();
    let mut changed: Vec<_> = repo.files.iter().map(|file| (file.path.as_str(), file.status)).collect();
    changed.sort_by_key(|(path, _)| *path);
    assert_eq!(changed, [("a.txt", ChangeStatus::Modified), ("new.txt", ChangeStatus::Untracked)]);
    let a = repo.files.iter().find(|file| file.path == "a.txt").unwrap();
    let review::Patch::Text(patch) = review::load_patch(&place, a).unwrap() else { panic!("a text diff") };
    assert!(!patch.rows.is_empty());
    let listed = review::list_files(&place).unwrap();
    assert!(listed.contains(&"sub/keep.txt".to_owned()), "{listed:?}");
    assert!(matches!(review::load_unchanged(&place, "sub/keep.txt"), Ok(review::Patch::Text(_))));

    // Opened the way the window opens it. After the first load, everything finds the
    // repository through `State::place`: the host, and the root as the host writes it.
    let mut state = crate::State::new(String::new());
    state.request(crate::OpenRequest::Remote { host: host.to_owned(), path: "~/work/app".into() });
    let opened = poll(&mut state, |s| s.repo.is_some() && s.patch.is_some() && !s.all_files.is_empty());
    assert!(opened, "error: {:?}", state.error);
    assert_eq!(state.error, None, "nothing failed after the first load");
    assert_eq!(state.repo.as_ref().unwrap().repo_path, root, "the root, without the host in front");
    assert_eq!(state.place(), Some(place.clone()));
    assert!(matches!(state.patch, Some(Ok(_))), "the first file's diff loaded");
    assert!(state.all_files.contains(&"sub/keep.txt".to_owned()), "{:?}", state.all_files);
    state.refresh();
    assert!(poll(&mut state, |s| !s.opening && s.repo.is_some()) && state.error.is_none(), "{:?}", state.error);

    // The host watches the repository and says when it changes.
    let (told, heard) = std::sync::mpsc::channel();
    hosts().on_change(move |host, root| {
        let _ = told.send((host.to_owned(), root.to_owned()));
    });
    let remote = runtime.block_on(place.repository()).unwrap();
    runtime.block_on(remote.set_watched(true)).unwrap();
    std::fs::write(work.join("a.txt"), "three\n").unwrap();
    let (said_host, said_root) = heard.recv_timeout(Duration::from_secs(15)).expect("a change from the host");
    assert_eq!((said_host.as_str(), said_root.as_str()), (host, root.as_str()));

    // Staged and committed on the host.
    runtime.block_on(diff::stage_file(&remote, "a.txt", None)).unwrap();
    let staged = review::load_repo(&place).unwrap();
    assert!(staged.files.iter().any(|file| file.path == "a.txt" && file.staged));
    let head = runtime.block_on(remote.commit_all("Change a, add new")).unwrap();
    assert!(head.ends_with(" Change a, add new"), "{head}");
    assert!(review::load_repo(&place).unwrap().files.is_empty());

    // The agent went into the session's home, as `current`.
    assert!(daemon.home().join(".onlydiffs/agent/current").exists());

    runtime.block_on(hosts().disconnect(host));
    assert_eq!(hosts().info(host), None);
}
