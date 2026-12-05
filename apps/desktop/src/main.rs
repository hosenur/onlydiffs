#![forbid(unsafe_code)]

#[allow(dead_code)]
mod agents;
mod ascii_wake;
mod cli;
#[allow(dead_code)]
mod engine;
mod file_icon;
mod icons;
mod palette;
mod panes;
mod projects;
mod review;
mod settings;
mod themes;
mod commit;
mod accept;
mod selection;
mod composer;
mod update;
#[allow(dead_code)]
mod syntax;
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
    settings: settings::Settings,
    /// Where settings are saved; `None` in tests and scenes, which never write.
    settings_path: Option<PathBuf>,
    settings_open: bool,
    /// Diff panes around the main one, how they are laid out, and which has focus (the
    /// main review is `panes::MAIN`). New panes split the focused one.
    panes: Vec<panes::DiffPane>,
    layout: panes::Node,
    focused_pane: u64,
    /// The pane filling the review area while zoomed; the others stay open behind it.
    zoomed: Option<u64>,
    next_pane: u64,
    /// Wakes the window when a pane's diff lands.
    waker: Option<rune::Waker>,
    generation: u64,
    recent_load: Arc<Latest<std::io::Result<Vec<Project>>>>,
    project_watch: Option<notify::RecommendedWatcher>,
    repos: Latest<Result<(Project, RepoDiff), String>>,
    /// Follows the open folder; a settled burst of writes reads it again.
    repo_watcher: RepoWatcher,
    /// Re-reads of the open folder, tagged with the root they read.
    reloads: Arc<Latest<(String, Result<RepoDiff, String>)>>,
    patches: Latest<(u64, Result<Patch, String>)>,
    /// The composer is open.
    composing: bool,
    /// Every reference put in the draft, by its pill's id; the draft's pills say which are
    /// still in the message, and where.
    references: Vec<(String, LineReference)>,
    next_reference: u64,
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
    /// A send went through: the window clears the text selection on its next poll.
    clear_selection: bool,
    /// The file row being accepted (or un-accepted), and the git call doing it.
    accepting: Option<String>,
    accepts: Latest<Result<(), String>>,
    /// Commit: the dialog when no agent takes it, the attempt in flight, and its outcome.
    commit_dialog: Option<commit::Dialog>,
    committing: bool,
    commit_jobs: Latest<commit::Done>,
    commit_note: Option<(Result<commit::Outcome, String>, std::time::Instant)>,
    /// Keeps the app current; `update` is its status as of the last poll.
    updater: Arc<update::Updater>,
    update: update::Status,
    /// The command palette, while it is open.
    palette: Option<palette::Open>,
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
            settings: settings::Settings::default(),
            settings_path: None,
            settings_open: false,
            panes: Vec::new(),
            layout: panes::Node::default(),
            focused_pane: panes::MAIN,
            zoomed: None,
            next_pane: 0,
            waker: None,
            generation: 0,
            recent_load: Arc::new(Latest::default().debounce(Duration::from_millis(40))),
            project_watch: None,
            repos: Latest::default(),
            repo_watcher: RepoWatcher::new(),
            reloads: Arc::new(Latest::default()),
            patches: Latest::default(),
            composing: false,
            references: Vec::new(),
            next_reference: 0,
            draft: TextEdit::new(""),
            sessions: None,
            chosen: None,
            agent_folders: Arc::new(Mutex::new(Vec::new())),
            session_check: Arc::new(Latest::default()),
            sending: false,
            sends: Latest::default(),
            sent: None,
            clear_selection: false,
            palette: None,
            accepting: None,
            accepts: Latest::default(),
            commit_dialog: None,
            committing: false,
            commit_jobs: Latest::default(),
            commit_note: None,
            updater: update::Updater::new(),
            update: update::Status::Idle,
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

    fn split(&self) -> bool {
        self.settings.diff_layout == settings::DiffLayout::Split
    }

    fn set_layout(&mut self, layout: settings::DiffLayout) {
        self.settings.diff_layout = layout;
        if let Some(path) = &self.settings_path
            && let Err(error) = self.settings.save(path)
        {
            self.error = Some(format!("Couldn't save settings: {error}"));
        }
    }

    /// Switches theme, and the window's light or dark appearance with it.
    fn set_theme(&mut self, id: &str, tx: &mut rune::Tx) {
        let theme = themes::find(id);
        tx.set_color_scheme(if theme.dark { ColorScheme::Dark } else { ColorScheme::Light });
        self.settings.theme = Some(theme.id.clone());
        if let Some(path) = &self.settings_path
            && let Err(error) = self.settings.save(path)
        {
            self.error = Some(format!("Couldn't save settings: {error}"));
        }
    }

    /// The theme picker: Vesper, then Rex's dark themes, then its light ones.
    fn choose_theme(&mut self, tx: &mut rune::Tx) {
        let current = self.settings.theme.clone().unwrap_or_else(|| themes::VESPER.into());
        let item = |theme: &themes::Theme| {
            rune::PopupItem::new(theme.id.clone(), theme.name.clone()).checked(theme.id == current)
        };
        let all = themes::all();
        let menu = rune::PopupMenu::new()
            .item(item(&all[0]))
            .separator()
            .items(all[1..].iter().filter(|theme| theme.dark).map(item))
            .separator()
            .items(all[1..].iter().filter(|theme| !theme.dark).map(item))
            .selected(current);
        tx.popup_menu(menu, "theme-choice", |s: &mut State, picked, tx| {
            if let Some(id) = picked {
                s.set_theme(id, tx);
            }
        });
    }

    fn open_settings(&mut self) {
        self.palette = None;
        self.settings_open = true;
    }

    fn close_settings(&mut self) {
        self.settings_open = false;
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

    fn send(&mut self) {
        if self.sending {
            return;
        }
        let Some(repo) = self.repo.as_ref() else { return };
        if self.draft.text.trim().is_empty() {
            self.sent = Some(Err("Write a message, or click a line to refer to it.".into()));
            return;
        }
        let Some(target) = self.target() else {
            self.sent = Some(Err(if self.ready_sessions().is_empty() {
                agents::claude::explain_unreachable(&[])
            } else {
                "Choose a Claude session first.".into()
            }));
            return;
        };
        let choice = target.clone();
        let tie = choice.tie.clone();
        let root = PathBuf::from(&repo.repo_path);
        // A session working anywhere but this folder reads the path in full.
        let base = (onlydiffs_core::services::paths::normalize(&tie.cwd)
            != onlydiffs_core::services::paths::normalize(&root))
        .then_some(root.as_path());
        let message = agents::compose_message(&self.message_parts(), base);
        self.sending = true;
        self.sent = None;
        self.sends.request((choice, message), |(choice, message)| {
            review::runtime().block_on(agents::deliver_choice(&choice, &message))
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
            .map(|file| (file.id.clone(), file.path.clone()));
        // An accepted file comes back as a staged row with a new id; stay on it.
        let kept = selected.and_then(|(id, path)| {
            let file = accept::follow(&repo.files, &id, &path)?;
            repo.files.iter().position(|other| other.id == file.id)
        });
        let index = kept.or((!repo.files.is_empty()).then_some(0));
        self.repo = Some(repo);
        self.reload_panes();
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
                    self.close_composer();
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
                    self.clear_panes();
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
            match result {
                // Sent: the chips, the draft and the selection go, which closes the composer;
                // the toolbar says where it went.
                Ok(to) => {
                    self.close_composer();
                    self.clear_selection = true;
                    self.note(Ok(commit::Outcome::Sent(to)));
                }
                Err(error) => self.sent = Some(Err(error)),
            }
            changed = true;
        }
        changed |= self.poll_panes();
        changed |= self.poll_commit();
        changed |= self.poll_accept();
        let update = self.updater.status();
        if update != self.update {
            self.update = update;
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
    state.patch = Some(Ok(Patch::Text(review::Text {
        diff: engine::diff_texts(before, after, engine::CONTEXT_LINES),
        old: syntax::highlight("src/review/rules.rs", before),
        new: syntax::highlight("src/review/rules.rs", after),
    })));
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
        channel: true,
        rex: None,
    }
}

/// A Claude session reachable only by typing into its Rex pane: the status shows Rex too.
fn rex_route_fixture(state: &mut State) {
    fixture(state);
    let mut session = claude_session(4242, "review rules", "/Code/review-workbench");
    session.channel = false;
    session.rex = Some(agents::rex::Pane { session_id: "session:1".into(), block_id: "block:1".into() });
    state.sessions = Some(vec![session]);
}

fn composer_fixture(state: &mut State) {
    fixture(state);
    state.sessions = Some(vec![
        claude_session(4242, "review rules", "/Code/review-workbench"),
        claude_session(4343, "shared ui", "/Code/shared-ui"),
    ]);
    state.chosen = Some(4242);
    state.draft = TextEdit::new("Replace ");
    state.compose(LineReference {
        path: "src/review/rules.rs".into(),
        line: Some(3),
        end: None,
        removed: true,
        text: "    if score > 5 {".into(),
        excerpt: Some("score > 5".into()),
    });
    state.draft.insert("with ");
    state.compose(LineReference {
        path: "src/review/rules.rs".into(),
        line: Some(3),
        end: None,
        removed: false,
        text: String::new(),
        excerpt: Some("change.touches_config() || score > 3".into()),
    });
    state.draft.insert("— why 3 rather than 5?");
}

fn split_fixture(state: &mut State) {
    fixture(state);
    state.settings.diff_layout = settings::DiffLayout::Split;
    let before = "## Command line\n\nonlydiffs projects list\nonlydiffs projects remove PROJECT\n```\n\nA short line:\nTest the repository services from the repo root, with a local\n";
    let after = "## Command line\n\nonlydiffs projects list\nonlydiffs projects remove PROJECT\nonlydiffs sessions [FOLDER ...]\nonlydiffs rex-sessions\n```\n\n`PROJECT` is a project's ID or a name only one project has, and removing one never touches the folders on disk.\n\n## Develop\n";
    state.patch = Some(Ok(Patch::plain(engine::diff_texts(
        before,
        after,
        engine::CONTEXT_LINES,
    ))));
}

fn palette_fixture(state: &mut State) {
    projects_fixture(state);
    fixture(state);
    state.toggle_palette();
}

fn panes_fixture(state: &mut State) {
    fixture(state);
    state.open_beside(1, panes::Place::Right);
    state.open_beside(2, panes::Place::Below);
}

fn settings_fixture(state: &mut State) {
    fixture(state);
    state.settings_open = true;
}

fn main_focused_fixture(state: &mut State) {
    panes_fixture(state);
    state.focus_pane(panes::MAIN);
}

fn long_fixture(state: &mut State) {
    panes_fixture(state);
    let before: String = (1..=300).map(|i| format!("line {i}\n")).collect();
    let after: String = (1..=300).map(|i| format!("line {i}{}\n", if i % 7 == 0 { " changed" } else { "" })).collect();
    state.patch = Some(Ok(Patch::plain(engine::diff_texts(&before, &after, 300))));
}

fn zoomed_fixture(state: &mut State) {
    panes_fixture(state);
    let id = state.panes[0].id;
    state.toggle_zoom(id);
}

fn rex_fixture(state: &mut State) {
    panes_fixture(state);
    state.settings.theme = Some("sonoran-dusk".into());
}

fn commit_fixture(state: &mut State) {
    fixture(state);
    state.sessions = Some(Vec::new());
    state.open_commit_dialog(None);
    state.commit_dialog.as_mut().unwrap().message = TextEdit::new("Raise the review threshold for config changes");
}

fn light_fixture(state: &mut State) {
    settings_fixture(state);
    state.settings.theme = Some("porcelain-morning".into());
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
    let settings_path = settings::Settings::path();
    let mut saved = settings_path
        .as_deref()
        .map(settings::Settings::load)
        .unwrap_or_default();
    if saved.theme.is_none() {
        // First run: start in Rex's theme when Rex is here, else Vesper, and keep it.
        saved.theme = Some(themes::rex_choice().unwrap_or_else(|| themes::VESPER.into()));
        if let Some(path) = &settings_path {
            let _ = saved.save(path);
        }
    }
    let dark = themes::find(saved.theme.as_deref().unwrap_or(themes::VESPER)).dark;
    let app = App::new(AppSpec::<State> {
        families: ("Inter", MONO_FAMILY),
        setup: Some(|state, waker| {
            state.recent_load.set_waker(waker.clone());
            state.repos.set_waker(waker.clone());
            state.reloads.set_waker(waker.clone());
            state.session_check.set_waker(waker.clone());
            state.sends.set_waker(waker.clone());
            state.commit_jobs.set_waker(waker.clone());
            state.accepts.set_waker(waker.clone());
            state.patches.set_waker(waker.clone());
            state.updater.set_waker(waker.clone());
            state.waker = Some(waker);
        }),
        poll: Some(|state, now, tx| {
            let repo_changed = state.poll();
            if std::mem::take(&mut state.clear_selection) {
                tx.clear_text_selection();
            }
            let wake_changed = state.home && state.wake.tick(now, tx);
            repo_changed || wake_changed
        }),
        scenes: &[
            ("review", fixture),
            ("composer", composer_fixture),
            ("split", split_fixture),
            ("palette", palette_fixture),
            ("panes", panes_fixture),
            ("settings", settings_fixture),
            ("rex-theme", rex_fixture),
            ("main-focused", main_focused_fixture),
            ("long", long_fixture),
            ("zoomed", zoomed_fixture),
            ("light-theme", light_fixture),
            ("commit", commit_fixture),
            ("rex-route", rex_route_fixture),
            ("projects", projects_fixture),
        ],
        ..AppSpec::new(
            "onlydiffs",
            WINDOW_SIZE,
            || State::new(String::new()),
            view::view,
        )
    })
    .on_key_capture(|state, key, _| {
        // ⌘K wherever focus is, a text field included, as the Tauri app had it.
        if key.is_command('k') && !key.mods.shift {
            state.toggle_palette();
            return true;
        }
        if key.is_command(',') {
            if state.settings_open {
                state.close_settings();
            } else {
                state.open_settings();
            }
            return true;
        }
        false
    })
    .color_scheme(if dark { ColorScheme::Dark } else { ColorScheme::Light })
    .titlebar(Titlebar::new(view::TOOLBAR_HEIGHT));
    let handle = app.handle();
    app.init(move || {
        let mut state = State::new(initial.clone());
        state.settings_path = settings_path.clone();
        state.settings = saved.clone();
        state
    })
        .on_ready(move |_| {
            handle.update(|state, _| {
                state.updater.start();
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
    fn the_layout_is_set_on_the_settings_page_and_keeps_the_file() {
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

        assert!(rt.find("split").is_none(), "the review has no layout switch");
        let (x, y) = rt.find("settings").expect("settings button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        let (x, y) = rt.find("layout/split").expect("split choice");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0 / 60.0);
        assert!(rt.state.split());
        let (x, y) = rt.find("close-settings").expect("done button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(3.0 / 60.0);
        assert_eq!(rt.state.selected, Some(0));
        assert!(rt.find("diff/src/review/rules.rs/true").is_some());
    }

    /// With no Claude session, Commit asks for a message and commits everything itself.
    #[test]
    fn commit_without_an_agent_asks_for_the_message_and_commits_everything() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(std::process::Command::new("git").arg("-C").arg(root).args(args).status().unwrap().success())
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(root.join("a.txt"), "a").unwrap();
        git(&["add", "a.txt"]);
        git(&["commit", "-qm", "first"]);
        std::fs::write(root.join("a.txt"), "changed").unwrap();

        let mut state = State::new(String::new());
        fixture(&mut state);
        state.repo.as_mut().unwrap().repo_path = root.to_string_lossy().into_owned();
        state.sessions = Some(Vec::new());
        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        let (x, y) = rt.find("commit").expect("commit button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("commit-dialog").is_some(), "no agent, so the dialog asks");

        let (x, y) = rt.find("commit-confirm").expect("commit in the dialog");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0 / 60.0);
        assert!(rt.find("commit-error").is_some(), "an empty message is refused");

        rt.update(|s, _| s.commit_dialog.as_mut().unwrap().message = TextEdit::new("Change a"));
        rt.frame(3.0 / 60.0);
        let (x, y) = rt.find("commit-confirm").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(4.0 / 60.0);
        let done = poll_until(&mut rt.state, |s| s.commit_note.is_some());
        assert!(done, "committing={} dialog={:?}", rt.state.committing, rt.state.commit_dialog.as_ref().map(|d| (d.message.text.clone(), d.error.clone())));
        assert!(rt.state.commit_dialog.is_none());
        assert!(matches!(
            &rt.state.commit_note,
            Some((Ok(commit::Outcome::Committed { subject, .. }), _)) if subject == "Change a"
        ));
        let status = std::process::Command::new("git").arg("-C").arg(root).args(["status", "--porcelain"]).output().unwrap();
        assert!(status.stdout.is_empty());
    }

    /// Accept in the title bar stages the file and the review stays on it; pressing it again
    /// takes it back out.
    #[test]
    fn accept_stages_the_file_and_the_review_follows_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(std::process::Command::new("git").arg("-C").arg(root).args(args).status().unwrap().success())
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        git(&["add", "a.txt"]);
        git(&["commit", "-qm", "first"]);
        std::fs::write(root.join("a.txt"), "changed\n").unwrap();
        let root_str = root.to_string_lossy().into_owned();

        let mut state = State::new(String::new());
        state.home = false;
        state.repo = Some(review::load_repo(&root_str).unwrap());
        state.selected = Some(0);
        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        let staged = |rt: &Runtime<State>| rt.state.repo.as_ref().unwrap().files.iter().map(|f| f.staged).collect::<Vec<_>>();
        assert_eq!(staged(&rt), [false]);

        let (x, y) = rt.find("accept/unstaged:a.txt").expect("accept in the title bar");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(poll_until(&mut rt.state, |s| s.repo.as_ref().unwrap().files.iter().all(|f| f.staged)));
        assert_eq!(rt.state.selected, Some(0), "the review stays on the accepted file");
        rt.update(|_, _| {});
        rt.frame(2.0 / 60.0);

        let (x, y) = rt.find("accept/staged:a.txt").expect("now it reads Accepted");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(3.0 / 60.0);
        assert!(poll_until(&mut rt.state, |s| s.repo.as_ref().unwrap().files.iter().all(|f| !f.staged)));
    }

    /// Dragging across code adds exactly what was selected as a chip, beside any clicked line.
    #[test]
    fn a_drag_across_code_adds_the_selection_as_a_chip() {
        for split in [false, true] {
            let mut state = State::new(String::new());
            fixture(&mut state);
            if split {
                state.settings.diff_layout = settings::DiffLayout::Split;
            }
            let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
            rt.frame(0.0);
            // From the middle of the added line 3 to the middle of line 4.
            let (x, y) = rt.find("line/src/review/rules.rs:3/false").expect("added line 3");
            let (_, y4) = rt.find("line/src/review/rules.rs:4/false").expect("line 4");
            let x = if split { x + 40.0 } else { x - 200.0 };
            rt.pointer_down(x, y);
            rt.pointer_move(x + 60.0, y);
            rt.pointer_move(x + 60.0, y4);
            rt.pointer_up(x + 60.0, y4);
            rt.frame(1.0 / 60.0);
            rt.frame(2.0 / 60.0);
            let chip = rt.state.held().last().copied().cloned().unwrap_or_else(|| panic!("split={split}: a chip"));
            eprintln!("split={split} {chip:?}");
            assert_eq!((chip.line, chip.end, chip.removed), (Some(3), Some(4), false), "split={split}");
            assert!(chip.excerpt.as_deref().is_some_and(|text| text.contains('\n')), "split={split}");
            assert_eq!(rt.state.held().len(), 1, "a drag isn't also a click");
        }
    }

    /// On the left of a split diff, a selection of removed lines counts in the old version.
    #[test]
    fn a_selection_on_the_left_of_a_split_diff_refers_to_the_old_lines() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        state.settings.diff_layout = settings::DiffLayout::Split;
        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        let (x, y) = rt.find("line/src/review/rules.rs:3 (removed)/true").expect("removed line 3, left");
        rt.pointer_down(x - 40.0, y);
        rt.pointer_move(x + 20.0, y);
        rt.pointer_up(x + 20.0, y);
        rt.frame(1.0 / 60.0);
        rt.frame(2.0 / 60.0);
        let chip = rt.state.held().last().copied().cloned().expect("a chip");
        assert_eq!((chip.line, chip.end, chip.removed), (Some(3), None, true));
        assert!(chip.excerpt.is_some());
    }

    /// The status shows the agent's icon, and Rex's beside it only when a message would be
    /// typed into a Rex pane; with the channel up, the channel takes it even in Rex.
    #[test]
    fn the_status_shows_rex_only_when_rex_delivers() {
        let render = |fixture: fn(&mut State)| {
            let mut state = State::new(String::new());
            fixture(&mut state);
            let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
            rt.frame(0.0);
            (rt.find("agent-icon").is_some(), rt.find("rex-icon").is_some())
        };
        assert_eq!(render(rex_route_fixture), (true, true));
        assert_eq!(render(composer_fixture), (true, false));
        // The channel and a Rex pane both: the channel wins, so no Rex.
        let both = |state: &mut State| {
            rex_route_fixture(state);
            state.sessions.as_mut().unwrap()[0].channel = true;
        };
        assert_eq!(render(both), (true, false));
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
        let reference = rt.state.held().last().copied().cloned().expect("a reference");
        assert_eq!(reference.line, Some(3));
        assert!(!reference.removed);
        assert!(rt.find("composer").is_some());

        let (x, y) = rt.find("line/src/review/rules.rs:3 (removed)/false").expect("removed line 3");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0 / 60.0);
        let held = rt.state.held();
        assert_eq!(held.len(), 2, "a second click adds a second reference, after the first");
        assert!(!held[0].removed && held[1].removed);
        assert_eq!(held[1].text, "    if score > 5 {");
        let pills: Vec<_> = rt.state.draft.pills().map(|(_, id)| id.to_owned()).collect();
        assert_eq!(pills.len(), 2, "both are pills in the message itself");

        // Deleting a pill's text takes the reference out of the message.
        rt.update(|s, _| {
            let (range, _) = s.draft.pills().next().unwrap();
            s.draft.set_caret(range.end);
            s.draft.key(&rune::KeyEvent { key: rune::Key::Backspace, mods: Default::default() }, None);
        });
        assert_eq!(rt.state.held().len(), 1);
        assert!(rt.state.held()[0].removed);

        rt.update(|s, _| s.close_composer());
        rt.frame(3.0 / 60.0);
        assert!(rt.find("composer").is_none());
    }

    #[test]
    fn the_palette_filters_moves_and_runs_from_the_keyboard() {
        let mut state = State::new(String::new());
        projects_fixture(&mut state);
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
        assert!(rt.find("palette").is_none());
        rt.update(|s, _| s.toggle_palette());
        rt.frame(1.0 / 60.0);
        assert!(rt.find("palette-input").is_some());
        let key = |key| rune::KeyEvent {
            key,
            mods: Default::default(),
        };
        rt.key(key(rune::Key::Text("review".into())));
        rt.frame(2.0 / 60.0);
        let rows: Vec<String> = rt.state.palette_rows().into_iter().map(|row| row.label).collect();
        assert_eq!(rows, ["src/review/rules.rs", "src/review/mod.rs", "tests/review_rules.rs"]);
        rt.key(key(rune::Key::Down));
        rt.frame(3.0 / 60.0);
        assert_eq!(rt.state.palette.as_ref().unwrap().highlight, 1);
        rt.key(key(rune::Key::Enter));
        rt.frame(4.0 / 60.0);
        assert_eq!(rt.state.selected, Some(1), "Return ran the highlighted row");
        assert!(rt.state.palette.is_none(), "running a row closes the palette");

        rt.update(|s, _| s.toggle_palette());
        rt.frame(5.0 / 60.0);
        rt.key(key(rune::Key::Escape));
        rt.frame(6.0 / 60.0);
        assert!(rt.state.palette.is_none(), "Escape closes it");
    }

    #[test]
    fn a_theme_is_picked_from_the_settings_page() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        state.settings_open = true;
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
        let (x, y) = rt.find("theme-choice").expect("the theme button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        let menu = rt.popup_menu().expect("the theme menu");
        assert!(menu.find("vesper").is_some_and(|item| item.is_checked()));
        assert!(menu.find("sonoran-dusk").is_some());
        rt.resolve_popup(Some("sonoran-dusk")).unwrap();
        rt.frame(2.0 / 60.0);
        assert_eq!(rt.state.settings.theme.as_deref(), Some("sonoran-dusk"));
    }

    #[test]
    fn a_file_opens_in_a_new_pane_from_its_context_menu_and_closes() {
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
        let id = rt.state.repo.as_ref().unwrap().files[1].id.clone();
        let (x, y) = rt.find(&format!("file/{id}")).expect("second file row");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);
        let menu = rt.popup_menu().expect("a context menu");
        assert!(menu.find("open-right").is_some_and(|item| item.is_enabled()));
        rt.resolve_popup(Some("open-right")).unwrap();
        rt.frame(2.0 / 60.0);
        assert_eq!(rt.state.panes.len(), 1);
        assert_eq!(rt.state.panes[0].path, "src/review/mod.rs");
        assert_eq!(rt.state.selected, Some(0), "the main pane keeps its file");
        assert!(poll_until(&mut rt.state, |s| s.panes[0].patch.is_some()));
        rt.frame(3.0 / 60.0);

        assert!(rt.popup_menu().is_none());
        // Another file below the new pane, which has focus.
        rt.update(|s, _| s.open_beside(0, panes::Place::Below));
        rt.frame(5.0 / 60.0);
        assert_eq!(rt.state.panes.len(), 2);
        let below = rt.state.panes[1].id;
        assert!(rt.find(&format!("pane/{below}")).is_some());
        rt.update(|s, _| s.close_pane(below));
        rt.frame(6.0 / 60.0);

        let id = rt.state.panes[0].id;
        // Zoom fills the review with one pane; restore brings the others back untouched.
        let (x, y) = rt.find(&format!("zoom-pane/{id}")).expect("the zoom button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(6.1 / 60.0);
        assert_eq!(rt.state.zoomed, Some(id));
        assert!(rt.find("line/src/review/rules.rs:3/false").is_none(), "the main review is hidden");
        assert_eq!(rt.state.panes.len(), 1, "zooming closes nothing");
        let (x, y) = rt.find(&format!("zoom-pane/{id}")).expect("the restore button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(6.2 / 60.0);
        assert_eq!(rt.state.zoomed, None);
        // A click on a diff line in the main review focuses it, and still opens the composer.
        let (x, y) = rt.find("line/src/review/rules.rs:3/false").expect("added line 3");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(6.5 / 60.0);
        assert_eq!(rt.state.focused_pane, panes::MAIN);
        assert!(!rt.state.held().is_empty());
        let (x, y) = rt.find(&format!("pane/{id}")).expect("the pane");
        rt.pointer_down(x, y + 60.0);
        rt.pointer_up(x, y + 60.0);
        rt.frame(6.8 / 60.0);
        assert_eq!(rt.state.focused_pane, id, "a click in the pane's body focuses it");
        let (x, y) = rt.find(&format!("close-pane/{id}")).expect("the pane's close button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(4.0 / 60.0);
        assert!(rt.state.panes.is_empty());
    }

    /// Sends a real message to a Claude session working in `ONLYDIFFS_LIVE_REPO`, over its
    /// channel or its Rex pane: `cargo test -- --ignored live_claude_send`.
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
        let here = std::path::Path::new(&root);
        state.chosen = state
            .ready_sessions()
            .iter()
            .find(|choice| choice.tie.cwd == here)
            .map(|choice| choice.tie.pid);
        assert!(state.target().is_some(), "sessions: {:?}", state.sessions);
        println!("route: {}", state.target().unwrap().route());
        state.compose(LineReference::file("README.md"));
        state.draft.insert(
            "This is a delivery test from the onlydiffs desktop app. Reply only with: received.",
        );
        state.send();
        assert!(state.sending);
        assert!(poll_until(&mut state, |s| !s.sending));
        println!("{:?} {:?}", state.sent, state.commit_note);
        assert!(matches!(state.commit_note, Some((Ok(commit::Outcome::Sent(_)), _))));
        assert!(state.draft.text.is_empty() && state.held().is_empty());
    }

    /// A message that went through clears the chips and the draft, closing the composer, and
    /// resets the text selection; the toolbar says where it went.
    #[test]
    fn a_sent_message_closes_the_composer_and_clears_the_selection() {
        let mut state = State::new(String::new());
        composer_fixture(&mut state);
        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.find("composer").is_some());
        rt.update(|s, _| {
            s.sending = true;
            s.sends.request((), |_| Ok("review rules".to_owned()));
        });
        assert!(poll_until(&mut rt.state, |s| !s.sending));
        assert!(rt.state.held().is_empty() && rt.state.draft.text.is_empty() && !rt.state.composing);
        assert!(rt.state.clear_selection, "the window clears the selection next");
        rt.update(|_, _| {});
        rt.frame(1.0 / 60.0);
        assert!(rt.find("composer").is_none());
        assert!(rt.find("commit-note").is_some(), "Sent to review rules, in the toolbar");
    }

    /// Typing into a Rex pane whose agent has quit is refused:
    /// `ONLYDIFFS_STALE_PANE=session:…/block:… ONLYDIFFS_STALE_PID=… cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_rex_refuses_a_pane_whose_agent_quit() {
        let pane = std::env::var("ONLYDIFFS_STALE_PANE").expect("ONLYDIFFS_STALE_PANE");
        let pid: u32 = std::env::var("ONLYDIFFS_STALE_PID").unwrap().parse().unwrap();
        let (session_id, block_id) = pane.split_once('/').unwrap();
        let pane = agents::rex::Pane {
            session_id: session_id.into(),
            block_id: block_id.into(),
        };
        let result = review::runtime().block_on(agents::rex::send(
            &pane,
            agents::rex::Agent::Claude,
            pid,
            "echo this must not run",
        ));
        println!("{result:?}");
        assert!(result.unwrap_err().contains("no longer running"));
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
