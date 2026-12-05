//! What the settings page sets, kept in `rune-settings.json` beside the projects.
//!
//! The diff layout and the theme live here only: the review has no switch of its own.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffLayout {
    /// Removed lines above the added lines that replace them.
    #[default]
    Unified,
    /// The old version on the left, the new on the right.
    Split,
}

impl DiffLayout {
    pub const ALL: [DiffLayout; 2] = [DiffLayout::Unified, DiffLayout::Split];

    pub fn label(self) -> &'static str {
        match self {
            DiffLayout::Unified => "Unified",
            DiffLayout::Split => "Split",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            DiffLayout::Unified => "unified",
            DiffLayout::Split => "split",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub diff_layout: DiffLayout,
    /// A theme id from `themes::all`; `None` until the first run picks one.
    pub theme: Option<String>,
}

impl Settings {
    /// Where the settings are kept: `ONLYDIFFS_STATE_DIR`, else `~/.onlydiffs`.
    pub fn path() -> Option<PathBuf> {
        let dir = std::env::var_os("ONLYDIFFS_STATE_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".onlydiffs")))?;
        Some(dir.join("rune-settings.json"))
    }

    /// The settings saved at `path`, or the defaults.
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Writes beside the file and renames, so a crash mid-write never leaves half a file.
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let partial = path.with_extension("json.partial");
        std::fs::write(&partial, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(partial, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_save_and_default_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rune-settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let settings = Settings {
            diff_layout: DiffLayout::Split,
            theme: Some("sonoran-dusk".into()),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
    }
}
