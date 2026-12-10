//! Built-in palettes adapted from Vesper, Rosé Pine and Catppuccin.

use std::sync::OnceLock;

use serde::Deserialize;

pub const VESPER: &str = "vesper";

/// Code colours.
#[derive(Clone, Debug, Deserialize)]
pub struct Syntax {
    pub keyword: String,
    pub comment: String,
    pub string: String,
    pub number: String,
    pub function: String,
    pub builtin: String,
    pub text: String,
    #[serde(default = "default_italic_comments")]
    pub italic_comments: bool,
}

fn default_italic_comments() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub base: String,
    pub surface: String,
    pub border: String,
    pub input: String,
    pub selected: String,
    pub hover: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub accent_hover: String,
    pub on_accent: String,
    pub selection: String,
    pub added: String,
    pub added_bg: String,
    pub removed: String,
    pub removed_bg: String,
    pub syntax: Syntax,
}

/// Vesper as the app had it (github.com/raunofreiberg/vesper).
const VESPER_JSON: &str = r##"{
    "id": "vesper", "name": "Vesper", "dark": true,
    "base": "#101010", "surface": "#161616", "border": "#1c1c1c", "input": "#1c1c1c",
    "selected": "#232323", "hover": "#282828", "text": "#ffffff", "muted": "#a0a0a0",
    "accent": "#ffc799", "accent_hover": "#ffcfa8", "on_accent": "#000000",
    "selection": "#ffffff25", "added": "#99ffe4", "added_bg": "#99ffe415",
    "removed": "#ff8080", "removed_bg": "#ff808015",
    "syntax": {
        "keyword": "#a0a0a0", "comment": "#8b8b8b94", "string": "#99ffe4", "number": "#ffc799",
        "function": "#ffc799", "builtin": "#ff8080", "text": "#ffffff"
    }
}"##;

pub fn all() -> &'static [Theme] {
    static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();
    THEMES.get_or_init(|| {
        let mut themes = vec![serde_json::from_str(VESPER_JSON).expect("Vesper parses")];
        let palettes: Vec<Theme> = serde_json::from_str(include_str!("../assets/theme-palettes.json"))
            .expect("the bundled palettes parse");
        for theme in palettes {
            if theme.id.starts_with("rose-pine") {
                // Rosé Pine publishes each palette with and without italics.
                let mut plain = theme.clone();
                plain.id.push_str("-no-italics");
                plain.name.push_str(" (no italics)");
                plain.syntax.italic_comments = false;
                themes.extend([theme, plain]);
            } else {
                themes.push(theme);
            }
        }
        themes
    })
}

pub fn find(id: Option<&str>) -> &'static Theme {
    let themes = all();
    let id = id.unwrap_or(VESPER);
    themes.iter().find(|theme| theme.id == id).unwrap_or(&themes[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_official_variant_has_a_valid_palette() {
        let themes = all();
        assert_eq!(themes.iter().map(|theme| theme.id.as_str()).collect::<Vec<_>>(), [
            VESPER,
            "rose-pine", "rose-pine-no-italics",
            "rose-pine-moon", "rose-pine-moon-no-italics",
            "rose-pine-dawn", "rose-pine-dawn-no-italics",
            "catppuccin-latte", "catppuccin-frappe", "catppuccin-macchiato", "catppuccin-mocha",
        ]);
        assert_eq!(find(None).id, VESPER);
        assert_eq!(find(Some("solarized-light")).id, VESPER);
        assert_eq!(find(Some(VESPER)).accent, "#ffc799");
        for theme in themes {
            for value in [
                &theme.base, &theme.surface, &theme.border, &theme.input, &theme.selected,
                &theme.hover, &theme.text, &theme.muted, &theme.accent, &theme.accent_hover,
                &theme.on_accent, &theme.selection, &theme.added, &theme.added_bg, &theme.removed,
                &theme.removed_bg, &theme.syntax.keyword, &theme.syntax.comment, &theme.syntax.string,
                &theme.syntax.number, &theme.syntax.function, &theme.syntax.builtin, &theme.syntax.text,
            ] {
                assert!(rune::color::hex(value).is_some(), "{}: {value}", theme.id);
            }
        }
    }

    #[test]
    fn rose_pine_no_italics_keeps_the_same_palette() {
        use crate::syntax::theme::{HighlightMap, style};

        let comment = HighlightMap::new(&["comment"]).get(0).unwrap();
        for id in ["rose-pine", "rose-pine-moon", "rose-pine-dawn"] {
            let standard = find(Some(id));
            let plain = find(Some(&format!("{id}-no-italics")));
            assert_ne!(standard.id, plain.id);
            assert_eq!((&standard.base, standard.dark), (&plain.base, plain.dark));
            let (color, italic) = style(comment, &standard.syntax);
            assert!(italic);
            assert_eq!(style(comment, &plain.syntax), (color, false));
        }
    }
}
