//! Diff panes around the main review, one file each, as Rex panes hold one terminal each. A
//! file's context menu opens its diff to the right of the focused pane or below it. The layout
//! is a binary tree of rune-kit `SplitPane`s whose leaves are panes; the main review is leaf 0.
//! Each pane follows its file by id, reloading with the repository.


use rune::{Latest, PopupItem, PopupMenu, Tx};
use rune_kit::SplitAxis;

use crate::review::{self, Patch};
use crate::State;

/// The most panes beside the main one; past this they get too small to read.
pub const MAX_PANES: usize = 6;

/// The main review's place in the layout.
pub const MAIN: u64 = 0;

/// Where a new pane goes, from the focused one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Right,
    Below,
}

pub enum Node {
    Leaf(u64),
    Split {
        id: u64,
        axis: SplitAxis,
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Default for Node {
    fn default() -> Self {
        Node::Leaf(MAIN)
    }
}

impl Node {
    /// Puts `new` beside leaf `at`, splitting it in half; false when `at` isn't here.
    fn split(&mut self, at: u64, new: u64, axis: SplitAxis, id: u64) -> bool {
        match self {
            Node::Leaf(leaf) if *leaf == at => {
                *self = Node::Split {
                    id,
                    axis,
                    ratio: 0.5,
                    first: Box::new(Node::Leaf(at)),
                    second: Box::new(Node::Leaf(new)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { first, second, .. } => {
                first.split(at, new, axis, id) || second.split(at, new, axis, id)
            }
        }
    }

    /// Takes leaf `id` out; its sibling takes the split's place.
    fn remove(self, id: u64) -> Option<Node> {
        match self {
            Node::Leaf(leaf) if leaf == id => None,
            Node::Leaf(_) => Some(self),
            Node::Split { id: split, axis, ratio, first, second } => {
                match (first.remove(id), second.remove(id)) {
                    (Some(first), Some(second)) => Some(Node::Split {
                        id: split,
                        axis,
                        ratio,
                        first: Box::new(first),
                        second: Box::new(second),
                    }),
                    (Some(only), None) | (None, Some(only)) => Some(only),
                    (None, None) => None,
                }
            }
        }
    }

    fn set_ratio(&mut self, split: u64, value: f32) {
        if let Node::Split { id, ratio, first, second, .. } = self {
            if *id == split {
                *ratio = value;
            } else {
                first.set_ratio(split, value);
                second.set_ratio(split, value);
            }
        }
    }

    fn contains(&self, leaf: u64) -> bool {
        match self {
            Node::Leaf(id) => *id == leaf,
            Node::Split { first, second, .. } => first.contains(leaf) || second.contains(leaf),
        }
    }
}

pub struct DiffPane {
    /// Its leaf in the layout, and stable across reloads for keys.
    pub id: u64,
    /// The file row this tab shows (`FileChange::id`).
    pub file_id: String,
    pub path: String,
    /// `None` while loading; the file left the change list when `gone`.
    pub patch: Option<Result<Patch, String>>,
    pub gone: bool,
    /// Bumped each load, so the tab's rows rebuild when its diff changes.
    pub generation: u64,
    loads: Latest<Result<Patch, String>>,
}

impl State {
    fn new_id(&mut self) -> u64 {
        self.next_pane += 1;
        self.next_pane
    }

    fn new_pane(&mut self, index: usize) -> Option<DiffPane> {
        let file = self.repo.as_ref()?.files.get(index)?.clone();
        let loads = Latest::default();
        if let Some(waker) = &self.waker {
            loads.set_waker(waker.clone());
        }
        let mut pane = DiffPane {
            id: self.new_id(),
            file_id: file.id,
            path: file.path,
            patch: None,
            gone: false,
            generation: 0,
            loads,
        };
        self.load_pane(&mut pane);
        Some(pane)
    }

    /// Opens file `index` in a new pane to the right of, or below, the focused pane.
    pub fn open_beside(&mut self, index: usize, place: Place) {
        if self.panes.len() >= MAX_PANES {
            self.error = Some(format!("At most {MAX_PANES} extra panes; close one first."));
            return;
        }
        let Some(pane) = self.new_pane(index) else { return };
        let id = pane.id;
        let split = self.new_id();
        let axis = match place {
            Place::Right => SplitAxis::Horizontal,
            Place::Below => SplitAxis::Vertical,
        };
        let at = if self.layout.contains(self.focused_pane) { self.focused_pane } else { MAIN };
        self.layout.split(at, id, axis, split);
        self.panes.push(pane);
        self.focused_pane = id;
        // A new pane would be hidden behind a zoomed one.
        self.zoomed = None;
    }

    /// Zooms pane `id` over the review area, or puts the layout back as it was.
    pub fn toggle_zoom(&mut self, id: u64) {
        self.zoomed = if self.zoomed == Some(id) { None } else { Some(id) };
        self.focused_pane = id;
    }

    /// The pane shown alone, while it's still open.
    pub fn zoomed_pane(&self) -> Option<u64> {
        self.zoomed.filter(|id| self.layout.contains(*id))
    }

    pub fn close_pane(&mut self, id: u64) {
        self.panes.retain(|pane| pane.id != id);
        self.layout = std::mem::take(&mut self.layout).remove(id).unwrap_or_default();
        if self.focused_pane == id {
            self.focused_pane = MAIN;
        }
        if self.zoomed == Some(id) {
            self.zoomed = None;
        }
    }

    pub fn set_split_ratio(&mut self, split: u64, ratio: f32) {
        self.layout.set_ratio(split, ratio);
    }

    #[cfg(test)]
    pub fn layout_contains_only_main(&self) -> bool {
        matches!(self.layout, Node::Leaf(MAIN))
    }

    /// Clicking in a pane focuses it, so the next split happens there.
    pub fn focus_pane(&mut self, id: u64) {
        self.focused_pane = id;
    }

    fn load_pane(&self, tab: &mut DiffPane) {
        let (Some(repo), Some(place)) = (&self.repo, self.place()) else { return };
        let Some(file) = crate::accept::follow(&repo.files, &tab.file_id, &tab.path).cloned() else {
            tab.gone = true;
            return;
        };
        tab.gone = false;
        tab.file_id = file.id.clone();
        tab.path = file.path.clone();
        tab.loads.request((place, file), |(place, file)| review::load_patch(&place, &file));
    }

    /// After the repository is read again: every pane reloads its file, or says it's gone.
    pub fn reload_panes(&mut self) {
        let mut panes = std::mem::take(&mut self.panes);
        for pane in &mut panes {
            self.load_pane(pane);
        }
        self.panes = panes;
    }

    /// Leaving the folder closes its panes.
    pub fn clear_panes(&mut self) {
        self.panes.clear();
        self.layout = Node::default();
        self.focused_pane = MAIN;
        self.zoomed = None;
    }

    /// Takes finished loads; true when a pane changed.
    pub fn poll_panes(&mut self) -> bool {
        let mut changed = false;
        for tab in &mut self.panes {
            if let Some(patch) = tab.loads.take() {
                tab.patch = Some(patch);
                tab.generation += 1;
                changed = true;
            }
        }
        changed
    }

    /// The right-click menu on file row `index`.
    pub fn file_menu(&mut self, index: usize, anchor: rune::PointerPress, tx: &mut Tx) {
        let room = self.panes.len() < MAX_PANES;
        let ignore = self.repo.as_ref().and_then(|repo| repo.files.get(index)).and_then(|file| {
            let revision = crate::skip::review_revision(file)?;
            (!self.skips.contains_key(&file.path)).then(|| (file.path.clone(), revision.to_owned()))
        });
        let mut menu = PopupMenu::new()
            .item(PopupItem::new("open", "Open Diff"))
            .separator()
            .item(PopupItem::new("open-right", "Open Diff to the Right").enabled(room))
            .item(PopupItem::new("open-below", "Open Diff Below").enabled(room));
        if ignore.is_some() {
            menu = menu.separator().item(PopupItem::new("ignore-change", "Ignore this change"));
        }
        tx.popup_menu(menu, anchor, move |s: &mut State, picked, _| match picked {
            Some("open") => {
                s.focused_pane = MAIN;
                s.select(index);
            }
            Some("open-right") => s.open_beside(index, Place::Right),
            Some("open-below") => s.open_beside(index, Place::Below),
            Some("ignore-change") => {
                if let Some((path, revision)) = &ignore {
                    s.ignore_change(path, revision);
                }
            }
            _ => {}
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(node: &Node) -> Vec<u64> {
        match node {
            Node::Leaf(id) => vec![*id],
            Node::Split { first, second, .. } => [leaves(first), leaves(second)].concat(),
        }
    }

    #[test]
    fn splitting_and_removing_keeps_the_rest_in_order() {
        let mut tree = Node::default();
        assert!(tree.split(MAIN, 1, SplitAxis::Horizontal, 10));
        assert!(tree.split(1, 2, SplitAxis::Vertical, 11));
        assert!(tree.split(MAIN, 3, SplitAxis::Vertical, 12));
        assert_eq!(leaves(&tree), [MAIN, 3, 1, 2]);
        let tree = tree.remove(1).unwrap();
        assert_eq!(leaves(&tree), [MAIN, 3, 2]);
        let tree = tree.remove(3).unwrap().remove(2).unwrap();
        assert!(matches!(tree, Node::Leaf(MAIN)));
    }
}
