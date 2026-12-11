//! The command palette, as the Tauri app had it: ⌘K opens a search field over a list of
//! commands, changed files and other projects. Typing filters it, ↑↓ move the highlight,
//! Return runs it, Escape or a click outside closes it.
//!
//! Only commands this app can already carry out are listed; staging, committing, themes and
//! updates join once they exist. The diff layout is the settings page's alone.

use onlydiffs_core::contract::ChangeStatus;
use rune::{KeyEvent, TextEdit, Tx};

use crate::State;

/// What a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Refresh,
    Settings,
    CheckForUpdates,
    Commit,
    CommitAll,
    RestartToUpdate,
    AllProjects,
    OpenFile(usize),
    /// Any file in the project, by path.
    OpenPath(String),
    OpenProject(String),
    /// Lists files with no changes in the sidebar, or stops.
    ToggleUnchanged,
    /// Lists the ignored files in the sidebar, or stops.
    ToggleIgnored,
    /// Opens the ignored files, to take some back into the review.
    IgnoredFiles,
}

/// One row: the section it sits under, what it shows, what search matches, and a note on the
/// right (a shortcut or a state).
pub struct Item {
    pub section: &'static str,
    pub label: String,
    pub hint: String,
    /// Left out of the review: drawn muted, with a badge.
    pub ignored: bool,
    search: String,
    pub command: Command,
}

impl Item {
    fn new(section: &'static str, label: impl Into<String>, command: Command) -> Self {
        let label = label.into();
        Self {
            section,
            search: format!("{section} {label}").to_lowercase(),
            label,
            hint: String::new(),
            ignored: false,
            command,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Words search finds that the row doesn't show.
    fn also(mut self, words: &str) -> Self {
        self.search.push(' ');
        self.search.push_str(&words.to_lowercase());
        self
    }
}

/// The open palette: what is typed, and which of the matching rows is highlighted.
pub struct Open {
    pub query: TextEdit,
    pub highlight: usize,
}

/// The section for every other file: shown once something is typed, and only the first
/// [`MAX_FILES`] that match, so a large project doesn't draw thousands of rows.
const FILES: &str = "Files";
const MAX_FILES: usize = 50;

/// Every row for the state as it is, in the order shown.
pub fn items(s: &State) -> Vec<Item> {
    let mut items = Vec::new();
    let in_review = !s.home && s.repo.is_some();
    if in_review {
        items.push(Item::new("Project", "Refresh", Command::Refresh).also("reload diff"));
        items.push(
            Item::new("Project", "Switch project", Command::AllProjects)
                .also("all projects home open another"),
        );
    }
    if let Some(repo) = s.repo.as_ref().filter(|_| in_review) {
        // The files to review first; those left out after, muted.
        let mut files: Vec<_> = repo.files.iter().enumerate().collect();
        files.sort_by_key(|(_, file)| (file.staged, s.skips.contains_key(&file.path)));
        for (index, file) in files {
            let state = match (file.status, file.staged) {
                (ChangeStatus::Untracked, _) => "untracked",
                (_, true) => "staged",
                (_, false) => "unstaged",
            };
            let section = if file.staged { "Staged files" } else { "Changed files" };
            let mut item = Item::new(section, file.path.clone(), Command::OpenFile(index)).hint(state);
            if !file.staged && s.skips.contains_key(&file.path) {
                item.ignored = true;
                item = item.also("ignored");
            }
            items.push(item);
        }
    }
    if in_review {
        let changed: std::collections::HashSet<&str> =
            s.repo.iter().flat_map(|repo| repo.files.iter().map(|file| file.path.as_str())).collect();
        for path in s.all_files.iter().filter(|path| !changed.contains(path.as_str())) {
            items.push(Item::new(FILES, path.clone(), Command::OpenPath(path.clone())));
        }
    }
    if in_review {
        let unchanged = if s.settings.show_all_files { "Hide files with no changes" } else { "Show files with no changes" };
        items.push(Item::new("Sidebar", unchanged, Command::ToggleUnchanged).also("all files unchanged tree"));
        if !s.skips.is_empty() {
            let shown = if s.show_skipped { "Hide ignored files" } else { "Show ignored files" };
            items.push(Item::new("Sidebar", shown, Command::ToggleIgnored).also("skipped no review tree"));
            items.push(
                Item::new("Review", "Ignored files…", Command::IgnoredFiles)
                    .hint(s.skips.len().to_string())
                    .also("skipped no review don't ignore take back"),
            );
        }
    }
    items.push(
        Item::new("App", "Settings", Command::Settings)
            .hint("⌘,")
            .also("preferences diff layout unified split side by side"),
    );
    if s.repo.as_ref().is_some_and(|repo| !repo.files.is_empty()) && !s.home {
        items.insert(0, Item::new("Git", "Commit all changes…", Command::CommitAll).also("stage everything"));
        items.insert(0, Item::new("Git", "Commit staged", Command::Commit).also("save message accepted"));
    }
    if let crate::update::Status::Updated { version } = &s.update {
        items.insert(
            0,
            Item::new("Update", format!("Restart to update to {version}"), Command::RestartToUpdate)
                .also("install new version relaunch"),
        );
    } else {
        items.push(Item::new("App", "Check for updates", Command::CheckForUpdates).also("new version release"));
    }
    let current = s.active_project.as_deref().filter(|_| in_review);
    for project in s.projects.iter().filter(|p| Some(p.id.as_str()) != current) {
        let folders = project.folders.iter().map(|folder| folder.display()).collect::<Vec<_>>().join(" ");
        items.push(
            Item::new("Projects", project.name.clone(), Command::OpenProject(project.id.clone()))
                .also(&format!("open project {folders}")),
        );
    }
    items
}

/// The rows every word of `query` appears in, in their order.
pub fn matching(items: Vec<Item>, query: &str) -> Vec<Item> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    items
        .into_iter()
        .filter(|item| words.iter().all(|word| item.search.contains(word.as_str())))
        .collect()
}

/// The key a row has on screen, for scrolling it into view.
pub fn row_key(index: usize) -> String {
    format!("palette-row/{index}")
}

impl State {
    pub fn toggle_palette(&mut self) {
        self.palette = match self.palette {
            Some(_) => None,
            None => Some(Open {
                query: TextEdit::new(""),
                highlight: 0,
            }),
        };
    }

