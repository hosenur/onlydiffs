#![forbid(unsafe_code)]

#[allow(dead_code)]
mod agents;
mod ascii_wake;
mod cli;
#[allow(dead_code)]
mod engine;
mod file_icon;
mod icons;
mod projects;
mod review;
mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

pub use agents::{Agent, LineReference, SessionChoice};

use onlydiffs_core::contract::{ChangeStatus, FileChange, RepoDiff};
use onlydiffs_core::services::watcher::RepoWatcher;
use projects::{Project, Projects};
use review::Patch;
use rune::{App, AppSpec, ColorScheme, Latest, TextEdit, Titlebar};

const WINDOW_SIZE: (f32, f32) = (960.0, 600.0);
const MONO_FAMILY: &str = "GeistMono Nerd Font Mono";
const MONO_FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/nerd/GeistMonoNerdFontMono-Regular.otf"),
    include_bytes!("../assets/fonts/nerd/GeistMonoNerdFontMono-Medium.otf"),
];

struct State {
    path: TextEdit,
    project_name: TextEdit,
    home: bool,
    projects: Vec<Project>,
    active_project: Option<String>,
    last_folder: HashMap<String, String>,
    wake: ascii_wake::Wake,
    repo: Option<RepoDiff>,
    selected: Option<usize>,
    patch: Option<Result<Patch, String>>,
    opening: bool,
    error: Option<String>,
    split: bool,
    generation: u64,
    recent_load: Arc<Latest<std::io::Result<Vec<Project>>>>,
    project_watch: Option<notify::RecommendedWatcher>,
    repos: Latest<Result<(Project, RepoDiff), String>>,
    /// Follows the open folder; a settled burst of writes reads it again.
    repo_watcher: RepoWatcher,
    /// Re-reads of the open folder, tagged with the root they read.
    reloads: Arc<Latest<(String, Result<RepoDiff, String>)>>,
    patches: Latest<(u64, Result<Patch, String>)>,
    /// The line the composer is about; `None` keeps it closed.
    reference: Option<LineReference>,
    draft: TextEdit,
    /// Claude sessions found for the open project; `None` until the first check lands.
    sessions: Option<Vec<SessionChoice>>,
    /// The session picked when more than one could take the message, by pid.
    chosen: Option<u32>,
    /// The open project's folders, read by the background session check.
    agent_folders: Arc<Mutex<Vec<PathBuf>>>,
    session_check: Arc<Latest<Vec<SessionChoice>>>,
    sending: bool,
    sends: Latest<Result<String, String>>,
    /// What the last send did, shown under the composer.
    sent: Option<Result<String, String>>,
}

/// How often to look for Claude sessions again, as GPUI's footer did.
const AGENT_POLL: Duration = Duration::from_secs(4);

enum OpenRequest {
    Quick(String),
    Folder { project: Project, path: String },
    Create { name: String, paths: Vec<String> },
}

impl OpenRequest {
    fn run(self) -> Result<(Project, RepoDiff), String> {
        let store = Projects::current();
        let (project, root, save) = match self {
            Self::Quick(path) => {
                let root = review::resolve(&path)?;
                let existing = store.as_ref().and_then(|store| {
                    store
                        .list()
                        .into_iter()
                        .find(|project| project.folders.contains(&root))
                });
                let save = existing.is_none();
                (
                    existing.unwrap_or_else(|| Project::single(root.clone())),
                    root,
                    save,
                )
            }
            Self::Folder { project, path } => (project, review::resolve(&path)?, false),
            Self::Create { name, paths } => {
                let project = Project::from_paths(&name, &paths)?;
                let root = project.folders[0].clone();
                (project, root, true)
            }
        };
        let repo = review::load_repo(&root)?;
        if save && let Some(store) = store {
            store
                .remember(&project)
                .map_err(|error| format!("Couldn't save {}: {error}", project.name))?;
        }
        Ok((project, repo))
    }
}

