# Rune migration

**Recommendation: build a macOS local-review prototype, but keep GPUI as the release baseline.** At [dev pin `1b97903f6cc3bfe1fb316111a554648709b19898`][rune], Rune has the shell, virtual lists, diff rendering and native text input needed for review. The port is a new UI over the existing Rust backend, not a rewrite of Git or agent delivery. Large-file responsiveness, keyboard and VoiceOver review, and signed updates need evidence before replacing GPUI. SSH is separate follow-up work. These findings come from source inspection, not a benchmark of the prototype.

## Baseline and reusable code

| | What it covers |
| --- | --- |
| **GPUI fallback (`gpui/Cargo.toml`)** | Local project picker, rail and recents; per-project preview and pinned tabs; keyboard file tree; watched refresh, triage and file staging; read-only unchanged files and syntax-coloured split/unified diffs with word changes; line composer with Claude Code/Codex routing and session status; theme, font and layout settings; signed macOS updater. See [`workspace.rs`], [`app.rs`], [`settings.rs`] and [`update.rs`]. |
| **Retired Tauri (historical)** | The single-file Pierre diff and React Aria shell, command palette, Groq-assisted commit-all and project icons, OpenCode alongside Claude/Codex, pasted images, and the SSH project picker and transport. These are product history, not GPUI parity requirements or dependencies to restore. The `v*` workflow shipped macOS arm64, even though its bundle config listed other targets. See [the `0009989` tree][legacy], particularly its README and release workflow. |

Use [`crates/core`] directly for repository identity, Git status/diff metadata, on-demand contents, stage/commit/history, tree/watch, attachments and agent operations. [`crates/agent`] runs the same services remotely over the [versioned CBOR protocol][protocol]. Reuse or extract GPUI's plain Rust [`engine.rs`], [`explorer.rs`], [`tabs.rs`], [`triage`] and [Tokio runtime bridge][tokio]; leave GPUI entities, views, styled text and input bindings behind. Split serialization from framework-specific rendering in [`projects.rs`] and [`settings.rs`]; preserve unknown project fields, including remote entries, and keep GPUI and Rune settings compatible or explicitly separate. Syntax capture IDs can carry over, but the [GPUI colour/style mapping][syntax] cannot. Compare composer behaviour before collapsing paths: GPUI's local session picker has routing behaviour beyond a generic status/send button.

## Migration work and acceptance checks

