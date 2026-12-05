<p align="center">
  <img src="apps/desktop/assets/platypus.png" alt="" width="128" height="128">
</p>

# onlydiffs

See what your agent changed. Talk it through.

| Path | What lives there |
| --- | --- |
| `apps/desktop` | Native Rune desktop app. The GPUI fallback is still available through `gpui/Cargo.toml`. |
| `crates/core` | Rust services for Git, repository files, watching, history, and agent channels. No UI dependency. |
| `crates/agent` | Remote repository protocol and the Claude Code channel, packaged as a standalone Rust binary. |
| `apps/web` | Next.js docs and blog. |
| `packages/ui` | UI components used by the website. |

## Run the desktop app

```sh
cd apps/desktop
ONLYDIFFS_REPO_PATH=/path/to/repo cargo run
```

Rune uses the toolchain pinned in `apps/desktop/rust-toolchain.toml`. You can also open a checkout by entering its path in the window. The prototype lists staged, unstaged, and untracked changes and shows text diffs in unified or split view.

To render the built-in review fixture without opening a window, run this from `apps/desktop`:

```sh
cargo run -- --scene review --snap /tmp/onlydiffs-review.png --tree /tmp/onlydiffs-review.json
```

From the repo root, you can still run the GPUI app or test the repository services:

```sh
cargo +stable run --locked --manifest-path apps/desktop/gpui/Cargo.toml -- /path/to/repo
cargo test --locked --workspace --manifest-path crates/Cargo.toml
```

GPUI still owns the signed `native-v*` macOS releases. Rune does not yet include the agent composer, settings, or updates. See [Rune migration notes](apps/desktop/RUNE-MIGRATION.md).

## Run the website

```sh
bun install
bun run dev:web
```
