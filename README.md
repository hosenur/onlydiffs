<p align="center">
  <img src="apps/desktop/assets/platypus.png" alt="" width="128" height="128">
</p>

# onlydiffs

See what your agent changed. Talk it through.

| Path | What lives there |
| --- | --- |
| `apps/desktop` | The desktop app, built with [Rune](https://github.com/anomalyco/rune). |
| `crates/core` | Rust services for Git, repository files, watching, history, and agent channels. No UI dependency. |
| `crates/agent` | Remote repository protocol and the Claude Code channel, packaged as a standalone Rust binary. |
| `apps/web` | Next.js docs and blog. |
| `packages/ui` | UI components used by the website. |

## Run the desktop app

```sh
cd apps/desktop
ONLYDIFFS_REPO_PATH=/path/to/repo cargo run
```

It uses the toolchain pinned in `apps/desktop/rust-toolchain.toml`. Without `ONLYDIFFS_REPO_PATH` it opens on your projects. A project is a name and one or more Git folders; the review lists staged, unstaged and untracked changes, shows unified or split diffs, and follows the folder as files change.

Scripts and agents manage projects with JSON commands:

```sh
onlydiffs projects list
onlydiffs projects create NAME FOLDER [FOLDER ...]
onlydiffs projects add-folder PROJECT FOLDER
onlydiffs projects remove-folder PROJECT FOLDER
onlydiffs projects rename PROJECT NEW_NAME
onlydiffs projects remove PROJECT
```

To render the built-in review fixture without opening a window, run this from `apps/desktop`:

```sh
cargo run -- --scene review --snap /tmp/onlydiffs-review.png --tree /tmp/onlydiffs-review.json
```

`onlydiffs rex-sessions` lists Claude Code, Codex and OpenCode processes running directly in local [Rex](https://www.superlogical.com/rex) panes, with the session and pane IDs to reach them. It reads foreground process metadata only: it does not start Rex, send terminal input, or look inside tmux or Zellij.

Test the repository services from the repo root:

```sh
cargo test --locked --workspace --manifest-path crates/Cargo.toml
```

`native-v*` tags build and sign the macOS release. The desktop app does not yet have the agent composer, settings or self-update; see [the migration notes](apps/desktop/RUNE-MIGRATION.md).

## Run the website

```sh
bun install
bun run dev:web
```
