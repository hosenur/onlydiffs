//! The app's themes: Vesper, then the 41 themes copied from Rex into `assets/themes.json`.
//! They ship with the app, so nothing here needs Rex installed. On first run the app starts in the theme Rex is set to, when Rex is
//! there and its theme is one of these.

use std::process::Command;
use std::sync::OnceLock;

use serde::Deserialize;

pub const VESPER: &str = "vesper";

/// Code colours. Rex themes take them from their terminal palette.
#[derive(Debug, Deserialize)]
pub struct Syntax {
    pub keyword: String,
    pub comment: String,
    pub string: String,
    pub number: String,
    pub function: String,
    pub builtin: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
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

/// Every theme: Vesper first, then Rex's in Rex's order.
pub fn all() -> &'static [Theme] {
    static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();
    THEMES.get_or_init(|| {
        let vesper: Theme = serde_json::from_str(VESPER_JSON).expect("Vesper parses");
        let rex: Vec<Theme> = serde_json::from_str(include_str!("../assets/themes.json"))
            .expect("assets/themes.json parses");
        std::iter::once(vesper).chain(rex).collect()
    })
}

/// The theme called `id`, or Vesper for one this build doesn't have.
pub fn find(id: &str) -> &'static Theme {
    let themes = all();
    themes.iter().find(|theme| theme.id == id).unwrap_or(&themes[0])
}

/// The theme Rex is set to for the system's current appearance, when Rex is installed and
/// it is one of ours.
pub fn rex_choice() -> Option<String> {
    let dark = defaults(&["-g", "AppleInterfaceStyle"]).is_some_and(|style| style == "Dark");
    let key = if dark { "Workspace.darkThemeID" } else { "Workspace.lightThemeID" };
    let id = defaults(&["com.superlogical.rex", key])?;
    all().iter().any(|theme| theme.id == id).then_some(id)
}

fn defaults(args: &[&str]) -> Option<String> {
    let out = Command::new("/usr/bin/defaults").arg("read").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_parses_with_valid_colours() {
        let themes = all();
        assert_eq!(themes[0].id, VESPER);
        assert!(themes.len() > 40, "Rex's themes are bundled");
        for theme in themes {
            for value in [
                &theme.base, &theme.surface, &theme.border, &theme.text, &theme.accent,
                &theme.selection, &theme.added_bg, &theme.syntax.comment, &theme.syntax.string,
            ] {
                assert!(rune::color::hex(value).is_some(), "{}: {value}", theme.id);
            }
        }
        assert_eq!(find("sonoran-dusk").accent, "#e8a860");
        assert_eq!(find("no-such-theme").id, VESPER);
    }
}