    pub fn close_palette(&mut self) {
        self.palette = None;
    }

    /// The rows the palette shows now.
    pub fn palette_rows(&self) -> Vec<Item> {
        let query = self.palette.as_ref().map_or("", |open| open.query.text.as_str());
        let mut files = 0;
        matching(items(self), query)
            .into_iter()
            .filter(|item| {
                if item.section != FILES {
                    return true;
                }
                files += 1;
                !query.trim().is_empty() && files <= MAX_FILES
            })
            .collect()
    }

    /// [`State::run_palette`], with the window's `Tx` for what needs it (a relaunch).
    pub fn run_palette_tx(&mut self, index: usize, tx: &mut Tx) {
        let restart = self
            .palette_rows()
            .get(index)
            .is_some_and(|item| item.command == Command::RestartToUpdate);
        if restart {
            self.palette = None;
            tx.relaunch();
        } else {
            self.run_palette(index);
        }
    }

    /// Runs row `index` of what is showing, and closes the palette.
    pub fn run_palette(&mut self, index: usize) {
        let Some(item) = self.palette_rows().into_iter().nth(index) else {
            return;
        };
        self.palette = None;
        match item.command {
            Command::Refresh => self.refresh(),
            Command::Settings => self.open_settings(),
            Command::CheckForUpdates => self.updater.check(true),
            Command::Commit => self.commit(),
            Command::CommitAll => self.commit_all_changes(),
            // Needs the window's Tx; `run_palette_tx` handles it.
            Command::RestartToUpdate => {}
            Command::AllProjects => self.projects(),
            Command::OpenFile(index) => self.select(index),
            Command::OpenPath(path) => self.open_path(&path),
            Command::OpenProject(id) => self.open_project(&id),
            Command::ToggleUnchanged => self.set_show_all_files(!self.settings.show_all_files),
            Command::ToggleIgnored => self.toggle_skipped(),
            Command::IgnoredFiles => self.open_ignored(),
        }
    }

    /// ↑ and ↓ in the search field move the highlight; Return runs it (through `on_submit`).
    pub fn palette_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let count = self.palette_rows().len();
        let Some(open) = self.palette.as_mut() else {
            return false;
        };
        let step: isize = match key.key {
            rune::Key::Down => 1,
            rune::Key::Up => -1,
            _ => return false,
        };
        if count > 0 {
            open.highlight = (open.highlight as isize + step).rem_euclid(count as isize) as usize;
            tx.scroll_into_view(row_key(open.highlight));
        }
        true
    }

    /// Typing starts the highlight over at the first match.
    pub fn palette_edited(&mut self) {
        if let Some(open) = self.palette.as_mut() {
            open.highlight = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.label.as_str()).collect()
    }

    #[test]
    fn every_word_has_to_match_somewhere_in_the_row() {
        let items = vec![
            Item::new("App", "Settings", Command::Settings).also("side by side"),
            Item::new("Project", "Refresh", Command::Refresh),
            Item::new("Changed files", "src/view.rs", Command::OpenFile(0)),
        ];
        assert_eq!(labels(&matching(items, "SETTINGS side")), ["Settings"]);
        let items = vec![
            Item::new("App", "Settings", Command::Settings),
            Item::new("Changed files", "src/view.rs", Command::OpenFile(0)),
        ];
        assert_eq!(labels(&matching(items, "s")), ["Settings", "src/view.rs"]);
    }

    #[test]
    fn an_empty_query_keeps_every_row() {
        let items = vec![
            Item::new("Project", "Refresh", Command::Refresh),
            Item::new("Projects", "onlydiffs", Command::OpenProject("a".into())),
        ];
        assert_eq!(matching(items, "  ").len(), 2);
    }
}
