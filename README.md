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

It builds with the toolchain pinned in `apps/desktop/rust-toolchain.toml` and opens on your projects. A project is a name and one or more Git folders. Open one to see its staged, unstaged and untracked changes; the review follows the folder as files change. Right-click a file to open its diff in a new pane to the right of the focused pane or below it, one file per pane; drag the dividers to resize. Press ⌘K for the command palette and ⌘, for settings. Pick Vesper (the default), Rosé Pine (main, Moon, or Dawn, each with a no-italics option), or Catppuccin (Latte, Frappé, Macchiato, or Mocha). Unified and split diffs both show every line, including unchanged lines. Set `ONLYDIFFS_REPO_PATH=/path/to/repo` to skip the projects screen.

From the repo root, use `bun run dev:desktop` for a single run. For rebuild and restart on save, install `watchexec` with `brew install watchexec`, then run:

```sh
watchexec --restart --watch apps/desktop/src --watch apps/desktop/assets --watch crates/core/src -- bun run dev:desktop
```

Drag the file sidebar's right edge to resize it. Double-click the edge to reset its width, or use the sidebar button by the app name to hide or show it. Hover a file's icon to see its full path.

## Review and commit

- **Needs review** shows unstaged changes, including tracked deletions. **Accept** stages a file and removes it from this queue. Find it under **Staged** to inspect or unstage it. Edit the file again and only the new unstaged changes return to the queue.
- **Ignore this change** hides an eligible change from the queue without staging it. Ignore applies to that exact revision, not the filename; editing it again brings it back. Deletions stay in review until staged. Groq can suggest changes to ignore but never hides them without confirmation. Use **Ignored files…** in the command palette to bring an ignored change back.
- **Commit staged** commits only what's in the Git index. Choose **Commit all changes…** explicitly to stage and commit everything Git sees, including changes hidden by the review filter.

## Send review notes to a coding agent

Click a line in a diff, write what you want, and press Return. OnlyDiffs looks for Claude Code, Codex, OpenCode and Antigravity working in the project's folders. If more than one is available, pick one in the composer.

Agents running in [Rex](https://www.superlogical.com/rex), [Herdr TUI](https://herdr.dev/tui/), or the [Herdr desktop app](https://herdr.dev/) can receive messages without Claude Channels. Keep the terminal server running and start the agent in the project folder or a subfolder. OnlyDiffs finds local Herdr TUI sessions and herdr-core terminals, including terminals on machines already connected to herdr-core. For a remote project, use a host alias that matches the machine's name or SSH target in Herdr. The desktop app needs the agent to report its status so OnlyDiffs can avoid typing into a dialog or shell.

For Claude Code outside a supported terminal, build and register the OnlyDiffs channel once:

```sh
cargo build --locked --release --manifest-path crates/Cargo.toml -p onlydiffs-agent
claude mcp add --scope user onlydiffs -- "$PWD/crates/target/release/onlydiffs-agent" channel
```

Then start Claude Code in the repository with the channel loaded:

```sh
claude --dangerously-load-development-channels server:onlydiffs
```

When the channel is available, OnlyDiffs prefers it because it acknowledges delivery. Herdr submits the prompt through the terminal; it doesn't confirm that the agent processed it. If Herdr says the agent is blocked, answer it in Herdr before sending.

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

`PROJECT` is a project's ID or a name only one project has. Removing a project or a folder never touches the folders on disk. `sessions` lists agents working in the given folders, or reachable local agents when no folder is given. Use `HOST:PATH` for a remote folder. The output reports the delivery route and, for Herdr, the pane ID or terminal address. `rex-sessions` lists agents running directly in Rex panes; it reads only foreground process metadata and does not start Rex or send input.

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