impl State {
    fn new(path: String) -> Self {
        Self {
            path: TextEdit::new(path),
            project_name: TextEdit::new(""),
            home: true,
            projects: Vec::new(),
            active_project: None,
            last_folder: HashMap::new(),
            wake: ascii_wake::Wake::default(),
            repo: None,
            selected: None,
            patch: None,
            opening: false,
            error: None,
            split: false,
            generation: 0,
            recent_load: Arc::new(Latest::default().debounce(Duration::from_millis(40))),
            project_watch: None,
            repos: Latest::default(),
            repo_watcher: RepoWatcher::new(),
            reloads: Arc::new(Latest::default()),
            patches: Latest::default(),
            reference: None,
            draft: TextEdit::new(""),
            sessions: None,
            chosen: None,
            agent_folders: Arc::new(Mutex::new(Vec::new())),
            session_check: Arc::new(Latest::default()),
            sending: false,
            sends: Latest::default(),
            sent: None,
        }
    }

    fn open(&mut self) {
        let path = self.path.text.trim().to_owned();
        if path.is_empty() {
            self.error = Some("Enter a repository path.".into());
        } else {
            self.request(OpenRequest::Quick(path));
        }
    }

    fn projects(&mut self) {
        self.repos.cancel();
        self.opening = false;
        self.error = None;
        self.home = true;
    }

    fn current_project(&self) -> Option<&Project> {
        let id = self.active_project.as_deref()?;
        self.projects.iter().find(|project| project.id == id)
    }

    fn open_project(&mut self, id: &str) {
        if self.active_project.as_deref() == Some(id) && self.repo.is_some() {
            self.repos.cancel();
            self.opening = false;
            self.error = None;
            self.home = false;
            self.wake = ascii_wake::Wake::default();
        } else if let Some(project) = self
            .projects
            .iter()
            .find(|project| project.id == id)
            .cloned()
        {
            let path = self
                .last_folder
                .get(id)
                .filter(|folder| project.folders.contains(folder))
                .or_else(|| project.folders.first())
                .cloned();
            if let Some(path) = path {
                self.request(OpenRequest::Folder { project, path });
            }
        }
    }

    fn open_folder(&mut self, path: &str) {
        if self
            .repo
            .as_ref()
            .is_some_and(|repo| repo.repo_path == path)
        {
            self.repos.cancel();
            self.opening = false;
            self.error = None;
        } else if let Some(project) = self.current_project().cloned() {
            self.request(OpenRequest::Folder {
                project,
                path: path.to_owned(),
            });
        }
    }

    fn choose_folders(&mut self, tx: &mut rune::Tx) {
        tx.open_files(
            rune::FileDialogOptions {
                title: "Choose Git folders for the project".into(),
                allow_directories: true,
                ..Default::default()
            },
            |state: &mut Self, answer, _| match answer {
                Ok(Some(paths)) if !paths.is_empty() => state.request(OpenRequest::Create {
                    name: state.project_name.text.to_owned(),
                    paths: paths
                        .into_iter()
                        .map(|path| path.to_string_lossy().into_owned())
                        .collect(),
                }),
                Ok(Some(_)) => {}
                Ok(None) => {}
                Err(error) => state.error = Some(error.to_string()),
            },
        );
    }

    fn refresh(&mut self) {
        if let Some(repo) = &self.repo {
            reload(&self.reloads, repo.repo_path.clone());
        }
    }

    /// Claude sessions that would take a message now.
    fn ready_sessions(&self) -> Vec<&SessionChoice> {
        self.sessions
            .iter()
            .flatten()
            .filter(|choice| choice.tie.agent == Agent::Claude && choice.unavailable.is_none())
            .collect()
    }

    /// Where a message would go: the picked session, or the only one there is.
    fn target(&self) -> Option<&SessionChoice> {
        let ready = self.ready_sessions();
        ready
            .iter()
            .find(|choice| Some(choice.tie.pid) == self.chosen)
            .or_else(|| (ready.len() == 1).then(|| &ready[0]))
            .copied()
    }

    fn check_agents(&self) {
        check_agents(&self.session_check, &self.agent_folders);
    }

    fn compose(&mut self, reference: LineReference) {
        if self.reference.as_ref() != Some(&reference) {
            self.reference = Some(reference);
            self.sent = None;
        }
    }

    fn close_composer(&mut self) {
        self.reference = None;
        self.sent = None;
    }

