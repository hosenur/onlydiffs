//! Seti, Devicons, and Codicon glyphs in the bundled Nerd Fonts v3.5.1 faces.

pub fn for_path(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    match name.as_str() {
        "dockerfile"
        | "containerfile"
        | "compose.yml"
        | "compose.yaml"
        | "docker-compose.yml"
        | "docker-compose.yaml" => "\u{e650}",
        "makefile" | "gnumakefile" | "justfile" => "\u{e673}",
        ".gitignore" | ".gitattributes" | ".gitmodules" => "\u{e702}",
        "license" | "licence" | "copying" => "\u{e60a}",
        "readme" | "changelog" => "\u{e609}",
        ".env" | ".editorconfig" => "\u{e615}",
        _ => match name.rsplit_once('.').map(|(_, ext)| ext) {
            Some("rs") => "\u{e68b}",
            Some("js" | "mjs" | "cjs") => "\u{e60c}",
            Some("ts" | "mts" | "cts") => "\u{e628}",
            Some("jsx" | "tsx") => "\u{e625}",
            Some("py" | "pyi") => "\u{e606}",
            Some("go") => "\u{e627}",
            Some("java") => "\u{e66d}",
            Some("kt" | "kts") => "\u{e634}",
            Some("swift") => "\u{e699}",
            Some("c" | "h") => "\u{e649}",
            Some("cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx") => "\u{e7a3}",
            Some("cs") => "\u{e7b2}",
            Some("rb" | "rake") => "\u{e605}",
            Some("php") => "\u{e608}",
            Some("zig") => "\u{e6a9}",
            Some("lua") => "\u{e620}",
            Some("ex" | "exs") => "\u{e62d}",
            Some("sh" | "bash" | "zsh" | "fish") => "\u{e691}",
            Some("html" | "htm") => "\u{e60e}",
            Some("css") => "\u{e614}",
            Some("sass" | "scss") => "\u{e603}",
            Some("vue") => "\u{e6a0}",
            Some("svelte") => "\u{e697}",
            Some("json" | "jsonc") => "\u{e80b}",
            Some("yml" | "yaml") => "\u{e8eb}",
            Some("toml" | "ini" | "cfg" | "conf" | "env") => "\u{e615}",
            Some("xml" | "plist") => "\u{e619}",
            Some("sql" | "db" | "sqlite") => "\u{e706}",
            Some("md" | "mdx" | "markdown") => "\u{e609}",
            Some("txt" | "log") => "\u{e64e}",
            Some("png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" | "avif") => "\u{e60d}",
            Some("zip" | "tar" | "gz" | "xz" | "7z") => "\u{e6aa}",
            Some("lock") => "\u{e672}",
            _ => "\u{ea7b}",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::for_path;

    #[test]
    fn uses_the_basename_and_ignores_extension_case() {
        assert_eq!(for_path("src/parser/MAIN.RS"), "\u{e68b}");
        assert_eq!(for_path("web/src/App.tsx"), "\u{e625}");
        assert_eq!(for_path("infra/Dockerfile"), "\u{e650}");
        assert_eq!(for_path("infra/compose.yaml"), "\u{e650}");
        assert_eq!(for_path("infra/config.yaml"), "\u{e8eb}");
        assert_eq!(for_path("src.rs/unknown"), "\u{ea7b}");
    }
}
