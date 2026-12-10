#![forbid(unsafe_code)]

#[allow(dead_code)]
mod agents;
mod cli;
#[allow(dead_code)]
mod engine;
mod file_icon;
mod file_icons_table;
mod icons;
mod palette;
mod panes;
mod projects;
mod review;
mod new_project;
mod orb;
mod skip;
mod remote;
mod settings;
mod ssh;
mod themes;
mod commit;
mod accept;
mod selection;
mod composer;
mod files;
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
use review::{Patch, Place};
use ssh::host_key::UnknownHostKey;
use rune::{App, AppSpec, ColorScheme, Latest, TextEdit, Titlebar};

const WINDOW_SIZE: (f32, f32) = (960.0, 600.0);
const SIDEBAR_WIDTH: u16 = 216;
const MONO_FAMILY: &str = "Geist Mono";
const MONO_FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/GeistMono-Regular.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Medium.ttf"),
];

struct State {
    path: TextEdit,
    project_name: TextEdit,
    home: bool,
    projects: Vec<Project>,
    active_project: Option<String>,
    last_folder: HashMap<String, Place>,
    repo: Option<RepoDiff>,
    /// The SSH host the open repository is on; `None` for this machine.
    host: Option<String>,
    /// The project picker's "on an SSH host" fields: the host (an alias, or the `ssh`
    /// command used to reach it) and a path there.
    remote_host: TextEdit,
    remote_path: TextEdit,
    /// What ssh is asking while it dials a host, and the answer being typed.
    ssh_prompt: Option<ssh::PromptView>,
    ssh_answer: TextEdit,
    /// The New Remote Host dialog, while it's open.
    add_host: Option<remote::AddHost>,
    /// The New Project dialog, while it's open.
    new_project: Option<new_project::NewProject>,
    /// A host whose key isn't known yet, waiting for the user to trust it.
    host_key: Option<HostKeyAsk>,
    /// The host repository being watched; its host stops watching when this changes.
    remote_watch: Option<Place>,
    /// The hosts registry's revision as of the last poll.
    hosts_seen: u64,
    selected: Option<usize>,
    patch: Option<Result<Patch, String>>,
    opening: bool,
    error: Option<String>,
    settings: settings::Settings,
    /// Where settings are saved; `None` in tests and scenes, which never write.
    settings_path: Option<PathBuf>,
    settings_open: bool,
    sidebar: rune_kit::shell::PaneState,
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
    repos: Latest<Result<(Project, Place, RepoDiff), Failure>>,
    /// Follows the open folder; a settled burst of writes reads it again.
    repo_watcher: RepoWatcher,
    /// Re-reads of the open folder, tagged with where they read.
    reloads: Arc<Latest<(Place, Result<RepoDiff, String>)>>,
    patches: Latest<(u64, Result<Patch, String>)>,
    /// Every file in the open folder, and the sidebar's tree of them.
    all_files: Vec<String>,
    tree: files::Files,
    listing: Latest<(Place, Result<Vec<String>, String>)>,
    /// The open folder's changed files whose verdict is to skip them, with why.
    skips: skip::Skips,
    /// Every verdict so far, by project and folder, as `review-verdicts.json` keeps them.
    verdicts: skip::Store,
    verdicts_path: Option<PathBuf>,
    /// Files the model would leave out, shown for the user to confirm.
    confirm_skips: Option<skip::Confirm>,
    /// A dialog opened by work finishing, not by input, so the next commit animates it in.
    animate_next: bool,
    /// Whether a request is out. One at a time: files that change meanwhile are asked about
    /// when it lands, so no answer is dropped.
    skip_asking: bool,
    skip_check: Latest<(String, Place, Result<skip::Verdicts, String>)>,
    /// Why the last check failed, for the sidebar.
    skip_error: Option<String>,
    /// Whether the files that need no review are marked in the tree like the rest.
    show_skipped: bool,
    /// The Groq API key field on the settings page.
    groq_key: TextEdit,
    /// An unchanged file the main review shows whole, instead of a changed row.
    viewing: Option<FileChange>,
    /// The composer is open.
    composing: bool,
    /// Every reference put in the draft, by its pill's id; the draft's pills say which are
    /// still in the message, and where.
    references: Vec<(String, LineReference)>,
    next_reference: u64,
    draft: TextEdit,
    /// Agent sessions found for the open project; `None` until the first check lands.
    sessions: Option<Vec<SessionChoice>>,
    /// The session picked when more than one could take the message, by pid.
    chosen: Option<agents::Pick>,
    /// The open project's folders, read by the background session check.
    /// The open project's folders, where agent sessions are looked for.
    agent_folders: Arc<Mutex<Vec<Place>>>,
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
    /// The file whose panes close once its accept goes through.
    close_on_accept: Option<String>,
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

/// How often to look for agent sessions again, as GPUI's footer did.
const AGENT_POLL: Duration = Duration::from_secs(4);

#[derive(Clone)]
enum OpenRequest {
    Quick(String),
    Folder { project: Project, folder: Place },
    /// A new project of `folders`, each a path on this machine or on a host.
    Create { name: String, folders: Vec<Place> },
    /// A folder on SSH host `host`, as a path there.
    Remote { host: String, path: String },
    /// `then`, once `key` is recorded as `host`'s.
    Trust { host: String, key: UnknownHostKey, then: Box<OpenRequest> },
}

/// Why a project didn't open.
enum Failure {
    Said(String),
    /// The host's key isn't in `known_hosts`: the window shows its fingerprint and asks.
    UnknownHost(HostKeyAsk),
}

/// A first connection to a host, waiting on the user to trust the key it offered.
#[derive(Clone)]
pub struct HostKeyAsk {
    pub host: String,
    pub key: UnknownHostKey,
    /// What was being opened, opened again once the key is trusted.
    retry: OpenRequest,
}

impl OpenRequest {
    fn run(self) -> Result<(Project, Place, RepoDiff), Failure> {
        let store = Projects::current();
        let retry = self.clone();
        let (project, root, save) = match self {
            Self::Quick(path) => {
                let root = review::resolve(&path).map_err(Failure::Said)?;
                let existing = store.as_ref().and_then(|store| {
                    store
                        .list()
                        .into_iter()
                        .find(|project| project.folders.contains(&Place::local(root.clone())))
                });
                let save = existing.is_none();
                (
                    existing.unwrap_or_else(|| Project::single(root.clone())),
                    Place::local(root),
                    save,
                )
            }
            Self::Folder { project, folder } => (project, resolve_place(&folder, &retry)?, false),
            Self::Create { name, folders } => {
                let mut roots: Vec<Place> = Vec::new();
                for folder in &folders {
                    let root = resolve_place(folder, &retry)?;
                    if !roots.contains(&root) {
                        roots.push(root);
                    }
                }
                let project = Project::named(&name, roots)
                    .ok_or_else(|| Failure::Said("Add a folder for the project.".into()))?;
                let root = project.folders[0].clone();
                (project, root, true)
            }
            Self::Remote { host, path } => {
                let root = resolve_on(&host, &path, &retry)?;
                let existing = store.as_ref().and_then(|store| {
                    store.list().into_iter().find(|project| {
                        project.folders.contains(&Place { host: Some(host.clone()), root: root.clone() })
                    })
                });
                let save = existing.is_none();
                (
                    existing.unwrap_or_else(|| Project::remote(host.clone(), root.clone())),
                    Place { host: Some(host), root },
                    save,
                )
            }
            Self::Trust { host, key, then } => {
                let args = ssh::hosts().args(&host);
                review::runtime()
                    .block_on(ssh::hosts::trust(&host, &args, &key))
                    .map_err(|error| Failure::Said(error.message().to_owned()))?;
                return then.run();
            }
        };
        let repo = review::load_repo(&root).map_err(Failure::Said)?;
        let mut project = project;
        project.opened = projects::now_millis();
        if let Some(store) = store {
            if save {
                store
                    .remember(&project)
                    .map_err(|error| Failure::Said(format!("Couldn't save {}: {error}", project.name)))?;
            } else {
                match store.edit(&project.id, |saved| {
                    saved.opened = project.opened;
                    Ok(())
                }) {
                    // The file's pick is the latest: the one in memory may predate it.
                    Ok(saved) => project.agent = saved.agent,
                    // Only the recents order depends on it; the project still opens.
                    Err(error) => eprintln!("Couldn't note that {} was opened: {error}", project.name),
                }
            }
        }
        Ok((project, root, repo))
    }
}

/// The repository root at or above `path` on `host`. A host whose key isn't known yet
/// comes back as the question to ask, with `retry` to run once it's answered.
/// The repository root at or above `folder`, on whichever machine it's on.
fn resolve_place(folder: &Place, retry: &OpenRequest) -> Result<Place, Failure> {
    let root = match &folder.host {
        None => review::resolve(&folder.root).map_err(Failure::Said)?,
        Some(host) => resolve_on(host, &folder.root, retry)?,
    };
    Ok(Place { host: folder.host.clone(), root })
}

fn resolve_on(host: &str, path: &str, retry: &OpenRequest) -> Result<String, Failure> {
    let error = match review::runtime().block_on(review::resolve_remote(host, path)) {
        Ok(root) => return Ok(root),
        Err(error) => error,
    };
    let onlydiffs_core::error::AppError::SshUnknownHost(_) = error else {
        return Err(Failure::Said(error.message().to_owned()));
    };
    let args = ssh::hosts().args(host);
    match review::runtime().block_on(ssh::hosts::unknown_key(host, &args)) {
        Ok(key) => Err(Failure::UnknownHost(HostKeyAsk {
            host: host.to_owned(),
            key,
            retry: retry.clone(),
        })),
        Err(error) => Err(Failure::Said(error.message().to_owned())),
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
            repo: None,
            host: None,
            remote_host: TextEdit::new(""),
            remote_path: TextEdit::new(""),
            ssh_prompt: None,
            ssh_answer: TextEdit::new(""),
            add_host: None,
            new_project: None,
            host_key: None,
            remote_watch: None,
            hosts_seen: 0,
            selected: None,
            patch: None,
            opening: false,
            error: None,
            settings: settings::Settings::default(),
            settings_path: None,
            settings_open: false,
            sidebar: rune_kit::shell::PaneState::new(f32::from(SIDEBAR_WIDTH)),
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
            all_files: Vec::new(),
            tree: files::Files::new(),
            listing: Latest::default(),
            skips: skip::Skips::new(),
            verdicts: skip::Store::default(),
            verdicts_path: None,
            skip_asking: false,
            confirm_skips: None,
            animate_next: false,
            skip_check: Latest::default(),
            skip_error: None,
            show_skipped: false,
            groq_key: TextEdit::new(""),
            viewing: None,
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
            close_on_accept: None,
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
            if let Some(folder) = path {
                self.request(OpenRequest::Folder { project, folder });
            }
        }
    }