    fn send(&mut self) {
        if self.sending {
            return;
        }
        let (Some(reference), Some(repo)) = (&self.reference, &self.repo) else {
            return;
        };
        let Some(target) = self.target() else {
            self.sent = Some(Err(if self.ready_sessions().is_empty() {
                agents::claude::explain_unreachable(&[])
            } else {
                "Choose a Claude session first.".into()
            }));
            return;
        };
        let tie = target.tie.clone();
        let root = PathBuf::from(&repo.repo_path);
        // A session working anywhere but this folder reads the path in full.
        let base = (onlydiffs_core::services::paths::normalize(&tie.cwd)
            != onlydiffs_core::services::paths::normalize(&root))
        .then_some(root.as_path());
        let message = agents::compose_message(reference, &self.draft.text, base);
        self.sending = true;
        self.sent = None;
        self.sends.request((tie, message), |(tie, message)| {
            review::runtime().block_on(agents::deliver_to(&tie, &message))
        });
    }

    /// Starts following `root`; re-watching the folder already followed is free.
    fn watch(&self, root: &str) {
        let reloads = Arc::clone(&self.reloads);
        let path = root.to_owned();
        self.repo_watcher
            .watch(root.into(), move || reload(&reloads, path.clone()));
    }

    /// Takes a fresh read of the folder on screen without leaving the file being read:
    /// the same file stays selected and its old diff stays up until the new one lands.
    fn apply_reload(&mut self, repo: RepoDiff) {
        let selected = self
            .repo
            .as_ref()
            .and_then(|old| old.files.get(self.selected?))
            .map(|file| file.id.clone());
        let kept = selected.and_then(|id| repo.files.iter().position(|file| file.id == id));
        let index = kept.or((!repo.files.is_empty()).then_some(0));
        self.repo = Some(repo);
        match index {
            Some(index) => self.load_patch(index, kept.is_none()),
            None => {
                self.generation += 1;
                self.selected = None;
                self.patch = None;
            }
        }
    }

    fn request(&mut self, request: OpenRequest) {
        self.opening = true;
        self.error = None;
        self.repos.request(request, OpenRequest::run);
    }

    fn select(&mut self, index: usize) {
        self.load_patch(index, true);
    }

    fn load_patch(&mut self, index: usize, clear: bool) {
        let Some(repo) = &self.repo else { return };
        let Some(file) = repo.files.get(index).cloned() else {
            return;
        };
        let root = repo.repo_path.clone();
        self.selected = Some(index);
        if clear {
            self.patch = None;
        }
        self.generation += 1;
        let generation = self.generation;
        self.patches.request((root, file), move |(root, file)| {
            (generation, review::load_patch(Path::new(&root), &file))
        });
    }

    fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(Ok(projects)) = self.recent_load.take()
            && self.projects != projects
        {
            self.projects = projects;
            if !self.home
                && !self.opening
                && let Some(id) = self.active_project.clone()
            {
                match self.current_project() {
                    None => self.projects(),
                    Some(project)
                        if self
                            .repo
                            .as_ref()
                            .is_some_and(|repo| !project.folders.contains(&repo.repo_path)) =>
                    {
                        self.active_project = None;
                        self.open_project(&id);
                    }
                    _ => {}
                }
            }
            changed = true;
        }
        if let Some(result) = self.repos.take() {
            self.opening = false;
            match result {
                Ok((project, repo)) => {
                    if !self.projects.iter().any(|known| known.id == project.id) {
                        self.projects.push(project.clone());
                    }
                    self.last_folder
                        .insert(project.id.clone(), repo.repo_path.clone());
                    if let Ok(mut folders) = self.agent_folders.lock() {
                        *folders = project.folders.iter().map(PathBuf::from).collect();
                    }
                    if self.active_project.as_deref() != Some(project.id.as_str()) {
                        self.chosen = None;
                    }
                    self.reference = None;
                    self.check_agents();
                    self.active_project = Some(project.id);
                    self.project_name = TextEdit::new("");
                    self.home = false;
                    self.wake = ascii_wake::Wake::default();
                    let previous = self
                        .repo
                        .as_ref()
                        .filter(|old| old.repo_path == repo.repo_path)
                        .and_then(|old| old.files.get(self.selected?))
                        .and_then(|old| repo.files.iter().position(|file| file.id == old.id));
                    self.generation += 1;
                    self.selected = None;
                    self.patch = None;
                    let has_changes = !repo.files.is_empty();
                    self.watch(&repo.repo_path);
                    self.repo = Some(repo);
                    if has_changes {
                        self.select(previous.unwrap_or(0));
                    }
                }
                Err(error) => self.error = Some(error),
            }
            changed = true;
        }
        if let Some((root, result)) = self.reloads.take()
            && !self.opening
            && self.repo.as_ref().is_some_and(|repo| repo.repo_path == root)
        {
            match result {
                Ok(repo) => self.apply_reload(repo),
                Err(error) => self.error = Some(error),
            }
            changed = true;
        }
        if let Some(sessions) = self.session_check.take() {
            if self.chosen.is_some_and(|pid| {
                !sessions
                    .iter()
                    .any(|choice| choice.tie.pid == pid && choice.unavailable.is_none())
            }) {
                self.chosen = None;
            }
            self.sessions = Some(sessions);
            changed = true;
        }
        if let Some(result) = self.sends.take() {
            self.sending = false;
            if result.is_ok() {
                self.draft = TextEdit::new("");
            }
            self.sent = Some(result);
            changed = true;
        }
        if let Some((generation, patch)) = self.patches.take()
            && generation == self.generation
        {
            self.patch = Some(patch);
            changed = true;
        }
        changed
    }
}

