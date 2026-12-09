//! The sidebar: every file in the project as a tree (rune-kit's `Tree`), the changed ones
//! marked. A changed file opens its diff; any other opens whole, every line numbered and
//! highlighted, and clicking or selecting in it refers to its lines just as in a diff.

use std::collections::{BTreeMap, BTreeSet};

use onlydiffs_core::contract::{ChangeStatus, FileChange};
use rune_kit::{FileNode, FileTree, TreeModel};

use crate::review;
use crate::State;

/// What a tree row knows beyond its name.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A changed file: its status, whether any of it is staged, and its line counts (staged
    /// and unstaged together).
    Changed {
        status: ChangeStatus,
        staged: bool,
        additions: u32,
        deletions: u32,
        /// Why it likely needs no review, when the model said so.
        skip: Option<String>,
    },
    /// A folder with changes somewhere inside.
    Holds,
}

/// `FileTree::build` gives every file data, so an unchanged file's is `None`; a folder's is
/// `None` until it's marked as holding changes.
pub type Files = TreeModel<FileNode<Option<Entry>>>;

/// A row's mark, whatever kind of node it is.
pub fn entry(node: &FileNode<Option<Entry>>) -> Option<&Entry> {
    node.data.as_ref()?.as_ref()
}

impl State {
    /// Lists every file again, for the tree.
    pub fn list_files(&self) {
        if let Some(place) = self.place() {
            self.listing.request(place, |place| {
                let files = review::list_files(&place);
                (place, files)
            });
        }
    }

    /// Takes a finished listing; true when the tree changed.
    pub fn poll_listing(&mut self) -> bool {
        let Some((place, result)) = self.listing.take() else { return false };
        if self.place().as_ref() != Some(&place) {
            return false;
        }
        match result {
            Ok(files) => self.all_files = files,
            Err(error) => self.error = Some(error),
        }
        self.rebuild_tree();
        // Every open and reload lists the files after it, so this is where a change set is
        // complete enough to ask about.
        self.ask_skips();
        true
    }

    /// Builds the tree from the listing and the change list, keeping the folders that were
    /// open. The first time, the folders holding changes open.
    pub fn rebuild_tree(&mut self) {
        let Some(repo) = &self.repo else {
            self.tree = Files::new();
            return;
        };
        let mut marks = marks(&repo.files);
        // Listing only what's left to review, a file staged whole is done: it goes.
        if !self.settings.show_all_files {
            let unstaged: BTreeSet<&str> =
                repo.files.iter().filter(|file| !file.staged).map(|file| file.path.as_str()).collect();
            marks.retain(|path, _| unstaged.contains(path.as_str()));
        }
        // A file that needs no review is a plain file in the tree until they're shown.
        marks.retain(|path, mark| match self.skips.get(path) {
            None => true,
            Some(_) if !self.show_skipped => false,
            Some(reason) => {
                if let Entry::Changed { skip, .. } = mark {
                    *skip = Some(reason.clone());
                }
                true
            }
        });
        // Every file, or only the changed ones still to review (and those that need none,
        // while they're shown).
        let every = if self.settings.show_all_files { self.all_files.as_slice() } else { &[] };
        let paths: BTreeSet<&str> = every.iter().map(String::as_str).chain(marks.keys().map(String::as_str)).collect();
        let open = expanded(&self.tree);
        let first = self.tree.is_empty();
        let mut tree: Files =
            FileTree::new().key("files").build(paths.into_iter().map(|path| (path, marks.get(path).cloned())));
        for path in marks.keys() {
            let mut at = tree.parent(path).map(str::to_owned);
            while let Some(dir) = at {
                if let Some(node) = tree.get_mut(&dir) {
                    node.data = Some(Some(Entry::Holds));
                }
                at = tree.parent(&dir).map(str::to_owned);
            }
        }
        for id in &open {
            if tree.contains(id) {
                tree.set_expanded(id, true);
            }
        }
        if first {
            for path in marks.keys() {
                tree.expand_to(path);
            }
        }
        if let Some(path) = self.main_file().map(|file| file.path.clone())
            && tree.contains(&path)
        {
            tree.expand_to(&path);
            tree.select(&path);
        }
        self.tree = tree;
    }

