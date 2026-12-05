//! The composer's message: text with references inline, each one an atomic pill in the field
//! (`Mark::Pill`) whose id points at its `LineReference`. The caret steps over a pill and
//! Backspace takes it whole, so a reference sits exactly where it was put: "replace [this]
//! with [that]" keeps its order, and one message can carry several requests.

use rune::TextEdit;

use crate::agents::{LineReference, Part};
use crate::State;

impl State {
    /// Puts `reference` in the message at the caret, as a pill followed by a space, and opens
    /// the composer.
    pub fn compose(&mut self, reference: LineReference) {
        let id = self.register(reference.clone());
        self.composing = true;
        self.sent = None;
        self.draft.insert_pill(id, &pill_label(&reference));
        self.draft.insert(" ");
    }

    /// Puts the most recent pill's reference back with `reference`: a double-click presses
    /// the line before it selects the word, and the word should be all that's left.
    pub fn replace_last_reference(&mut self, reference: LineReference) -> bool {
        let Some((last_id, _)) = self.references.last() else { return false };
        let Some(range) = self.draft.pills().find(|(_, id)| id == last_id).map(|(range, _)| range) else {
            return false;
        };
        let id = self.register(reference.clone());
        self.draft.replace_with_pill(range, id, &pill_label(&reference));
        true
    }

    fn register(&mut self, reference: LineReference) -> String {
        self.next_reference += 1;
        let id = format!("ref-{}", self.next_reference);
        self.references.push((id.clone(), reference));
        id
    }

    /// The references still in the message, in the order they appear.
    pub fn held(&self) -> Vec<&LineReference> {
        self.draft.pills().filter_map(|(_, id)| self.reference(id)).collect()
    }

    fn reference(&self, id: &str) -> Option<&LineReference> {
        self.references.iter().find(|(held, _)| held == id).map(|(_, reference)| reference)
    }

    /// The message as typed, split at its pills.
    pub fn message_parts(&self) -> Vec<Part<'_>> {
        let text = self.draft.text.as_str();
        let mut parts = Vec::new();
        let mut at = 0;
        for (range, id) in self.draft.pills() {
            parts.push(Part::Text(&text[at..range.start]));
            match self.reference(id) {
                Some(reference) => parts.push(Part::Reference(reference)),
                None => parts.push(Part::Text(&text[range.clone()])),
            }
            at = range.end;
        }
        parts.push(Part::Text(&text[at..]));
        parts
    }

    pub fn close_composer(&mut self) {
        self.composing = false;
        self.draft = TextEdit::new("");
        self.references.clear();
        self.sent = None;
    }
}

/// What a pill shows: `rules.rs:3`, or for a selection `rules.rs:3 “touches_conf…”`.
pub fn pill_label(reference: &LineReference) -> String {
    // The file name is enough in the field; the message carries the full path.
    let file = reference.path.rsplit('/').next().unwrap_or(&reference.path);
    let name = LineReference { path: file.to_owned(), ..reference.clone() }.label();
    match &reference.excerpt {
        Some(excerpt) => {
            let first = excerpt.lines().next().unwrap_or_default().trim();
            let short: String = first.chars().take(24).collect();
            let more = first.chars().count() > 24 || excerpt.lines().count() > 1;
            format!("{name} “{short}{}”", if more { "…" } else { "" })
        }
        None => name,
    }
}