fn check_agents(check: &Latest<Vec<SessionChoice>>, folders: &Mutex<Vec<PathBuf>>) {
    let folders = folders.lock().map(|folders| folders.clone()).unwrap_or_default();
    if !folders.is_empty() {
        check.request(folders, |folders| {
            review::runtime().block_on(agents::session_choices(&folders))
        });
    }
}

fn reload(reloads: &Latest<(String, Result<RepoDiff, String>)>, root: String) {
    reloads.request(root, |root| {
        let result = review::load_repo(&root);
        (root, result)
    });
}

fn fixture(state: &mut State) {
    state.home = false;
    projects_fixture(state);
    state.active_project = state.projects.first().map(|project| project.id.clone());
    let before = "pub fn review(change: &Change) -> Verdict {\n    let score = change.risk();\n    if score > 5 {\n        return Verdict::Inspect;\n    }\n    Verdict::Approve\n}\n";
    let after = "pub fn review(change: &Change) -> Verdict {\n    let score = change.risk();\n    if change.touches_config() || score > 3 {\n        return Verdict::Inspect;\n    }\n    Verdict::Approve\n}\n";
    let file = |path: &str, staged, additions, deletions| FileChange {
        id: path.into(),
        path: path.into(),
        old_path: None,
        status: ChangeStatus::Modified,
        staged,
        additions,
        deletions,
        binary: false,
        error: None,
    };
    state.path = TextEdit::new("~/Code/review-workbench");
    state.repo = Some(RepoDiff {
        repo_path: "/Code/review-workbench".into(),
        branch: "feature/review-rules".into(),
        head: "7b31d49".into(),
        files: vec![
            file("src/review/rules.rs", false, 1, 1),
            file("src/review/mod.rs", false, 4, 2),
            file("tests/review_rules.rs", true, 12, 0),
        ],
    });
    state.selected = Some(0);
    state.patch = Some(Ok(Patch::Text(engine::diff_texts(
        before,
        after,
        engine::CONTEXT_LINES,
    ))));
}

fn claude_session(pid: u32, title: &str, cwd: &str) -> SessionChoice {
    SessionChoice {
        tie: agents::Tie {
            agent: Agent::Claude,
            pid,
            cwd: cwd.into(),
            title: Some(title.into()),
        },
        unavailable: None,
    }
}

fn composer_fixture(state: &mut State) {
    fixture(state);
    state.sessions = Some(vec![
        claude_session(4242, "review rules", "/Code/review-workbench"),
        claude_session(4343, "shared ui", "/Code/shared-ui"),
    ]);
    state.chosen = Some(4242);
    state.reference = Some(LineReference {
        path: "src/review/rules.rs".into(),
        line: Some(3),
        removed: false,
        text: "    if change.touches_config() || score > 3 {".into(),
    });
    state.draft = TextEdit::new("Why 3 rather than 5?");
}

fn projects_fixture(state: &mut State) {
    let mut workbench = Project::single("/Code/review-workbench".into());
    workbench.folders.push("/Code/shared-ui".into());
    state.projects = vec![
        workbench,
        Project::single("/Code/site".into()),
        Project::single("/Code/rust-tools".into()),
    ];
}

