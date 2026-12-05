//! From grammar capture names to Vesper's syntax colours.
//!
//! Highlighting stores a `HighlightId` — a slot in `KEYS` — not a colour, so
//! the same result can be drawn without highlighting again.

use gpui::{FontStyle, HighlightStyle, Hsla};

use crate::theme::{IconFlavour, hex, hex_alpha};

/// A slot in `KEYS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HighlightId(pub u16);

/// The capture names coloured, most specific forms included. A capture
/// takes the longest of these that it starts with.
const KEYS: &[&str] = &[
    "attribute",
    "boolean",
    "comment",
    "constant",
    "constant.builtin",
    "constructor",
    "embedded",
    "escape",
    "function",
    "function.builtin",
    "function.macro",
    "keyword",
    "label",
    "module",
    "number",
    "operator",
    "property",
    "punctuation",
    "string",
    "string.special",
    "tag",
    "type",
    "type.builtin",
    "variable.builtin",
    "variable.parameter",
];

pub fn key(id: HighlightId) -> &'static str {
    KEYS[id.0 as usize]
}

/// How `id` is drawn in Vesper. The icon asset set does not affect syntax.
pub fn style(id: HighlightId, _flavour: IconFlavour) -> HighlightStyle {
    let color = match key(id) {
        "keyword" | "operator" | "punctuation" | "variable.builtin" => 0xa0a0a0,
        "comment" => 0x8b8b8b,
        "string" | "string.special" => 0x99ffe4,
        "escape" => 0xa0a0a0,
        "number" | "boolean" | "constant" | "constant.builtin" => 0xffc799,
        "function" | "function.macro" | "type" | "constructor" | "module" | "type.builtin"
        | "attribute" | "label" | "tag" => 0xffc799,
        "function.builtin" => 0xff8080,
        "property" | "variable.parameter" | "embedded" => 0xffffff,
        _ => 0xffffff,
    };
    let color: Hsla = if key(id) == "comment" {
        hex_alpha(color, 0x94 as f32 / 255.)
    } else {
        hex(color)
    };
    HighlightStyle {
        color: Some(color),
        font_style: (key(id) == "comment").then_some(FontStyle::Italic),
        ..HighlightStyle::default()
    }
}

/// For each capture in a language's rules, the slot that colours it, or
/// `None` to leave the text as it was.
pub struct HighlightMap(Vec<Option<HighlightId>>);

impl HighlightMap {
    /// `function.method.call` tries itself, then `function.method`, then
    /// `function`.
    pub fn new(capture_names: &[&str]) -> Self {
        let find = |name: &str| {
            let mut candidate = name;
            loop {
                if let Some(ix) = KEYS.iter().position(|key| *key == candidate) {
                    return Some(HighlightId(ix as u16));
                }
                candidate = &candidate[..candidate.rfind('.')?];
            }
        };
        Self(capture_names.iter().map(|name| find(name)).collect())
    }

    pub fn get(&self, capture: u32) -> Option<HighlightId> {
        self.0[capture as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_takes_its_most_specific_key() {
        let map = HighlightMap::new(&["function.method.call", "function.builtin", "spell"]);
        assert_eq!(key(map.get(0).unwrap()), "function");
        assert_eq!(key(map.get(1).unwrap()), "function.builtin");
        assert_eq!(map.get(2), None);
    }
}
