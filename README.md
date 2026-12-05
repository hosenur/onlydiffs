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
cargo run --locked
```

It builds with the toolchain pinned in `apps/desktop/rust-toolchain.toml` and opens on your projects. A project is a name and one or more Git folders. Open one to see its staged, unstaged and untracked changes; the review follows the folder as files change. Right-click a file to open its diff in a new pane to the right of the focused pane or below it, one file per pane; drag the dividers to resize. Press ⌘K for the command palette, and ⌘, for settings: the theme (Vesper or one of 41 themes copied from Rex; a new install starts in the theme Rex is set to, if Rex is installed) and the diff layout (unified or split). Set `ONLYDIFFS_REPO_PATH=/path/to/repo` to skip the projects screen.

## Talk to Claude Code

Click a line in a diff, write what you want, and press Return. The message goes to the Claude Code session working in the project, through the onlydiffs channel. Build the channel once and register it:

```sh
cargo build --locked --release --manifest-path crates/Cargo.toml -p onlydiffs-agent
claude mcp add --scope user onlydiffs -- "$PWD/crates/target/release/onlydiffs-agent" channel
```

Then start Claude Code in the repository with the channel loaded:

```sh
claude --dangerously-load-development-channels server:onlydiffs
```

Only sessions working in one of the project's folders count. The toolbar shows whether one can take a message; with more than one, the composer asks which.

## Command line

Scripts and agents use the same binary. Every command prints JSON.

```sh
onlydiffs projects list
onlydiffs projects create NAME FOLDER [FOLDER ...]
onlydiffs projects add-folder PROJECT FOLDER
onlydiffs projects remove-folder PROJECT FOLDER
onlydiffs projects rename PROJECT NEW_NAME
onlydiffs projects remove PROJECT
onlydiffs sessions [FOLDER ...]
onlydiffs rex-sessions
```

`PROJECT` is a project's ID or a name only one project has. Removing a project or a folder never touches the folders on disk. `sessions` lists the Claude Code sessions working in the given folders, or every one it can message when none are given. `rex-sessions` lists Claude Code, Codex and OpenCode running directly in local [Rex](https://www.superlogical.com/rex) panes; it reads only foreground process metadata, and does not start Rex, send input, or look inside tmux or Zellij.

## Develop

Render a built-in scene without opening a window (`review`, `composer` or `projects`), from `apps/desktop`:

```sh
cargo run -- --scene review --snap /tmp/onlydiffs-review.png --tree /tmp/onlydiffs-review.json
```

Run the tests:

```sh
(cd apps/desktop && cargo test --locked)
cargo test --locked --workspace --manifest-path crates/Cargo.toml
```

Pushing a `v*` tag that matches the version in `apps/desktop/Cargo.toml` builds and signs the macOS release as a draft; publishing it updates every installed copy, which checks GitHub at launch and hourly, installs a signed newer build and offers Restart to Update. `onlydiffs check-update` shows what it would find. Codex sending and staging are still to come; see [the migration notes](apps/desktop/RUNE-MIGRATION.md).

## Run the website

```sh
bun install
bun run dev:web
```