1. **Local review shell.** Use `rune-kit` shell, `Tree`/`FileTree`, tabs and menus where they fit; keep onlydiffs' preview/pin rules, tree ordering, line targets and staging logic in app state. Rune runs view, layout and input on the main thread. Run Git, diff preparation, syntax and agent calls off-thread; wake `poll` when results arrive and discard replies for superseded repo/file generations. Start with open → select → split/unified → stage → watcher refresh, then restore drafts, settings and Claude/Codex status/send flows. Use headless `--snap`, `--tree` and scripted interaction tests for these flows. [Rune view/runtime docs][runtime] · [Rune kit][kit] · [GPUI app][`app.rs`].
2. **Large diffs.** `DiffView` already virtualizes rows and supplies split/unified, wrapping, sticky headers, word/syntax spans, folds and line-range/comment hooks. It is worth testing, but [`FileDiff::between`][model] uses bounded-search [Myers][myers], not GPUI's Histogram plus indent heuristic, and keeps both source texts in `Rc`. A finished `FileDiff` cannot cross a worker channel as-is. Prefer the existing worker-built row model plus Rune `virtual_rows` if kit construction stalls or changes hunk placement unacceptably. Otherwise keep the kit model UI-local and bound conversion, indexing and width measurement; [`set_files`][diff-state] rebuilds indexes, resets folds and selection, and leaves annotations for the app to remap. Keep `FileChange.id` outside Rune's file index or path so staged and unstaged copies never alias; preserve the old side and removed text in composer references. Load only the active file's contents, bound tab caches, and give binary/oversize/error states a visible fallback. Upstream's [ignored 50k-line test][perf] is a starting fixture, not a product result. Compare GPUI and Rune on 50k-line sparse and full rewrites, hundreds of files, long/minified lines, renames and rapid tab/refresh churn. Measure first open, scroll p95/p99 and peak RSS. The [64 MiB worktree read cap][core-diff] and [80 MiB wire frame cap][protocol] are limits, not UI budgets. [Diff view source][diff-view].
3. **Accessibility and editor.** Use `TextInput`/`TextArea` over Rune `TextEdit` for the composer and path field, `CodeView` for read-only source (chunk it for large files), and avoid adding editable diffs. The pin also has `CodeEditor` if actual editing becomes a requirement. Rune exposes AccessKit roles, names and actions and has native IME support; that does not make a custom row or hover-only comment affordance keyboard-operable. Test Tab and arrow navigation, focus restoration, selecting/copying across virtual rows, a keyboard action to reference a line, staged/deleted announcements, send errors, emoji and IME Enter/Escape. Inspect the headless tree, then test the actual macOS bundle in VoiceOver. Treat other desktop platforms as unverified until tested. [Accessibility and key routing][runtime] · [Diff row controls][diff-rows] · [CodeView][code-view] · [CodeEditor][editor].
4. **Remote.** The moved agent is the server, not an SSH client. A future client must supply `Repository::remote` with a `RemoteSender`, correlate requests and replies, route watch events, handle reconnect and stale state, and keep host+root identity and attachments on the repo's machine. Use `0009989` as historical reference for system OpenSSH config/ControlMaster, host-key approval and askpass, agent deployment and version handshake, and real-`sshd` tests. Package and test the agent on macOS and Linux arm64/x86_64 if those targets are retained. Rune dialogs can present connection prompts; they do not supply this transport. [Core repository][repo] · [Agent entry point][agent] · [Historical tree][legacy].
5. **Distribution and updates.** GPUI's `native-v*` macOS arm64 prerelease flow finds an architecture-specific archive, verifies its minisign signature, checks the embedded version, replaces the app bundle and offers restart. Port the service independently of the GPUI status/relaunch UI. `tauri signer sign` in the bundle script is a build-time tool, not a runtime dependency. [`rune-mac`][mac] covers dev relaunch and frame persistence, not release delivery or signature verification. Use a separate experimental bundle ID/feed, or cut over the GPUI feed only after testing a signed upgrade of an installed copy. The old Tauri `v*` client read `latest.json` for signed artifacts; decide how to handle those installs rather than publishing a replacement they cannot consume. Test invalid signatures, failed writes, correct version/arch, and restart from a packaged install. [Native updater][`update.rs`] · [Bundle script][bundle] · [Release workflow][release] · [Historical tree][legacy].

**Build gate.** Rune is pre-release. Pin the framework, kit and all nine workspace patches to the same URL/rev, keep a lockfile and test a clean macOS build in CI with no unused patches. A framework bump is a new test run, especially for diff performance, IME and VoiceOver. [Upstream manifest][manifest] · [Pinning docs][runtime].

[rune]: https://github.com/anomalyco/rune/tree/1b97903f6cc3bfe1fb316111a554648709b19898
[manifest]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/Cargo.toml#L121
[runtime]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune/README.md
[kit]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-kit/README.md
[model]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-kit/src/diff/model.rs#L137
[myers]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-kit/src/diff/myers.rs
[diff-state]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-kit/src/diff/state.rs#L260
[diff-view]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-kit/src/diff/view.rs
[diff-rows]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-kit/src/diff/view/rows.rs
[perf]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-kit/tests/integration/diff.rs#L768
[code-view]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-kit/src/code_editor/source.rs
[editor]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/changelog/unreleased/2026-12-02-code-editor.md
[mac]: https://github.com/anomalyco/rune/blob/1b97903f6cc3bfe1fb316111a554648709b19898/crates/rune-mac/README.md
[legacy]: https://github.com/hosenur/onlydiffs/tree/0009989d1c2b75020fe5374fbf714d29df46fd20
[`crates/core`]: ../../crates/core
[`crates/agent`]: ../../crates/agent
[repo]: ../../crates/core/src/services/repository.rs
[core-diff]: ../../crates/core/src/services/diff.rs
[protocol]: ../../crates/core/src/protocol.rs
[agent]: ../../crates/agent/src/main.rs
[`workspace.rs`]: ./src/workspace.rs
[`app.rs`]: ./src/app.rs
[`projects.rs`]: ./src/projects.rs
[`settings.rs`]: ./src/settings.rs
[`engine.rs`]: ./src/engine.rs
[`explorer.rs`]: ./src/explorer.rs
[`tabs.rs`]: ./src/tabs.rs
[`triage`]: ./src/triage
[tokio]: ./src/runtime.rs
[syntax]: ./src/syntax/theme.rs
[`update.rs`]: ./src/update.rs
[bundle]: ./scripts/bundle.sh
[release]: ../../.github/workflows/release-native.yml
