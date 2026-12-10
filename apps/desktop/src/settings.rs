//! What the settings page sets, kept in `settings.json` beside the projects.
//!
//! The diff layout and the theme live here only: the review has no switch of its own.

use std::path::PathBuf;

use onlydiffs_core::contract::SshHostEntry;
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
    /// The selected theme's id. Missing or retired themes fall back to Vesper.
    pub theme: Option<String>,
    /// SSH hosts opened from the app, with the options each was added with.
    pub ssh_hosts: Vec<SshHostEntry>,
    /// Whether the sidebar lists every file in the folder, or only the changed files that
    /// need review.
    pub show_all_files: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<u16>,
    /// For picking the changed files that likely need no review; kept in plain text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groq_api_key: Option<String>,
}

impl Settings {
    /// Remembers `entry`, replacing the one for the same alias. Typing just the alias of a
    /// host added with options keeps those options.
    pub fn remember_host(&mut self, entry: SshHostEntry) -> &SshHostEntry {
        let index = match self.ssh_hosts.iter().position(|known| known.alias == entry.alias) {
            Some(index) => {
                if !entry.args.is_empty() {
                    self.ssh_hosts[index] = entry;
                }
                index
            }
            None => {
                self.ssh_hosts.push(entry);
                self.ssh_hosts.len() - 1
            }
        };
        &self.ssh_hosts[index]
    }

    /// Where the settings are kept: `ONLYDIFFS_STATE_DIR`, else `~/.onlydiffs`.
    pub fn path() -> Option<PathBuf> {
        let dir = std::env::var_os("ONLYDIFFS_STATE_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".onlydiffs")))?;
        Some(dir.join("settings.json"))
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
        let path = dir.path().join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let settings = Settings {
            diff_layout: DiffLayout::Split,
            theme: Some(crate::themes::VESPER.into()),
            ssh_hosts: vec![SshHostEntry { alias: "build-box".into(), args: vec!["-p".into(), "2222".into()] }],
            show_all_files: true,
            sidebar_width: Some(360),
            groq_api_key: Some("gsk_test".into()),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
    }

    #[test]
    fn a_host_typed_bare_keeps_the_options_it_was_added_with() {
        let host = |args: &[&str]| SshHostEntry {
            alias: "box".into(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
        };
        let mut settings = Settings::default();
        settings.remember_host(host(&["-p", "2222"]));
        assert_eq!(settings.remember_host(host(&[])).args, ["-p", "2222"]);
        assert_eq!(settings.remember_host(host(&["-p", "22"])).args, ["-p", "22"]);
        assert_eq!(settings.ssh_hosts.len(), 1);
    }
}
