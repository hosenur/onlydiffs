//! File and folder icons from Material Icon Theme (material-extensions/vscode-material-icon-theme,
//! MIT; see `assets/file-icons/LICENSE`): about 1,200 icons in their own colours, folders by
//! name (`src`, `tests`, `.github`), some drawn again for light themes. `file_icons_table.rs`
//! maps names to icons and embeds the SVGs; `tools/material_icons.py` generates it.

use std::collections::HashMap;
use std::sync::OnceLock;

use rune::Icon;

use crate::file_icons_table::{EXTENSIONS, FILE, FILE_NAMES, FOLDER, FOLDER_OPEN, FOLDERS, ICONS, LIGHT};

/// The icon for the file at `path`: by its whole name, then its longest extension that has
/// one (`d.ts` before `ts`), else a plain file.
pub fn for_path(path: &str, dark: bool) -> &'static Icon {
    icon(name_for(path), dark)
}

/// A closed folder, unnamed.
pub fn folder(dark: bool) -> &'static Icon {
    icon(FOLDER, dark)
}

/// The folder at `path`, open or closed as it shows in a tree, by its name. A tree that
/// joins folders (`src/review`) shows the last one's.
pub fn folder_shown(path: &str, open: bool, dark: bool) -> &'static Icon {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let icon_name = match FOLDERS.binary_search_by(|(folder, ..)| (*folder).cmp(name.as_str())) {
        Ok(index) if open => FOLDERS[index].2,
        Ok(index) => FOLDERS[index].1,
        Err(_) if open => FOLDER_OPEN,
        Err(_) => FOLDER,
    };
    icon(icon_name, dark)
}

fn name_for(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if let Some(icon) = lookup(FILE_NAMES, &name) {
        return icon;
    }
    // Every extension the name has, longest first: "a.d.ts" tries "d.ts", then "ts".
    let mut rest = name.as_str();
    while let Some((_, extension)) = rest.split_once('.') {
        if let Some(icon) = lookup(EXTENSIONS, extension) {
            return icon;
        }
        rest = extension;
    }
    FILE
}

/// The tables are sorted by key.
fn lookup(table: &'static [(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.binary_search_by(|(name, _)| (*name).cmp(key)).ok().map(|index| table[index].1)
}

fn icon(name: &str, dark: bool) -> &'static Icon {
    static ICON_SET: OnceLock<HashMap<&'static str, Icon>> = OnceLock::new();
    let set = ICON_SET.get_or_init(|| {
        ICONS
            .iter()
            .filter_map(|(name, svg)| {
                let body = std::str::from_utf8(svg).ok()?;
                let id: &'static str = Box::leak(format!("material/{name}").into_boxed_str());
                Some((*name, Icon::svg(id, body)))
            })
            .collect()
    });
    let name = if dark { name } else { lookup(LIGHT, name).unwrap_or(name) };
    set.get(name).or_else(|| set.get(FILE)).expect("the plain file icon is bundled")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_name_then_its_longest_extension() {
        assert_eq!(name_for("apps/web/Package.json"), lookup(FILE_NAMES, "package.json").unwrap());
        assert_eq!(name_for("src/main.RS"), "rust");
        assert_eq!(name_for("types/index.d.ts"), lookup(EXTENSIONS, "d.ts").unwrap());
        assert_ne!(name_for("types/index.d.ts"), name_for("src/index.ts"));
        assert_eq!(name_for("notes/unknown.zzz"), FILE);
    }

    #[test]
    fn a_folder_is_known_by_its_last_name_and_shows_open_or_closed() {
        assert_eq!(folder_shown("apps/desktop/src", false, true).name, "material/folder-src");
        assert_eq!(folder_shown("src", true, true).name, "material/folder-src-open");
        assert_eq!(folder_shown("src/Tests", false, true).name, folder_shown("tests", false, true).name);
        assert_eq!(folder_shown("src/zzz-unknown", true, true).name, "material/folder-open");
    }

    /// Every icon a table points at is bundled, and the tables are sorted, as the lookup needs.
    #[test]
    fn every_mapped_icon_is_bundled() {
        let names = |table: &[(&'static str, &'static str)]| table.iter().map(|pair| pair.0).collect::<Vec<_>>();
        for keys in [names(FILE_NAMES), names(EXTENSIONS), names(LIGHT), FOLDERS.iter().map(|f| f.0).collect(), ICONS.iter().map(|i| i.0).collect()] {
            assert!(keys.windows(2).all(|pair| pair[0] < pair[1]), "sorted and unique");
        }
        let bundled = |name: &str| ICONS.binary_search_by(|(icon, _)| (*icon).cmp(name)).is_ok();
        let mapped = FILE_NAMES.iter().chain(EXTENSIONS).chain(LIGHT).flat_map(|(_, icon)| [*icon]);
        let folders = FOLDERS.iter().flat_map(|(_, closed, open)| [*closed, *open]);
        for icon in mapped.chain(folders).chain([FILE, FOLDER, FOLDER_OPEN]) {
            assert!(bundled(icon), "{icon}");
        }
        assert!(for_path("src/main.rs", true).body.contains("<svg"));
    }
}