    fn open_folder(&mut self, folder: &Place) {
        if self.place().as_ref() == Some(folder) {
            self.repos.cancel();
            self.opening = false;
            self.error = None;
        } else if let Some(project) = self.current_project().cloned() {
            self.request(OpenRequest::Folder { project, folder: folder.clone() });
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
                    folders: paths
                        .into_iter()
                        .map(|path| Place::local(path.to_string_lossy().into_owned()))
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

    /// Saves the Groq API key as typed (none when blank) and asks about the open change set.
    fn save_groq_key(&mut self) {
        let key = self.groq_key.text.trim().to_owned();
        self.settings.groq_api_key = (!key.is_empty()).then_some(key);
        if let Some(path) = &self.settings_path
            && let Err(error) = self.settings.save(path)
        {
            self.error = Some(format!("Couldn't save settings: {error}"));
        }
        self.ask_skips();
    }

    /// The open folder of the open project, by project id.
    fn open_folder_of_project(&self) -> Option<(String, Place)> {
        Some((self.active_project.clone()?, self.place()?))
    }

    /// Marks the open folder's changed files that its saved verdicts skip; true when that
    /// changed which. Without a key, none.
    fn refresh_skips(&mut self) -> bool {
        let skips = match (&self.settings.groq_api_key, self.open_folder_of_project(), &self.repo) {
            (Some(_), Some((project, place)), Some(repo)) => match self.verdicts.folder(&project, &place) {
                Some(verdicts) => skip::skips(verdicts, repo.files.iter().map(|file| file.path.as_str())),
                None => skip::Skips::new(),
            },
            _ => skip::Skips::new(),
        };
        let changed = skips != self.skips;
        self.skips = skips;
        changed
    }

    /// Opens the confirmation for the open folder's changed files the model would leave out
    /// and the user hasn't confirmed, if there are any.
    fn offer_confirmation(&mut self) {
        let files = self.verdict_files(|verdicts, changed| skip::awaiting(verdicts, changed));
        let Some((project, place)) = self.open_folder_of_project().filter(|_| !files.is_empty()) else { return };
        // An open one keeps the choices made in it so far.
        let keep = match self.confirm_skips.take() {
            Some(open) if open.project == project && open.place == place && !open.ignored => open.keep,
            _ => Default::default(),
        };
        self.confirm_skips = Some(skip::Confirm { project, place, files, keep, ignored: false });
    }

    /// Opens the files already ignored, to take some back into the review.
    fn open_ignored(&mut self) {
        let files = self.verdict_files(|verdicts, changed| skip::ignored(verdicts, changed));
        let Some((project, place)) = self.open_folder_of_project().filter(|_| !files.is_empty()) else { return };
        self.confirm_skips = Some(skip::Confirm { project, place, files, keep: Default::default(), ignored: true });
    }

    /// The open folder's changed files `pick` chooses by their verdicts.
    fn verdict_files(
        &self,
        pick: fn(&skip::Verdicts, Vec<&str>) -> Vec<(String, skip::Verdict)>,
    ) -> Vec<(String, skip::Verdict)> {
        let (Some((project, place)), Some(repo)) = (self.open_folder_of_project(), &self.repo) else { return Vec::new() };
        let Some(verdicts) = self.verdicts.folder(&project, &place) else { return Vec::new() };
        pick(verdicts, repo.files.iter().map(|file| file.path.as_str()).collect())
    }

    /// How many changed files wait for the user to confirm leaving them out.
    pub fn awaiting_count(&self) -> usize {
        self.verdict_files(|verdicts, changed| skip::awaiting(verdicts, changed)).len()
    }

    /// Flips whether the user reviews `path` anyway, in the open confirmation.
    pub fn toggle_keep(&mut self, path: &str) {
        if let Some(confirm) = &mut self.confirm_skips
            && !confirm.keep.remove(path)
        {
            confirm.keep.insert(path.to_owned());
        }
    }

    /// Confirms the list as it stands: the files kept for review are confirmed with them, the
    /// rest are left out from now on. Saved at once.
    fn accept_skips(&mut self) {
        let Some(confirm) = self.confirm_skips.take() else { return };
        if let Some(verdicts) = self.verdicts.folder_mut(&confirm.project, &confirm.place) {
            for (path, _) in &confirm.files {
                if let Some(verdict) = verdicts.get_mut(path) {
                    verdict.confirm(confirm.keep.contains(path));
                }
            }
        }
        if let Some(path) = &self.verdicts_path
            && let Err(error) = self.verdicts.save(path)
        {
            self.error = Some(format!("Couldn't keep the review verdicts: {error}"));
        }
        if self.refresh_skips() {
            self.rebuild_tree();
        }
    }

    /// Closes the confirmation undecided: the files stay in the review, unconfirmed, and it's
    /// offered again when the project opens or more files would be left out.
    fn later_skips(&mut self) {
        self.confirm_skips = None;
    }

    /// Shows what the saved verdicts say, then asks Groq about the changed files that have
    /// none yet: only those are sent. Nothing is asked without a key, while a request is out,
    /// or when every changed file has a verdict.
    fn ask_skips(&mut self) {
        if self.refresh_skips() {
            self.rebuild_tree();
        }
        let Some(key) = self.settings.groq_api_key.clone() else {
            self.skip_error = None;
            return;
        };
        if self.skip_asking {
            return;
        }
        let (Some((project, place)), Some(repo)) = (self.open_folder_of_project(), &self.repo) else { return };
        let name = self.current_project().map_or("", |project| project.name.as_str());
        let known = self.verdicts.folder(&project, &place).cloned().unwrap_or_default();
        let ask = skip::Ask::new_files(name, &place, repo, &self.all_files, &known);
        if ask.files.is_empty() {
            return;
        }
        self.skip_asking = true;
        self.skip_check.request((project, place, ask), move |(project, place, ask)| {
            let result = review::runtime().block_on(skip::judge(&key, &ask));
            (project, place, result)
        });
    }

    /// Takes a finished request: keeps its verdicts on disk, marks the files they skip, and
    /// asks about any file that changed meanwhile. True when the tree changed.
    fn poll_skips(&mut self) -> bool {
        let Some((project, place, result)) = self.skip_check.take() else { return false };
        self.skip_asking = false;
        match result {
            Ok(verdicts) => {
                let more = verdicts.values().any(skip::Verdict::awaiting);
                self.verdicts.add(&project, &place, verdicts);
                if let Some(path) = &self.verdicts_path
                    && let Err(error) = self.verdicts.save(path)
                {
                    eprintln!("Couldn't keep the review verdicts: {error}");
                }
                self.skip_error = None;
                if more {
                    let was_open = self.confirm_skips.is_some();
                    self.offer_confirmation();
                    // It opens unasked, mid-read: let it arrive rather than appear.
                    self.animate_next |= !was_open && self.confirm_skips.is_some();
                }
                // Files that changed while it was out.
                self.ask_skips();
            }
            Err(error) => {
                eprintln!("Couldn't check which files need review: {error}");
                // Asked again on the next change or a retry, not straight away.
                self.skip_error = Some(error);
            }
        }
        self.refresh_skips();
        self.rebuild_tree();
        true
    }

    fn retry_skips(&mut self) {
        self.skip_error = None;
        self.ask_skips();
    }

    fn toggle_skipped(&mut self) {
        self.show_skipped = !self.show_skipped;
        self.rebuild_tree();
    }

    /// Lists every file in the sidebar, or only the changed files that need review.
    fn set_show_all_files(&mut self, all: bool) {
        self.settings.show_all_files = all;
        if let Some(path) = &self.settings_path
            && let Err(error) = self.settings.save(path)
        {
            self.error = Some(format!("Couldn't save settings: {error}"));
        }
        self.rebuild_tree();
    }

    fn set_layout(&mut self, layout: settings::DiffLayout) {
        self.settings.diff_layout = layout;
        if let Some(path) = &self.settings_path
            && let Err(error) = self.settings.save(path)
        {
            self.error = Some(format!("Couldn't save settings: {error}"));
        }
    }

    fn save_sidebar_width(&mut self) -> bool {
        if self.sidebar.is_resizing() {
            return false;
        }
        let width = self.sidebar.width() as u16;
        if width == self.settings.sidebar_width.unwrap_or(SIDEBAR_WIDTH) {
            return false;
        }
        self.settings.sidebar_width = Some(width);
        if let Some(path) = &self.settings_path
            && let Err(error) = self.settings.save(path)
        {
            self.error = Some(format!("Couldn't save settings: {error}"));
            return true;
        }
        false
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
        if let Some(place) = self.place() {
            reload(&self.reloads, place);
        }
    }

    /// Where the open repository is.
    fn place(&self) -> Option<Place> {
        let repo = self.repo.as_ref()?;
        Some(Place { host: self.host.clone(), root: repo.repo_path.clone() })
    }

    /// Agent sessions that would take a message now.
    fn ready_sessions(&self) -> Vec<&SessionChoice> {
        self.sessions
            .iter()
            .flatten()
            .filter(|choice| choice.unavailable.is_none())
            .collect()
    }

    /// Where a message would go: the picked session, or the only one there is.
    fn target(&self) -> Option<&SessionChoice> {
        if let Some(picked) = self.picked_session() {
            // A blocked agent is still the selected agent. Never redirect to a different pane.
            return picked.unavailable.is_none().then_some(picked);
        }
        let ready = self.ready_sessions();
        (ready.len() == 1).then(|| ready[0])
    }

    fn picked_session(&self) -> Option<&SessionChoice> {
        let pick = self.chosen.as_ref()?;
        self.sessions.iter().flatten().find(|choice| pick.is(choice))
    }

    fn agent_unavailable(&self) -> Option<&'static str> {
        self.picked_session().and_then(|choice| choice.unavailable).or_else(|| {
            if !self.ready_sessions().is_empty() {
                return None;
            }
            self.sessions.iter().flatten().find_map(|choice| choice.unavailable)
        })
    }

    fn check_agents(&self) {
        check_agents(&self.session_check, &self.agent_folders);
    }

    /// Picks the session that takes this project's messages from now on, and keeps the pick
    /// with the project for the next time it opens.
    pub fn choose(&mut self, pick: agents::Pick) {
        self.chosen = Some(pick.clone());
        let Some(id) = self.active_project.clone() else { return };
        if let Some(project) = self.projects.iter_mut().find(|project| project.id == id) {
            project.agent = Some(pick.clone());
        }
        if let Some(store) = Projects::current()
            && let Err(error) = store.edit(&id, |saved| {
                saved.agent = Some(pick);
                Ok(())
            })
        {
            eprintln!("Couldn't remember the session picked: {error}");
        }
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
            self.sent = Some(Err(if let Some(reason) = self.agent_unavailable() {
                reason.into()
            } else if self.ready_sessions().is_empty() {
                agents::claude::explain_unreachable(&[])
            } else {
                "Choose an agent session first.".into()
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

    /// Starts following `place`; re-watching the folder already followed is free. A host
    /// watches its own repository and says when it changes; moving off it stops that.
    fn watch(&mut self, place: &Place) {
        if self.remote_watch.as_ref().is_some_and(|watched| watched != place)
            && let Some(old) = self.remote_watch.take()
        {
            review::runtime().spawn(async move {
                if let Ok(repo) = old.repository().await {
                    let _ = repo.set_watched(false).await;
                }
            });
        }
        if place.host.is_some() {
            self.remote_watch = Some(place.clone());
            let place = place.clone();
            review::runtime().spawn(async move {
                if let Ok(repo) = place.repository().await
                    && let Err(error) = repo.set_watched(true).await
                {
                    eprintln!("Couldn't watch {}: {}", place.display(), error.message());
                }
            });
            return;
        }
        let reloads = Arc::clone(&self.reloads);
        let at = place.clone();
        self.repo_watcher
            .watch(place.root.clone().into(), move || reload(&reloads, at.clone()));
    }

    /// Takes a fresh read of the folder on screen without leaving the file being read:
    /// the same file stays selected and its old diff stays up until the new one lands.
    fn apply_reload(&mut self, repo: RepoDiff) {
        let shown = self.main_file().map(|file| (file.id.clone(), file.path.clone()));
        let viewing = self.viewing.is_some();
        // An accepted file comes back as a staged row with a new id; stay on it.
        let kept = shown.as_ref().and_then(|(id, path)| {
            let file = accept::follow(&repo.files, id, path)?;
            repo.files.iter().position(|other| other.id == file.id)
        });
        // Whether the file shown is still there: on a host, by the last listing of it.
        let there = |path: &str| match &self.host {
            None => Path::new(&repo.repo_path).join(path).is_file(),
            Some(_) => self.all_files.iter().any(|file| file == path),
        };
        let still_there = shown.as_ref().is_some_and(|(_, path)| there(path));
        self.repo = Some(repo);
        self.reload_panes();
        match (kept, shown) {
            // Still changed (or changed now): its diff, without blanking what's up.
            (Some(index), _) => self.load_patch(index, viewing),
            // No longer changed (committed, reverted), or never was: the file whole, while
            // it's there.
            (None, Some((_, path))) if still_there => self.view_unchanged(&path, !viewing),
            _ => match self.repo.as_ref().is_some_and(|repo| !repo.files.is_empty()) {
                true => self.load_patch(0, true),
                false => {
                    self.generation += 1;
                    self.selected = None;
                    self.viewing = None;
                    self.patch = None;
                }
            },
        }
        self.rebuild_tree();
        self.list_files();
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
        let Some(place) = self.place() else { return };
        self.selected = Some(index);
        self.viewing = None;
        if clear {
            self.patch = None;
        }
        self.generation += 1;
        let generation = self.generation;
        self.patches.request((place, file), move |(place, file)| {
            (generation, review::load_patch(&place, &file))
        });
    }

    fn poll(&mut self) -> bool {
        let mut changed = self.save_sidebar_width();
        if let Some(Ok(projects)) = self.recent_load.take()
            && self.projects != projects
        {
            self.projects = projects;
            if !self.home
                && !self.opening
                && let Some(id) = self.active_project.clone()
            {
                let place = self.place();
                match self.current_project() {
                    None => self.projects(),
                    Some(project) if place.as_ref().is_some_and(|place| !project.folders.contains(place)) =>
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
                Ok((project, place, repo)) => {
                    if !self.projects.iter().any(|known| known.id == project.id) {
                        self.projects.push(project.clone());
                    }
                    self.last_folder.insert(project.id.clone(), place.clone());
                    if let Ok(mut folders) = self.agent_folders.lock() {
                        *folders = project.folders.clone();
                    }
                    if self.active_project.as_deref() != Some(project.id.as_str()) {
                        self.chosen = project.agent.clone();
                    }
                    self.close_composer();
                    self.check_agents();
                    self.active_project = Some(project.id);
                    self.project_name = TextEdit::new("");
                    self.home = false;
                    let same_folder = self.place().as_ref() == Some(&place);
                    let previous = self
                        .repo
                        .as_ref()
                        .filter(|_| same_folder)
                        .and_then(|old| old.files.get(self.selected?))
                        .and_then(|old| repo.files.iter().position(|file| file.id == old.id));
                    self.generation += 1;
                    self.selected = None;
                    self.viewing = None;
                    self.patch = None;
                    self.clear_panes();
                    let has_changes = !repo.files.is_empty();
                    self.watch(&place);
                    self.host = place.host.clone();
                    self.repo = Some(repo);
                    if !same_folder {
                        self.all_files.clear();
                        self.tree = files::Files::new();
                    }
                    if has_changes {
                        self.select(previous.unwrap_or(0));
                    }
                    self.rebuild_tree();
                    self.list_files();
                    // Left out last time without a word from the user: ask now.
                    self.confirm_skips = None;
                    if self.settings.groq_api_key.is_some() {
                        self.offer_confirmation();
                    }
                }
                Err(Failure::Said(error)) => self.error = Some(error),
                Err(Failure::UnknownHost(ask)) => self.host_key = Some(ask),
            }
            changed = true;
        }
        if let Some((place, result)) = self.reloads.take()
            && !self.opening
            && self.place().as_ref() == Some(&place)
        {
            match result {
                Ok(repo) => self.apply_reload(repo),
                Err(error) => self.error = Some(error),
            }
            changed = true;
        }
        if let Some(sessions) = self.session_check.take() {
            // A pick is kept while its session is missing: a host that answered slowly once
            // shouldn't forget it. It just matches nothing until the session is back.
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
        changed |= self.poll_listing();
        changed |= self.poll_skips();
        changed |= self.poll_hosts();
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

fn check_agents(check: &Latest<Vec<SessionChoice>>, folders: &Mutex<Vec<Place>>) {
    let folders = folders.lock().map(|folders| folders.clone()).unwrap_or_default();
    if !folders.is_empty() {
        check.request(folders, |folders| {
            review::runtime().block_on(agents::session_choices(&folders))
        });
    }
}

fn reload(reloads: &Latest<(Place, Result<RepoDiff, String>)>, place: Place) {
    reloads.request(place, |place| {
        let result = review::load_repo(&place);
        (place, result)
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
    // The rest of the project, unchanged, as `git ls-files` lists it.
    state.all_files = ["Cargo.toml", "README.md", "src/main.rs", "src/review/mod.rs", "src/review/rules.rs", "src/view.rs", "tests/review_rules.rs"]
        .map(String::from)
        .to_vec();
    state.rebuild_tree();
}

fn claude_session(pid: u32, title: &str, cwd: &str) -> SessionChoice {
    SessionChoice {
        tie: agents::Tie {
            agent: Agent::Claude,
            pid,
            cwd: cwd.into(),
            title: Some(title.into()),
            host: None,
        },
        unavailable: None,
        channel: true,
        rex: None,
        herdr: None,
    }
}

/// A Claude session reachable only by typing into its Rex pane: the status shows Rex too.
fn rex_route_fixture(state: &mut State) {
    fixture(state);
    let mut session = claude_session(4242, "review rules", "/Code/review-workbench");
    session.channel = false;
    session.rex = Some(agents::rex::Pane { server: None, session_id: "session:1".into(), block_id: "block:1".into() });
    state.sessions = Some(vec![session]);
}

/// OpenCode and Antigravity in one folder on a host, in two panes of one Rex session, and
/// neither picked yet: the composer asks which.
fn agents_on_host_fixture(state: &mut State) {
    composer_fixture(state);
    state.host = Some("rig".into());
    let typed = |agent, pid: u32, block: &str| SessionChoice {
        tie: agents::Tie {
            agent,
            pid,
            cwd: "/home/me/Lab/nitroui".into(),
            title: Some("calm-alcove".into()),
            host: Some("rig".into()),
        },
        unavailable: None,
        channel: false,
        rex: Some(agents::rex::Pane {
            server: Some("rig".into()),
            session_id: "session:1".into(),
            block_id: block.into(),
        }),
        herdr: None,
    };
    state.sessions = Some(vec![typed(Agent::OpenCode, 302692, "block:1"), typed(Agent::Antigravity, 380041, "block:2")]);
    state.chosen = None;
}

fn composer_fixture(state: &mut State) {
    fixture(state);
    state.sessions = Some(vec![
        claude_session(4242, "review rules", "/Code/review-workbench"),
        claude_session(4343, "shared ui", "/Code/shared-ui"),
    ]);
    state.chosen = Some(agents::Pick { agent: Agent::Claude, pid: 4242, host: None });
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

/// The picker with hosts added and a project on one of them.
fn remote_fixture(state: &mut State) {
    projects_fixture(state);
    state.projects.insert(1, Project::remote("build-box".into(), "/srv/payments".into()));
    for name in ["docs", "infra", "mobile"] {
        state.projects.push(Project::single(format!("/Code/{name}")));
    }
    // Opened most recently: payments, then site; the rest in the order they were added.
    state.projects[1].opened = 2;
    state.projects[2].opened = 1;
    state.settings.ssh_hosts = vec![
        onlydiffs_core::contract::SshHostEntry { alias: "build-box".into(), args: vec!["-p".into(), "2222".into()] },
        onlydiffs_core::contract::SshHostEntry { alias: "me@10.0.0.4".into(), args: Vec::new() },
    ];
    state.remote_host = TextEdit::new("build-box");
    state.remote_path = TextEdit::new("~/code/payments");
}

fn new_project_fixture(state: &mut State) {
    projects_fixture(state);
    state.settings.ssh_hosts =
        vec![onlydiffs_core::contract::SshHostEntry { alias: "build-box".into(), args: Vec::new() }];
    state.new_project = Some(new_project::NewProject {
        title: TextEdit::new("payments"),
        folders: vec![
            new_project::FolderField::new(None, "~/code/payments-api"),
            new_project::FolderField::new(Some("build-box".into()), "~/code/payments-web"),
        ],
        error: None,
        awaiting_host: None,
    });
}

fn add_host_fixture(state: &mut State) {
    remote_fixture(state);
    state.add_host = Some(remote::AddHost { address: TextEdit::new("ssh me@10.0.0.4 -p 2222"), error: None });
}

fn ssh_prompt_fixture(state: &mut State) {
    remote_fixture(state);
    state.ssh_prompt = Some(ssh::PromptView {
        id: 1,
        host: "build-box".into(),
        text: "Enter passphrase for key '/Users/me/.ssh/id_ed25519':".into(),
        secret: true,
    });
    state.ssh_answer = TextEdit::new("hunter2");
}

fn host_key_fixture(state: &mut State) {
    remote_fixture(state);
    state.host_key = Some(HostKeyAsk {
        host: "build-box".into(),
        key: UnknownHostKey::example(
            "[build-box]:2222",
            "ssh-ed25519",
            "SHA256:Rk3hSmkqF0y8m8Ewc4RgnAf3xmBxk0g4mSGbyV2Y1/4",
        ),
        retry: OpenRequest::Remote { host: "build-box".into(), path: "~/code/payments".into() },
    });
}

/// A project on a host, under review.
fn remote_review_fixture(state: &mut State) {
    fixture(state);
    state.host = Some("build-box".into());
}

fn settings_hosts_fixture(state: &mut State) {
    settings_fixture(state);
    let mut hosts = State::new(String::new());
    remote_fixture(&mut hosts);
    state.settings.ssh_hosts = hosts.settings.ssh_hosts;
}

fn projects_fixture(state: &mut State) {
    let mut workbench = Project::single("/Code/review-workbench".into());
    workbench.folders.push(Place::local("/Code/shared-ui"));
    state.projects = vec![
        workbench,
        Project::single("/Code/site".into()),
        Project::single("/Code/rust-tools".into()),
    ];
}

fn main() {
    // `ssh` runs this binary as its `SSH_ASKPASS` helper, with the prompt as its only
    // argument: then it carries that one prompt to the running app and its answer back.
    if let Ok(socket) = std::env::var(ssh::askpass::ASKPASS_SOCKET_ENV) {
        ssh::askpass::helper_main(&socket);
    }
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
            state.listing.set_waker(waker.clone());
            state.skip_check.set_waker(waker.clone());
            state.patches.set_waker(waker.clone());
            state.updater.set_waker(waker.clone());
            ssh::hosts().set_waker(waker.clone());
            // A host says when a repository it watches changes; read that one again.
            let reloads = Arc::clone(&state.reloads);
            ssh::hosts().on_change(move |host, root| {
                reload(&reloads, Place { host: Some(host.to_owned()), root: root.to_owned() })
            });
            state.waker = Some(waker);
        }),
        poll: Some(|state, _now, tx| {
            let repo_changed = state.poll();
            if std::mem::take(&mut state.animate_next) {
                tx.animated();
            }
            if std::mem::take(&mut state.clear_selection) {
                tx.clear_text_selection();
            }
            repo_changed
        }),
        scenes: &[
            ("review", fixture),
            ("composer", composer_fixture),
            ("agents-on-host", agents_on_host_fixture),
            ("skipped", |state: &mut State| {
                fixture(state);
                state.skips = skip::Skips::from([
                    ("tests/review_rules.rs".to_owned(), "generated test fixture".to_owned()),
                    ("src/review/mod.rs".to_owned(), "module re-export only".to_owned()),
                ]);
                state.show_skipped = true;
                state.rebuild_tree();
            }),
            ("confirm-skips", |state: &mut State| {
                fixture(state);
                let place = state.place().unwrap();
                let project = state.active_project.clone().unwrap();
                state.verdicts.add(&project, &place, skip::Verdicts::from([
                    ("tests/review_rules.rs".to_owned(), skip::Verdict::new(10, "Generated test fixture")),
                    ("src/review/mod.rs".to_owned(), skip::Verdict::new(30, "Module re-exports only")),
                ]));
                state.offer_confirmation();
                state.toggle_keep("src/review/mod.rs");
            }),
            ("opening", |state: &mut State| {
                projects_fixture(state);
                state.opening = true;
            }),
            ("split", split_fixture),
            ("palette", palette_fixture),
            ("palette-ignored", |state: &mut State| {
                palette_fixture(state);
                state.skips = skip::Skips::from([("src/review/mod.rs".to_owned(), "re-exports".to_owned())]);
            }),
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
            ("remote", remote_fixture),
            ("ssh-prompt", ssh_prompt_fixture),
            ("add-host", add_host_fixture),
            ("new-project", new_project_fixture),
            ("host-key", host_key_fixture),
            ("remote-review", remote_review_fixture),
            ("settings-hosts", settings_hosts_fixture),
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
        state.sidebar = state.sidebar.with_width(f32::from(saved.sidebar_width.unwrap_or(SIDEBAR_WIDTH)));
        state.groq_key = TextEdit::new(saved.groq_api_key.clone().unwrap_or_default());
        state.verdicts_path = skip::Store::path();
        if let Some(path) = &state.verdicts_path {
            state.verdicts = skip::Store::load(path);
        }
        for host in &saved.ssh_hosts {
            ssh::hosts().set_args(&host.alias, host.args.clone());
        }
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
    fn bundled_mono_faces_share_the_mono_family() {
        for font in MONO_FONTS {
            assert!(
                rune::text::add_font(*font)
                    .iter()
                    .any(|family| family == MONO_FAMILY)
            );
        }
    }

    #[test]
    fn resizing_the_file_sidebar_moves_the_divider_and_saves_on_release() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut state = State::new(String::new());
        fixture(&mut state);
        state.settings_path = Some(path.clone());
        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        let (x, y) = rt.find("sidebar-grip").expect("the Rune sidebar divider");
        rt.pointer_down(x, y);
        rt.pointer_move(x + 120.0, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.sidebar.width(), 336.0);
        let (moved, _) = rt.find("sidebar-grip").unwrap();
        assert!((moved - x - 120.0).abs() < 1.0, "the divider tracks the pointer");
        rt.update(|s, _| { s.save_sidebar_width(); });
        assert!(!path.exists(), "dragging does not write settings");

        rt.pointer_up(x + 120.0, y);
        rt.frame(2.0 / 60.0);
        rt.update(|s, _| { s.save_sidebar_width(); });
        assert_eq!(settings::Settings::load(&path).sidebar_width, Some(336));

        let (x, y) = rt.find("sidebar-toggle").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.25);
        assert!(!rt.state.sidebar.is_open());
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.5);
        assert!(rt.state.sidebar.is_open());
        assert_eq!(rt.state.sidebar.width(), 336.0);
    }

    #[test]
    fn an_empty_review_tree_offers_to_show_all_files() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        let repo = state.repo.as_mut().unwrap();
        repo.files.retain(|file| file.path == "src/review/rules.rs");
        state.skips.insert("src/review/rules.rs".into(), "Already reviewed".into());
        state.rebuild_tree();
        assert!(state.tree.is_empty());

        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.find("file-tree-empty").is_some(), "the filtered tree explains why it is empty");
        let (x, y) = rt.find("show-all-files").expect("a way out of the empty tree");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.settings.show_all_files);
        assert!(rt.state.tree.contains("src/review/rules.rs"));
        assert!(rt.find("file-tree-empty").is_none());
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

        assert!(rt.find("layout/split").is_none(), "the review has no layout switch");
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

    /// With no agent session, Commit asks for a message and commits everything itself.
    #[test]
    fn new_project_takes_a_title_and_several_folders_and_opens_them() {
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        for dir in &dirs {
            for args in [&["init", "-q"][..], &["-c", "user.name=T", "-c", "user.email=t@example.com", "commit", "-q", "--allow-empty", "-m", "first"]] {
                assert!(std::process::Command::new("git").arg("-C").arg(dir.path()).args(args).status().unwrap().success());
            }
        }
        let folder = |i: usize| dirs[i].path().canonicalize().unwrap().to_string_lossy().into_owned();
        let press = |rt: &mut Runtime<State>, key: &str, at: f64| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(at);
        };
        let mut rt = Runtime::new(State::new(String::new()), view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        press(&mut rt, "new-project", 1.0 / 60.0);
        assert!(rt.find("new-project-dialog").is_some(), "the button opens the dialog");

        press(&mut rt, "new-project-create", 2.0 / 60.0);
        assert!(rt.find("new-project-error").is_some(), "a project needs a folder");

        press(&mut rt, "new-project-add-folder", 3.0 / 60.0);
        assert!(rt.find("new-project-folder/1").is_some(), "a second folder field");
        press(&mut rt, "new-project-add-folder", 4.0 / 60.0);
        press(&mut rt, "new-project-remove/2", 5.0 / 60.0);
        assert!(rt.find("new-project-folder/2").is_none(), "the third is removed again");

        rt.update(|s, _| {
            let dialog = s.new_project.as_mut().unwrap();
            dialog.title = TextEdit::new("Payments");
            dialog.folders[0].path = TextEdit::new(&folder(0));
            dialog.folders[1].path = TextEdit::new("/no/such/folder");
        });
        rt.frame(6.0 / 60.0);
        press(&mut rt, "new-project-create", 7.0 / 60.0);
        assert!(rt.find("new-project-error").is_some(), "a missing folder is refused in the dialog");

        rt.update(|s, _| s.new_project.as_mut().unwrap().folders[1].path = TextEdit::new(&folder(1)));
        rt.frame(8.0 / 60.0);
        press(&mut rt, "new-project-create", 9.0 / 60.0);
        assert!(rt.find("new-project-dialog").is_none(), "creating closes the dialog");
        assert!(poll_until(&mut rt.state, |s| s.active_project.is_some()), "error: {:?}", rt.state.error);
        let project = rt.state.current_project().expect("the new project is open");
        assert_eq!(project.name, "Payments");
        assert_eq!(project.folders, [Place::local(folder(0)), Place::local(folder(1))]);
    }

    #[test]
    fn a_folder_can_be_on_a_saved_host_or_one_added_from_its_menu() {
        let press = |rt: &mut Runtime<State>, key: &str, at: f64| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(at);
        };
        let mut state = State::new(String::new());
        state.settings.ssh_hosts =
            vec![onlydiffs_core::contract::SshHostEntry { alias: "build-box".into(), args: Vec::new() }];
        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        press(&mut rt, "new-project", 1.0 / 60.0);
        assert!(rt.find("new-project-choose/0").is_some(), "a folder on this Mac can be chosen");

        press(&mut rt, "new-project-machine/0", 2.0 / 60.0);
        rt.resolve_popup(Some("build-box")).unwrap();
        rt.frame(3.0 / 60.0);
        assert_eq!(rt.state.new_project.as_ref().unwrap().folders[0].host.as_deref(), Some("build-box"));
        assert!(rt.find("new-project-choose/0").is_none(), "the system picker can't browse a host");

        press(&mut rt, "new-project-add-folder", 4.0 / 60.0);
        press(&mut rt, "new-project-machine/1", 5.0 / 60.0);
        rt.resolve_popup(Some("new-host")).unwrap();
        rt.frame(6.0 / 60.0);
        assert!(rt.find("add-host-dialog").is_some(), "New Remote Host opens over the project");
        rt.update(|s, _| s.add_host.as_mut().unwrap().address = TextEdit::new("gpu-box"));
        rt.frame(7.0 / 60.0);
        press(&mut rt, "add-host-confirm", 8.0 / 60.0);
        let dialog = rt.state.new_project.as_ref().expect("the project dialog stays open");
        assert_eq!(dialog.folders[1].host.as_deref(), Some("gpu-box"), "the row that asked gets the new host");
        assert_eq!(dialog.folders[0].host.as_deref(), Some("build-box"));
    }

    #[test]
    fn new_remote_host_saves_the_address_with_its_options() {
        let mut rt = Runtime::new(State::new(String::new()), view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        let (x, y) = rt.find("new-remote-host").expect("the home page button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("add-host-dialog").is_some(), "the button opens the dialog");

        let (x, y) = rt.find("add-host-confirm").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0 / 60.0);
        assert!(rt.find("add-host-error").is_some(), "an empty address is refused");
        assert!(rt.state.settings.ssh_hosts.is_empty());

        rt.update(|s, _| s.add_host.as_mut().unwrap().address = TextEdit::new("ssh me@10.0.0.4 -p 2222"));
        rt.frame(3.0 / 60.0);
        let (x, y) = rt.find("add-host-confirm").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(4.0 / 60.0);
        assert!(rt.find("add-host-dialog").is_none(), "adding closes the dialog");
        let hosts = &rt.state.settings.ssh_hosts;
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].alias, "me@10.0.0.4");
        assert_eq!(hosts[0].args, ["-p", "2222"]);
    }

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
        state.repo = Some(review::load_repo(&Place::local(root_str.clone())).unwrap());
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

    /// Accepting a file in an extra pane closes that pane once it's staged.
    #[test]
    fn accepting_a_file_closes_its_pane() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(std::process::Command::new("git").arg("-C").arg(root).args(args).status().unwrap().success())
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        std::fs::write(root.join("b.txt"), "b\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        std::fs::write(root.join("a.txt"), "a2\n").unwrap();
        std::fs::write(root.join("b.txt"), "b2\n").unwrap();

        let mut state = State::new(String::new());
        state.home = false;
        state.repo = Some(review::load_repo(&Place::local(root.to_string_lossy())).unwrap());
        state.select(0);
        state.open_beside(1, panes::Place::Right);
        assert!(poll_until(&mut state, |s| s.panes.iter().all(|pane| pane.patch.is_some())));
        let id = state.panes[0].id;
        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);

        let (x, y) = rt.find("accept/unstaged:b.txt").expect("Accept in the pane's title bar");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(poll_until(&mut rt.state, |s| s.panes.is_empty()), "the pane closes");
        assert!(rt.state.layout_contains_only_main(), "pane {id} is out of the layout");
        assert_eq!(rt.state.main_file().map(|f| f.path.as_str()), Some("a.txt"), "the main review stays");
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
            folder: Place::local(root.to_string_lossy().into_owned()),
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

    /// Sends a real message to a Claude session working in `ONLYDIFFS_LIVE_REPO`, over its
    /// channel or its Rex pane: `cargo test -- --ignored live_claude_send`.
    #[test]
    #[ignore]
    fn live_claude_send() {
        let root = std::env::var("ONLYDIFFS_LIVE_REPO").expect("ONLYDIFFS_LIVE_REPO");
        let mut state = State::new(String::new());
        state.request(OpenRequest::Folder {
            project: Project::single(root.clone()),
            folder: Place::local(root.clone()),
        });
        assert!(poll_until(&mut state, |s| s.repo.is_some() && s.sessions.is_some()));
        let here = std::path::Path::new(&root);
        state.chosen = state
            .ready_sessions()
            .iter()
            .find(|choice| choice.tie.cwd == here)
            .map(|choice| agents::Pick::of(choice));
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
            server: None,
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

    /// Two agents in one folder, in one Rex session: each chip names its agent, and the one
    /// pressed is where the message goes.
    #[test]
    fn agents_sharing_a_folder_are_told_apart_and_one_is_picked() {
        let mut state = State::new(String::new());
        agents_on_host_fixture(&mut state);
        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.state.target().is_none(), "nothing is picked for the user");
        assert!(rt.find("session/302692").is_some() && rt.find("session/380041").is_some());
        let (x, y) = rt.find("session/380041").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        let target = rt.state.target().expect("picked");
        assert_eq!((target.tie.agent, target.tie.pid), (Agent::Antigravity, 380041));
        assert_eq!(target.rex.as_ref().and_then(|pane| pane.server.as_deref()), Some("rig"));

        let ready = rt.state.ready_sessions();
        let names: Vec<_> = ready.iter().map(|choice| view::chip_name(choice, &ready)).collect();
        assert_eq!(names, ["OpenCode", "Antigravity"]);
    }

    /// A pick names one process: the same pid as another agent, or on another machine, isn't
    /// it. It outlives a check that misses its session, and counts again once it's back.
    #[test]
    fn a_remembered_pick_is_only_its_own_session_and_waits_while_it_is_missing() {
        let mut state = State::new(String::new());
        agents_on_host_fixture(&mut state);
        let both = state.sessions.clone().unwrap();
        let pick = agents::Pick { agent: Agent::Antigravity, pid: 380041, host: Some("rig".into()) };
        state.chosen = Some(pick.clone());
        assert_eq!(state.target().unwrap().tie.agent, Agent::Antigravity);

        for other in [
            agents::Pick { agent: Agent::OpenCode, ..pick.clone() },
            agents::Pick { host: None, ..pick.clone() },
            agents::Pick { pid: 1, ..pick.clone() },
        ] {
            state.chosen = Some(other.clone());
            assert!(state.target().is_none(), "{other:?} is not a session here");
        }

        state.chosen = Some(pick.clone());
        state.session_check.request((), {
            let opencode = both[..1].to_vec();
            move |_| opencode
        });
        assert!(poll_until(&mut state, |s| s.sessions.as_ref().is_some_and(|found| found.len() == 1)));
        assert_eq!(state.chosen, Some(pick.clone()), "kept while its session is missing");
        assert_eq!(state.target().unwrap().tie.agent, Agent::OpenCode, "the only one meanwhile");
        state.session_check.request((), move |_| both);
        assert!(poll_until(&mut state, |s| s.sessions.as_ref().is_some_and(|found| found.len() == 2)));
        assert_eq!(state.target().unwrap().tie.agent, Agent::Antigravity, "and it's back");
    }

    /// An answer that would leave files out opens the confirmation, and nothing is left out
    /// until it's accepted; a file kept there stays in the review, confirmed.
    #[test]
    fn files_are_left_out_only_once_the_user_accepts_the_list() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        state.settings.groq_api_key = Some("gsk_test".into());
        let place = state.place().unwrap();
        let project = state.active_project.clone().unwrap();
        let answer = skip::Verdicts::from([
            ("tests/review_rules.rs".to_owned(), skip::Verdict::new(10, "snapshot")),
            ("src/review/mod.rs".to_owned(), skip::Verdict::new(25, "re-exports")),
            ("src/review/rules.rs".to_owned(), skip::Verdict::new(90, "the rules")),
        ]);
        state.skip_asking = true;
        state.skip_check.request((), move |_| (project, place, Ok(answer)));
        assert!(poll_until(&mut state, |s| s.confirm_skips.is_some()));
        assert!(std::mem::take(&mut state.animate_next), "opened unasked, it animates in");
        assert!(state.skips.is_empty(), "nothing left out before the user says");
        let listed: Vec<_> = state.confirm_skips.as_ref().unwrap().files.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(listed, ["src/review/mod.rs", "tests/review_rules.rs"]);

        let mut rt = Runtime::new(state, view::view, WINDOW_SIZE, Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        let (x, y) = rt.find("confirm-skip-keep/src/review/mod.rs").expect("a Don't ignore for each file");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        let (x, y) = rt.find("confirm-skips-accept").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.0 / 60.0);
        let state = &rt.state;
        assert!(state.confirm_skips.is_none());
        assert_eq!(state.skips.keys().collect::<Vec<_>>(), ["tests/review_rules.rs"]);
        let saved = state.verdicts.folder(state.active_project.as_ref().unwrap(), &state.place().unwrap()).unwrap();
        assert!(saved["tests/review_rules.rs"].ignored());
        assert!(saved["src/review/mod.rs"].confirmed && !saved["src/review/mod.rs"].ignored(), "kept for review");
        assert!(!saved["src/review/rules.rs"].confirmed, "never in question");
        assert!(rt.find("skipped-files").is_none(), "nothing left to confirm, so no row");

        // The palette lists the files to review first, the ignored one last, marked.
        let files: Vec<_> = palette::items(&rt.state)
            .into_iter()
            .filter(|item| item.section == "Changed files")
            .map(|item| (item.label, item.ignored))
            .collect();
        assert_eq!(files.last(), Some(&("tests/review_rules.rs".to_owned(), true)));
        assert!(files[..files.len() - 1].iter().all(|(_, ignored)| !ignored));

        // Ignored files… lists it again, to take it back.
        let state = &mut rt.state;
        state.open_ignored();
        let confirm = state.confirm_skips.as_ref().expect("the ignored files open");
        assert!(confirm.ignored);
        assert_eq!(confirm.files.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>(), ["tests/review_rules.rs"]);
        state.toggle_keep("tests/review_rules.rs");
        state.accept_skips();
        assert!(state.skips.is_empty(), "back in the review");
    }

    /// Listing only changed files leaves out unchanged ones and those that need no review,
    /// until those are shown; listing all files brings everything back.
    #[test]
    fn the_sidebar_lists_only_files_to_review_unless_set_to_all() {
        let mut state = State::new(String::new());
        fixture(&mut state);
        state.all_files = ["README.md", "src/review/rules.rs", "src/review/mod.rs", "tests/review_rules.rs"]
            .map(str::to_owned)
            .to_vec();
        state.skips = skip::Skips::from([("src/review/mod.rs".to_owned(), "re-exports".to_owned())]);
        let listed = |s: &State| {
            ["README.md", "src/review/rules.rs", "src/review/mod.rs", "tests/review_rules.rs"]
                .into_iter()
                .filter(|path| s.tree.contains(path))
                .collect::<Vec<_>>()
        };
        assert!(!state.settings.show_all_files, "changed files only, by default");
        state.rebuild_tree();
        assert_eq!(listed(&state), ["src/review/rules.rs"], "the ignored one and the staged test are out");

        // Staged whole, a file is done and goes; staged partway, it stays.
        let repo = state.repo.as_mut().unwrap();
        let mut staged = repo.files.iter().find(|file| file.path == "src/review/rules.rs").unwrap().clone();
        staged.staged = true;
        repo.files.retain(|file| file.path != "src/review/rules.rs");
        repo.files.push(staged.clone());
        state.rebuild_tree();
        assert!(listed(&state).is_empty());
        state.repo.as_mut().unwrap().files.push(onlydiffs_core::contract::FileChange { staged: false, ..staged });
        state.rebuild_tree();
        assert_eq!(listed(&state), ["src/review/rules.rs"]);
        state.toggle_skipped();
        assert_eq!(listed(&state), ["src/review/rules.rs", "src/review/mod.rs"]);
        state.toggle_skipped();
        state.set_show_all_files(true);
        assert_eq!(listed(&state), ["README.md", "src/review/rules.rs", "src/review/mod.rs", "tests/review_rules.rs"]);
    }

    /// A file that needs no review is a plain file in the tree, and its folder loses its dot
    /// when nothing else in it changed, until they're shown; then it's marked, muted, with
    /// why. An answer about an older change set is dropped.
    #[test]
    fn files_that_need_no_review_are_unmarked_until_shown() {
        use crate::files::{Entry, entry};
        let mut state = State::new(String::new());
        fixture(&mut state);
        state.settings.show_all_files = true;
        state.rebuild_tree();
        let mark = |s: &State, path: &str| s.tree.get(path).and_then(|node| entry(node).cloned());
        assert!(matches!(mark(&state, "tests/review_rules.rs"), Some(Entry::Changed { skip: None, .. })));
        assert_eq!(mark(&state, "tests"), Some(Entry::Holds));

        state.skips = skip::Skips::from([("tests/review_rules.rs".to_owned(), "generated snapshot".to_owned())]);
        state.rebuild_tree();
        assert_eq!(mark(&state, "tests/review_rules.rs"), None, "a plain file");
        assert_eq!(mark(&state, "tests"), None, "nothing to review in it");
        assert_eq!(mark(&state, "src"), Some(Entry::Holds), "the rest stay marked");

        state.toggle_skipped();
        assert!(matches!(
            mark(&state, "tests/review_rules.rs"),
            Some(Entry::Changed { skip: Some(reason), .. }) if reason == "generated snapshot"
        ));

        // Saved verdicts mark the files they skip, for their own project and folder only.
        state.skips.clear();
        state.settings.groq_api_key = Some("gsk_test".into());
        let place = state.place().unwrap();
        let project = state.active_project.clone().unwrap();
        state.verdicts.add(
            &project,
            &place,
            skip::Verdicts::from([
                ("tests/review_rules.rs".to_owned(), skip::Verdict { confirmed: true, ..skip::Verdict::new(10, "snapshot") }),
                ("src/review/mod.rs".to_owned(), skip::Verdict::new(skip::IGNORE_AT_OR_BELOW + 1, "re-exports")),
            ]),
        );
        assert!(state.refresh_skips());
        assert_eq!(state.skips, skip::Skips::from([("tests/review_rules.rs".to_owned(), "snapshot (score 10)".to_owned())]));
        state.active_project = Some("another".into());
        state.refresh_skips();
        assert!(state.skips.is_empty(), "another project's verdicts don't count here");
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
            Some(Err("Choose an agent session first.".into()))
        );
        state.chosen = Some(agents::Pick { agent: Agent::Claude, pid: 4343, host: None });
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
    fn a_blocked_herdr_selection_does_not_send_to_the_only_other_agent() {
        let mut state = State::new(String::new());
        composer_fixture(&mut state);
        let selected = &mut state.sessions.as_mut().unwrap()[0];
        selected.channel = false;
        selected.herdr = Some(agents::herdr::Target::Core {
            socket: "/path/core.sock".into(), address: "t1".into(), created_ms: 1,
        });
        assert_eq!(state.target().unwrap().route(), "Herdr");
        state.sessions.as_mut().unwrap()[0].unavailable = Some("Waiting for approval in Herdr.");
        assert!(state.target().is_none());
        state.send();
        assert!(!state.sending);
        assert_eq!(state.sent, Some(Err("Waiting for approval in Herdr.".into())));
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
        assert!(rt.find("project-picker").is_some());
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
