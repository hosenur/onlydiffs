//! From grammar capture names to the theme's syntax colours.
//!
//! Highlighting stores a `HighlightId` — a slot in `KEYS` — not a colour, so
//! the same result can be drawn without highlighting again.

use rune::Color;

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

/// The colour `id` draws in under `syntax`, and whether it is italic (comments).
pub fn style(id: HighlightId, syntax: &crate::themes::Syntax) -> (Color, bool) {
    let value = match key(id) {
        "keyword" | "operator" | "punctuation" | "variable.builtin" | "escape" => &syntax.keyword,
        "comment" => &syntax.comment,
        "string" | "string.special" => &syntax.string,
        "number" | "boolean" | "constant" | "constant.builtin" => &syntax.number,
        "function" | "function.macro" | "type" | "constructor" | "module" | "type.builtin"
        | "attribute" | "label" | "tag" => &syntax.function,
        "function.builtin" => &syntax.builtin,
        _ => &syntax.text,
    };
    let color = rune::color::hex(value).unwrap_or(Color::WHITE);
    (color, key(id) == "comment" && syntax.italic_comments)
}

/// For each capture in a language's rules, the slot that colours it, or
/// `None` to leave the text as it was.
pub struct HighlightMap(Vec<Option<HighlightId>>);

impl HighlightMap {
    /// `function.method.call` tries itself, then `function.method`, then
    /// `function`.
    pub fn new(capture_names: &[&str]) -> Self {
        let find = |name: &str| {
            let mut candidate = legacy(name).unwrap_or(name);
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

/// nvim-treesitter's pre-2024 capture names, which some grammars' bundled
/// queries (Kotlin's) still use, as the names `KEYS` knows them by.
fn legacy(name: &str) -> Option<&'static str> {
    Some(match name {
        "conditional" | "repeat" | "include" | "exception" => "keyword",
        "float" => "number",
        "character" => "string",
        "string.regex" => "string.special",
        "string.escape" => "escape",
        "namespace" => "module",
        "parameter" => "variable.parameter",
        _ => return None,
    })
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

    #[test]
    fn old_nvim_names_find_their_current_keys() {
        let map = HighlightMap::new(&["conditional", "float", "parameter", "keyword.function"]);
        assert_eq!(key(map.get(0).unwrap()), "keyword");
        assert_eq!(key(map.get(1).unwrap()), "number");
        assert_eq!(key(map.get(2).unwrap()), "variable.parameter");
        assert_eq!(key(map.get(3).unwrap()), "keyword");
    }
}