fn main() {
    if let Some(status) = cli::run(std::env::args().skip(1).collect()) {
        std::process::exit(status);
    }
    // Register alongside Rune's built-in Inter, so only the mono family changes.
    for font in MONO_FONTS {
        rune::text::add_font(*font);
    }
    let initial = std::env::var("ONLYDIFFS_REPO_PATH").unwrap_or_default();
    let app = App::new(AppSpec::<State> {
        families: ("Inter", MONO_FAMILY),
        setup: Some(|state, waker| {
            state.recent_load.set_waker(waker.clone());
            state.repos.set_waker(waker.clone());
            state.reloads.set_waker(waker.clone());
            state.session_check.set_waker(waker.clone());
            state.sends.set_waker(waker.clone());
            state.patches.set_waker(waker);
        }),
        poll: Some(|state, now, tx| {
            let repo_changed = state.poll();
            let wake_changed = state.home && state.wake.tick(now, tx);
            repo_changed || wake_changed
        }),
        scenes: &[
            ("review", fixture),
            ("composer", composer_fixture),
            ("projects", projects_fixture),
        ],
        ..AppSpec::new(
            "onlydiffs",
            WINDOW_SIZE,
            || State::new(String::new()),
            view::view,
        )
    })
    .color_scheme(ColorScheme::Dark)
    .titlebar(Titlebar::new(view::TOOLBAR_HEIGHT));
    let handle = app.handle();
    app.init(move || State::new(initial.clone()))
        .on_ready(move |_| {
            handle.update(|state, _| {
                if let Some(store) = Projects::current() {
                    let load = Arc::clone(&state.recent_load);
                    let watch_store = store.clone();
                    match store
                        .watch(move || load.request(watch_store.clone(), |store| store.try_list()))
                    {
                        Ok(watcher) => state.project_watch = Some(watcher),
                        Err(error) => eprintln!("Couldn't watch projects: {error}"),
                    }
                    state.recent_load.request(store, |store| store.try_list());
                }
                let check = Arc::clone(&state.session_check);
                let folders = Arc::clone(&state.agent_folders);
                std::thread::spawn(move || {
                    loop {
                        std::thread::sleep(AGENT_POLL);
                        check_agents(&check, &folders);
                    }
                });
                if !state.path.text.is_empty() && state.repo.is_none() {
                    state.open();
                }
            })
        })
        .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn bundled_nerd_font_faces_share_the_mono_family() {
        for font in MONO_FONTS {
            assert!(
                rune::text::add_font(*font)
                    .iter()
                    .any(|family| family == MONO_FAMILY)
            );
        }
    }

    #[test]
    fn toggling_split_keeps_the_selected_file() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        let mut rt = Runtime::new(
            state,
            view::view,
            WINDOW_SIZE,
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.frame(0.0);
        assert!(rt.find("diff/src/review/rules.rs/false").is_some());

        let (x, y) = rt.find("split").expect("split button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);

        assert!(rt.state.split);
        assert_eq!(rt.state.selected, Some(0));
        assert!(rt.find("diff/src/review/rules.rs/true").is_some());
    }

    fn poll_until(state: &mut State, done: impl Fn(&State) -> bool) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            state.poll();
            if done(state) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn writing_to_the_open_folder_updates_the_review() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(&root)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-q"]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "initial",
        ]);
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        let mut state = State::new(String::new());
        state.request(OpenRequest::Folder {
            project: Project::single(root.to_string_lossy().into_owned()),
            path: root.to_string_lossy().into_owned(),
        });
        assert!(
            poll_until(&mut state, |s| s
                .repo
                .as_ref()
                .is_some_and(|repo| repo.files.len() == 1)),
            "open: {:?} {:?}",
            state.error,
            state.repo.as_ref().map(|repo| &repo.files)
        );
        // Let the watch go live before writing.
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(root.join("b.txt"), "two\n").unwrap();
        assert!(
            poll_until(&mut state, |s| s
                .repo
                .as_ref()
                .is_some_and(|repo| repo.files.len() == 2)),
            "the new file should appear without a refresh"
        );
        assert_eq!(state.selected, Some(0));
    }

    #[test]
    fn clicking_a_diff_line_opens_the_composer_on_it() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        let mut rt = Runtime::new(
            state,
            view::view,
            WINDOW_SIZE,
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.frame(0.0);
        assert!(rt.find("composer").is_none());
        let (x, y) = rt.find("line/src/review/rules.rs:3/false").expect("added line 3");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        let reference = rt.state.reference.clone().expect("a reference");
        assert_eq!(reference.line, Some(3));
        assert!(!reference.removed);
        assert!(rt.find("composer").is_some());

        let (x, y) = rt.find("line/src/review/rules.rs:3 (removed)/false").expect("removed line 3");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0 / 60.0);
        assert!(rt.state.reference.as_ref().unwrap().removed);
        assert_eq!(rt.state.reference.as_ref().unwrap().text, "    if score > 5 {");

        let (x, y) = rt.find("close-composer").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(3.0 / 60.0);
        assert!(rt.find("composer").is_none());
    }

    /// Sends a real message to a Claude session started with the onlydiffs channel in
    /// `ONLYDIFFS_LIVE_REPO`: `cargo test -- --ignored live_claude_send`.
    #[test]
    #[ignore]
    fn live_claude_send() {
        let root = std::env::var("ONLYDIFFS_LIVE_REPO").expect("ONLYDIFFS_LIVE_REPO");
        let mut state = State::new(String::new());
        state.request(OpenRequest::Folder {
            project: Project::single(root.clone()),
            path: root.clone(),
        });
        assert!(poll_until(&mut state, |s| s.repo.is_some() && s.sessions.is_some()));
        assert!(state.target().is_some(), "sessions: {:?}", state.sessions);
        state.reference = Some(LineReference::file("README.md"));
        state.draft = TextEdit::new(
            "This is a delivery test from the onlydiffs desktop app. Reply only with: received.",
        );
        state.send();
        assert!(state.sending);
        assert!(poll_until(&mut state, |s| s.sent.is_some()));
        println!("{:?}", state.sent);
        assert!(matches!(state.sent, Some(Ok(_))));
        assert!(state.draft.text.is_empty());
    }

    #[test]
    fn with_several_sessions_nothing_is_sent_until_one_is_picked() {
        let mut state = State::new(String::new());
        composer_fixture(&mut state);
        state.chosen = None;
        assert!(state.target().is_none());
        state.send();
        assert!(!state.sending);
        assert_eq!(
            state.sent,
            Some(Err("Choose a Claude session first.".into()))
        );
        state.chosen = Some(4343);
        assert_eq!(state.target().unwrap().tie.pid, 4343);

        // One session needs no choice; an unreachable one is never a target.
        let mut only = claude_session(7, "solo", "/Code/review-workbench");
        state.sessions = Some(vec![only.clone()]);
        state.chosen = None;
        assert_eq!(state.target().unwrap().tie.pid, 7);
        only.unavailable = Some("no channel");
        state.sessions = Some(vec![only]);
        assert!(state.target().is_none());
    }

    #[test]
    fn a_reload_keeps_the_file_being_read_and_its_diff() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        state.selected = Some(1);
        let mut repo = state.repo.clone().unwrap();
        // A new file sorts in ahead of the one being read.
        let mut added = repo.files[0].clone();
        added.id = "src/aaa.rs".into();
        added.path = "src/aaa.rs".into();
        repo.files.insert(0, added);
        let generation = state.generation;
        state.apply_reload(repo);
        assert_eq!(state.selected, Some(2));
        assert_eq!(
            state.repo.as_ref().unwrap().files[2].id,
            "src/review/mod.rs"
        );
        assert!(state.patch.is_some(), "the old diff stays up until the new one lands");
        assert!(state.generation > generation, "a stale patch reply is discarded");

        let mut clean = state.repo.clone().unwrap();
        clean.files.clear();
        state.apply_reload(clean);
        assert_eq!(state.selected, None);
        assert!(state.patch.is_none());
    }

    #[test]
    fn projects_button_returns_to_the_picker_and_keeps_the_review() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        let mut rt = Runtime::new(
            state,
            view::view,
            WINDOW_SIZE,
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.frame(0.0);
        let (x, y) = rt.find("project-home").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("ascii-wake").is_some());
        assert!(rt.find("project-bar").is_none());
        assert_eq!(rt.state.selected, Some(0));
        let id = rt.state.projects[0].id.clone();
        let (x, y) = rt.find(&format!("project/{id}")).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("project-bar").is_some());
        assert!(rt.find("folder//Code/shared-ui").is_some());
        assert!(rt.find("diff/src/review/rules.rs/false").is_some());
    }
}