    /// The file the main review shows: a changed file's row, or an unchanged file opened whole.
    pub fn main_file(&self) -> Option<&FileChange> {
        self.viewing.as_ref().or_else(|| self.selected.and_then(|index| self.repo.as_ref()?.files.get(index)))
    }

    /// The change-list row for `path`: the unstaged one when it has both.
    pub fn changed_index(&self, path: &str) -> Option<usize> {
        let files = &self.repo.as_ref()?.files;
        files
            .iter()
            .position(|file| file.path == path && !file.staged)
            .or_else(|| files.iter().position(|file| file.path == path))
    }

    /// Opens `path` in the main review: its diff when it changed, otherwise the whole file.
    pub fn open_path(&mut self, path: &str) {
        match self.changed_index(path) {
            Some(index) => self.select(index),
            None => self.view_unchanged(path, true),
        }
        if self.tree.contains(path) {
            self.tree.expand_to(path);
            self.tree.select(path);
        }
    }

    /// Shows unchanged `path` whole; `clear` drops what was showing while it loads.
    pub fn view_unchanged(&mut self, path: &str, clear: bool) {
        let Some(place) = self.place() else { return };
        self.viewing = Some(FileChange {
            id: format!("file:{path}"),
            path: path.to_owned(),
            old_path: None,
            status: ChangeStatus::Modified,
            staged: false,
            additions: 0,
            deletions: 0,
            binary: false,
            error: None,
        });
        self.selected = None;
        self.focused_pane = crate::panes::MAIN;
        if clear {
            self.patch = None;
        }
        self.generation += 1;
        let generation = self.generation;
        self.patches.request((place, path.to_owned()), move |(place, path)| {
            (generation, review::load_unchanged(&place, &path))
        });
    }
}

/// Each changed path's mark, its staged and unstaged rows taken together.
fn marks(files: &[FileChange]) -> BTreeMap<String, Entry> {
    let mut marks = BTreeMap::new();
    for file in files {
        let mark = marks.entry(file.path.clone()).or_insert(Entry::Changed {
            status: file.status,
            staged: false,
            additions: 0,
            deletions: 0,
            skip: None,
        });
        if let Entry::Changed { status, staged, additions, deletions, .. } = mark {
            if !file.staged {
                *status = file.status;
            }
            *staged |= file.staged;
            *additions += file.additions;
            *deletions += file.deletions;
        }
    }
    marks
}

/// The folders open in `tree`.
fn expanded(tree: &Files) -> Vec<String> {
    fn walk(tree: &Files, at: Option<&str>, open: &mut Vec<String>) {
        for id in tree.children(at) {
            if tree.is_branch(id) {
                if tree.is_expanded(id) {
                    open.push(id.to_owned());
                }
                walk(tree, Some(id), open);
            }
        }
    }
    let mut open = Vec::new();
    walk(tree, None, &mut open);
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, staged: bool, additions: u32) -> FileChange {
        FileChange {
            id: format!("{}:{path}", if staged { "staged" } else { "unstaged" }),
            path: path.into(),
            old_path: None,
            status: ChangeStatus::Modified,
            staged,
            additions,
            deletions: 0,
            binary: false,
            error: None,
        }
    }

    #[test]
    fn a_path_staged_and_changed_again_is_one_mark() {
        let marks = marks(&[change("src/a.rs", true, 2), change("src/a.rs", false, 3), change("b.rs", false, 1)]);
        assert_eq!(marks.len(), 2);
        assert_eq!(
            marks["src/a.rs"],
            Entry::Changed { status: ChangeStatus::Modified, staged: true, additions: 5, deletions: 0, skip: None }
        );
    }
}
