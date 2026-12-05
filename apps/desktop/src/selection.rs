//! A text selection in a diff, as a reference: the lines it spans and exactly what it took.

use crate::agents::LineReference;
use crate::engine::{Line, Row, RowKind, SplitRow};
use crate::review::Patch;
use crate::State;

impl State {
    /// Adds the selection across diff rows `first..=last` of the main review (`pane` `None`)
    /// or a pane, on the left side of a split diff when `left`, as a chip.
    pub fn reference_selection(&mut self, pane: Option<usize>, first: usize, last: usize, left: bool, text: &str) {
        let excerpt = text.trim_end_matches('\n');
        if excerpt.trim().is_empty() {
            return;
        }
        let (path, patch) = match pane {
            Some(index) => match self.panes.get(index) {
                Some(pane) => (pane.path.clone(), pane.patch.as_ref()),
                None => return,
            },
            None => match self.selected.and_then(|index| self.repo.as_ref()?.files.get(index)) {
                Some(file) => (file.path.clone(), self.patch.as_ref()),
                None => return,
            },
        };
        let Some(Ok(Patch::Text(patch))) = patch else { return };
        let split = self.split();
        let lines: Vec<&Line> = (first..=last)
            .filter_map(|index| {
                if split {
                    match patch.split.get(index)? {
                        SplitRow::Pair { left: l, right: r } => if left { l.as_ref() } else { r.as_ref() },
                        SplitRow::Fold { .. } => None,
                    }
                } else {
                    match patch.rows.get(index)? {
                        Row::Line(line) => Some(line),
                        Row::Fold { .. } => None,
                    }
                }
            })
            .collect();
        let Some(reference) = span(&path, &lines, excerpt) else { return };
        // A double-click presses the line before it selects the word: the word replaces it.
        let pressed_first = self.references.last().is_some_and(|(_, last)| {
            last.excerpt.is_none() && last.path == reference.path && last.line == reference.line && last.removed == reference.removed
        });
        if !(pressed_first && self.replace_last_reference(reference.clone())) {
            self.compose(reference);
        }
    }
}

/// The reference for a selection over `lines`: removed lines by their old numbers when that's
/// all it took, otherwise the lines of the new version it touched.
fn span(path: &str, lines: &[&Line], excerpt: &str) -> Option<LineReference> {
    let removed = lines.iter().all(|line| line.kind == RowKind::Removed);
    let numbers: Vec<u32> = lines
        .iter()
        .filter_map(|line| {
            if removed {
                line.old_number
            } else if line.kind == RowKind::Removed {
                None
            } else {
                line.new_number.or(line.old_number)
            }
        })
        .collect();
    let (first, last) = (*numbers.iter().min()?, *numbers.iter().max()?);
    Some(LineReference {
        path: path.to_owned(),
        line: Some(first),
        end: (last != first).then_some(last),
        removed,
        text: lines.first().map(|line| line.text.clone()).unwrap_or_default(),
        excerpt: Some(excerpt.to_owned()),
    })
}
