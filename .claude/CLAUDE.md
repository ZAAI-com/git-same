# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

**Author:** Manuel from Eggenfelden.

## Build & Test Commands

```bash
cargo build --workspace                                # Debug build
cargo build --release --workspace                      # Optimized release (LTO, stripped)
cargo test --workspace                                 # Run all tests
cargo test -p git-same-core                            # Tests for the engine crate only
cargo test -p git-same                                 # Tests for the CLI crate only
cargo test --workspace <test_name>                     # Run a single test by name
cargo test -p git-same --test integration_test         # Run only integration tests
cargo fmt --all -- --check                             # Check formatting
cargo clippy --workspace --all-targets --all-features -- -D warnings   # Lint
corepack prepare "$(node -p "require('./crates/git-same-app/ui/package.json').packageManager.split('+')[0]")" --activate   # Once: make the pinned pnpm the default so --dir works from the repo root
pnpm --dir crates/git-same-app/ui install              # Install Tauri UI dependencies
cargo tauri dev --manifest-path crates/git-same-app/Cargo.toml          # Run macOS app in development
pnpm --dir crates/git-same-app/ui check                # Type-check the Svelte/Vite UI
```

Logging is controlled via `GISA_LOG` env var (e.g., `GISA_LOG=debug cargo run -p git-same -- sync`).

## Architecture

Git-Same is a Rust CLI + TUI + macOS Tauri app that discovers GitHub org/repo structures and mirrors them locally with parallel cloning and syncing.

**Workspace layout:** the project is a Cargo workspace with three member crates:

- `git-same-core` (`crates/git-same-core/`): the engine library. No UI dependencies (no clap, ratatui, crossterm). Holds discovery, clone/sync, IPC, status scanning, and shared types.
- `git-same` (lives at `crates/git-same-cli/` on disk; the directory name and package name intentionally diverge so `cargo install git-same` keeps working as it has since pre-3.x): the CLI binary + TUI. Depends on `git-same-core`. Owns clap parsing, the TUI screens, the setup wizard, and command handlers. The produced binary is named `git-same` (per `[[bin]]` name) so installer aliases (`gisa`, `gitsa`, `gitsame`) and `target/release/git-same` are unchanged from the pre-split layout.
- `git-same-app` (`crates/git-same-app/`): the Tauri 2 desktop app. The Rust side owns app commands, LaunchAgent helpers, workspace CRUD, sync orchestration, and the status stream. The UI lives in `crates/git-same-app/ui/` and uses Svelte + TypeScript + Vite.

**Binary aliases:** `git-same`, `gitsame`, `gitsa`, `gisa`: all resolve to the binary built from `crates/git-same-cli/src/main.rs`.

**Dual mode:** Running with a subcommand (`gisa sync`) uses the CLI path. Running without a subcommand (`gisa`) launches the interactive TUI.

**macOS host strategy:** The Tauri host (`crates/git-same-app/`, Svelte + TypeScript + Vite) is the sole macOS GUI. It is built and notarized in S2 and ships via the cask. The earlier SwiftUI host (`macos/GitSameSwiftApp/`) was removed in Phase C (commit `7fd2ae0`) once the Tauri scaffold took over; do not resurrect it without explicit approval. The only remaining macOS Swift target is the FinderSync badge extension at `macos/GitSameBadges/`.

**CLI flow:** CLI parsing (`crates/git-same-cli/src/cli.rs`) → `main.rs` routes to command handler → handler orchestrates engine modules from `git-same-core`.

**Commands:** `init`, `setup`, `sync`, `status`, `scan`, `workspace {list,default}`, `reset`, `monitor` (alias: `daemon`), `refresh`.

**Why `monitor` is a CLI subcommand and not solely a Tauri-host responsibility:** the LaunchAgent invokes the managed program as `<program> monitor --foreground --managed`, the cask installs it through the hidden `--install-agent` / `--remove-agent` modes, non-cask installs (`cargo install`, the homebrew formula) ship only the binary, `--status` / `--start` / `--stop` / `--uninstall` are the supported control surface, and a future Linux file-manager extension would talk to the same `gisa monitor` over the same Unix socket. The CLI handler is a thin shim; the loop itself lives in `git-same-core::monitor`, and `monitor::Options::from_config` / `monitor::default_shutdown_signal` are shared with the app.

**Why an app-owned LaunchAgent execs `Git-Same.app/Contents/MacOS/git-same-app` and not the helper copy:** macOS TCC attributes a launchd-spawned process to its bundle only when the executable is the bundle's `CFBundleExecutable`. A copy of `Contents/Helpers/git-same` under `~/Library/Application Support` is a separate, path-based TCC identity, so a Full Disk Access grant for "Git-Same" never reaches a monitor started through it. `monitor_agent::source` therefore classifies an app-bundle caller as an **in-place** install: nothing is copied, and the rendered plist names the bundle executable. `crates/git-same-app/src/monitor_mode.rs` runs the same core loop headlessly (no Tauri, no window, no Dock icon) when argv[1] is `monitor`. CLI owners (cargo, the formula) keep the copy-into-managed-root install and its path-based identity. The expected program is derived from `owner_kind`, not persisted, so an agent installed by an older build is re-rendered onto the bundle executable the next time the app runs its startup recovery.


### Engine modules (`crates/git-same-core/src/`)

- **`auth/`**: `gh_cli.rs` obtains GitHub API tokens via `gh auth token`. `ssh.rs` exposes low-level SSH probing primitives (`SshProbeResult`, `parse_ssh_probe_output`) used by clone-time diagnostics
- **`workflows/`**: Cross-cutting orchestration: `sync_workspace` (discover + clone + fetch/pull) and `status_scan` (walk local repos, collect git status)
- **`monitor/`**: Long-running monitor loop (periodic scan + Unix-socket server) used by `gisa monitor` and reusable by host apps like the Tauri GUI. `runtime_guard.rs` is the cross-platform single-instance lock plus identity record (a status-file PID alone is never trusted); `live_config.rs` reloads config on `REFRESH_ALL` and on file change, so a healthy monitor is never restarted to pick up a new workspace. Every scan after the initial one runs in a single `spawn_blocking` job slot, so the select loop keeps answering clients and signals; results come back to the loop, the only writer of `status.json`, and shutdown sets a cancel flag that stops a running scan before its next repo. Socket `REFRESH`/`REFRESH_ALL` answer "OK" once queued (`ScanRequest`), the watcher drops git-internal churn inside `.git` (`is_badge_relevant`), file changes rescan workspace repos but an ambient repo only once a `REFRESH <path>` upgraded it (`wanted_rescans`), and the safety-net full scan waits at least 4x the last pass. `ShellGit` runs every git command with `GIT_OPTIONAL_LOCKS=0`, because a monitor `git status` that takes `.git/index.lock` would re-trigger its own watcher
- **`macos/monitor_agent/`**: The one lifecycle controller for the managed background monitor (inspect, ensure, start, stop, restart, uninstall, cask install/remove), shared by the cask installer, the CLI, and the Tauri app. Separate helper in `~/Library/Application Support/com.zaai.git-same/monitor/`, transactional replacement with rollback, owner-aware source selection, persistent Stop (`monitor.autostart` + launchd disable). All side effects go through the `System` trait; `UserContext::resolve` refuses redirected environments so tests cannot reach launchd. Compiles everywhere, only resolves on macOS
- **`config/`**: TOML config parser. Default: `~/.config/git-same/config.toml`. Top-level keys: `workspaces`, `default_workspace`, plus `[clone]` and `[filters]` sections. A host that holds a workspace config it loaded earlier (a sync stamping `last_synced`) changes the file through `WorkspaceStore::update` / `WorkspaceManager::stamp_last_synced`, never by saving its old copy, and every entry point that writes config takes `with_config_lock`, never a low-level writer (`WorkspaceStore`, `Config::*_at`, `edit::*`): it is not re-entrant (a nested call trips a debug assertion) and it can wait for seconds, so no TUI key handler takes it: the TUI stamps `last_synced`, sets the default workspace, and runs the wizard's and the org picker's saves on `spawn_blocking` (the wizard asks with `SetupState::request_save`, a numbered request whose answer `apply_save_result` takes; while it runs the wizard ignores its keys, because a started write cannot be cancelled, and `gisa setup` runs it on its synthetic Null key). The lock is an OS file lock on `<config dir>/config.lock`, so it works on every platform and follows `GIT_SAME_CONFIG_DIR`; on macOS in the real environment the monitor's control lock is taken first and the file lock inside it, the same order in which the Controller writes `[monitor] autostart`. Hosts create a missing default config through `Config::create_default_if_missing` (checked again under the lock, written atomically); `gisa scan --register --config <path>` and `gisa reset` take the lock too, and only `gisa init --path <file>` writes the caller's own file without it. The lock file is never deleted, so `gisa reset` leaves it behind
- **`discovery.rs`**: `DiscoveryOrchestrator` coordinates repo discovery via providers, applies filters, builds `ActionPlan` (what to clone vs sync)
- **`operations/clone.rs`**: `CloneManager` handles concurrent cloning (configurable 1–32, default 4)
- **`operations/sync.rs`**: `SyncManager` handles fetch/pull with concurrency. Detects repos with uncommitted changes and optionally skips them
- **`provider/`**: Trait-based provider abstraction (`Provider` trait in `traits.rs`). GitHub implementation in `github/client.rs` with pagination. Mock provider in `mock.rs` for testing
- **`git/`**: `GitOperations` trait (`traits.rs`) with `ShellGit` implementation (`shell.rs`) that shells out to `git` commands. On macOS, when `git` on `PATH` is Apple's `/usr/bin/git` launcher, `ShellGit` runs the real binary from `xcrun --find git` (resolved once; plain `git` is used instead when `DEVELOPER_DIR` is set, `xcrun` fails or times out, or the resolved path is not a file, and again later if that binary vanishes); `ShellGit::background()` (the monitor) also sets `GIT_TRACE2_EVENT=0`. `list_ignored_files` (the Blue badge's important-ignored-files check) lists with `--directory`, then looks inside collapsed folders in one or more batched calls, skipping `finder.exclude_dirs` dependency folders such as `node_modules`
- **`cache/`**: `discovery.rs` provides `DiscoveryCache` (TTL-based validity, persisted at `<workspace-root>/.git-same/cache.json`). The cache records the `DiscoveryInputs` it was discovered with (provider, orgs, fork/archived filters, exclusions), and `CacheManager::load_for` ignores a cache from other inputs, so a config edited by hand or by another process rediscovers on the next sync; `sync_history.rs` records sync runs at `<workspace-root>/.git-same/sync-history.json`
- **`domain/`**: Domain primitives, currently `repo_path_template.rs` for resolving `{org}/{repo}` style structures
- **`infra/storage/`**: Storage abstractions for workspace-local persistence
- **`ipc/`**: Monitor ↔ Finder-extension interface (`status_file.rs`, `unix_socket.rs`)
- **`api/`**: Higher-level service helpers built on top of git/provider/config (e.g. `RepoScanService`)
- **`errors/`**: Custom error hierarchy: `AppError`, `GitError`, `ProviderError` with `suggested_action()` methods
- **`output/`**: `printer.rs` for verbosity-aware text output; `progress/` holds the `indicatif` progress bars (`CloneProgressBar`, `SyncProgressBar`, `DiscoveryProgressBar`)
- **`types/`**: Core data types: `Repo`, `Org`, `ActionPlan`, `OpResult`, `OpSummary`, plus `RepoEntry`/`SyncHistoryEntry` (lifted out of the TUI in B0.1)
- **`checks.rs`**: System/runtime checks (presence of `git`, `gh`, auth status, SSH access via `check_ssh_github_access`)

### CLI / TUI modules (`crates/git-same-cli/src/`)

- **`app/`**: Top-level entry points: `app/cli/` runs the CLI subcommand path, `app/tui/` boots the interactive TUI. `main.rs` dispatches to one or the other based on whether a subcommand was given
- **`commands/`**: Per-subcommand handlers (`init`, `setup`, `sync_cmd`, `status`, `scan`, `reset`, `workspace`, `monitor`, `refresh`) plus shared `support/` helpers
- **`setup/`**: Setup wizard state machine + ratatui rendering, shared between the CLI `setup` command and the TUI workspace-setup screen (gated by the `tui` feature)
- **`tui/`**: Ratatui-based TUI (gated by the `tui` feature)
- **`cli.rs`**: clap derive types
- **`banner.rs`**: CLI banner rendering
- **`bin/gen_completions.rs`, `bin/gen_manpage.rs`**: Release-only helpers gated by the `release-tools` feature

### TUI module (`crates/git-same-cli/src/tui/`, feature-gated behind `tui`)

Elm architecture: `app.rs` = Model, `screens/` = View, `handler.rs` = Update.

- **`app.rs`**: `App` struct holds all TUI state. `Screen` enum: `WorkspaceSetup`, `Workspaces`, `Dashboard`, `Sync`, `Settings`
- **`handler.rs`**: Keyboard input handlers per screen + `handle_backend_message` for async results
- **`backend.rs`**: Spawns Tokio tasks for async operations (sync, status scan), sends `BackendMessage` variants via unbounded channels
- **`event.rs`**: `AppEvent` (terminal input, backend messages, ticks) and `BackendMessage` enum
- **`screens/`**: Stateless render functions per screen (dashboard, workspace, settings, etc.)
- **`widgets/`**: Shared widgets (status bar, spinner)

### macOS app module (`crates/git-same-app/`)

- **`src/commands.rs`**: Tauri command handlers for app config (settings save is a `toml_edit` merge under the control lock), workspace CRUD, requirement checks, monitor start/stop/restart/status (thin adapters over `git_same_core::macos::monitor_agent`), workspace structure reads, sync runs, and macOS URL opening.
- **`src/status_stream.rs`**: Watches the monitor's IPC directory by filename: `status.json` emits `status-updated`; it and the runtime identity record trigger a debounced inspect that emits `monitor-agent-updated`.
- **`ui/src/routes/`**: App screens for dashboard, workspaces, settings, requirements, Finder badges, and badge browser.
- **`ui/src/stores/status.ts`**: Frontend status store that performs the initial refresh and subscribes to push updates.
- **`ui/src/stores/monitor.ts`** + **`ui/src/lib/monitorPresentation.ts`**: Monitor service state (separate from badge-data freshness), subscribe-then-fetch, and the pure state-to-UI mapping covered by vitest (`pnpm --dir crates/git-same-app/ui test`).

### Key patterns

- **Trait-based abstractions:** `GitOperations`, `Provider`, progress traits: enables mocking in tests
- **Concurrency:** Tokio tasks with `Arc<dyn Trait>` for sharing progress reporters across tasks
- **Error handling:** `thiserror` for typed errors + `anyhow` for propagation. Custom `Result` type alias in `errors/`
- **Channel-based TUI updates:** Backend operations send `BackendMessage` through `mpsc::UnboundedSender<AppEvent>`, processed by the TUI event loop. A key handler never awaits `gh` or the network: it records the request (`App::org_edit_auth`, `AuthStatus::Checking`, `org_loading`), a spawn runs it, and the answer comes back as a message that is dropped if the request is no longer wanted
- **Arrow-only navigation:** All directional movement uses arrow keys only (`←` `↑` `↓` `→`). No vim-style `j`/`k`/`h`/`l` letter navigation. Display hints use `[←] [↑] [↓] [→] Move`.

## FinderSync extension gotchas (macOS)

Three non-obvious traps in `macos/GitSameBadges/`. Each one silently breaks badges with no error log: the extension self-check still shows green.

1. **Boot-volume alias paths.** macOS auto-creates `/Volumes/<boot-volume-name>` as a symlink to `/`. Finder presents home-folder URLs with that prefix (`/Volumes/Manuel-SSD-4TB/Users/m/...`) and gates `requestBadgeIdentifier` on the URL matching an entry in `directoryURLs`. `Principal.updateMonitoredDirectories()` must register both the canonical and the alias-prefixed form of every watched root, otherwise the callback fires for nothing.

2. **macOS 26.4 sandbox rendering regression.** Both `NSImage.lockFocus()` and `NSImage(size:flipped:drawingHandler:)` produce empty/invalid pixel data when called inside a sandboxed FinderSync extension on 26.4. Symptom: Finder reserves the badge slot (folder icons shift) but no glyph renders. Workaround: build badges from SF Symbols (`NSImage(systemSymbolName:)` with palette `SymbolConfiguration`). SF Symbols are pre-rendered by macOS, no per-process drawing context required. Apple's own `r.circle.fill`/`o.circle.fill`/`u.circle.fill` are what `BadgeManager.symbolBadge` uses.

3. **Google Drive's FinderSync poisons the badge-rendering pipeline.** When `com.google.drivefs.finderhelper.findersync` is enabled, peer FinderSync extensions render no badge image even after Finder calls `setBadgeIdentifier`. Confirmed in this environment: badges only began appearing after the user disabled Google Drive in System Settings → Login Items & Extensions. Other peers (Keka, Synology, Dropbox) coexist fine. There is no code fix; document the workaround and surface it in the in-app self-check if you can.

4. **Full Disk Access is per executable, and the extension is not the process that needs it.** The appex does zero I/O outside its app-group container and has never triggered a TCC prompt. The monitor is what walks workspace roots, reads `/Volumes`, watches FSEvents, and writes `Icon\r`, so it is the process that needs FDA. `git-same-core::macos::full_disk_access::probe()` (opens the user TCC.db; success proves the grant, EPERM means denied, never prompts) is stamped into `status.json` as `full_disk_access` by the monitor and read by the app, whose `enable_finder_extension` command refuses to set the pluginkit election until the gate passes. macOS applies a new grant on process start: the app must be relaunched and the monitor restarted (the app does the latter automatically).

`scan_roots` and `show_ambient`: defaults are `["~"]` / `false`. Never re-enable `show_ambient = true` with `~` in `scan_roots`: Finder refuses to call `requestBadgeIdentifier` on extensions whose `directoryURLs` contain the home folder (separate issue from the four above).

## Workspace folder branding (macOS)

The host paints a custom icon onto every workspace root via `NSWorkspace.setIcon` (wrapped in `crates/git-same-core/src/macos/folder_icon.rs`) so Finder shows it in the sidebar, column, list, icon, and Get Info views. A FinderSync extension can never replicate this; it only exposes corner badges. The icon is `crates/git-same-core/assets/workspace-folder.icns`, embedded via `include_bytes!` and regenerable via `bash toolkit/icons/build-workspace-folder-icns.sh`.

Lifecycle: painted by `core::setup::write_setup_save` (the setup wizard's save) and `app::commands::save_workspace`, reapplied by the monitor (`monitor::run::reapply_workspace_folder_icons`) on every full scan if the `Icon\r` is missing, and stripped by `cli::commands::reset` and `app::commands::delete_workspace`. Opt out globally with `[ui] custom_folder_icon = false`.

**Finder Sidebar snapshot caveat.** `LSSharedFileList` captures a per-item icon bitmap into `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.FavoriteItems.sfl3` at the moment the user drags a folder into Favorites. That snapshot is frozen: repainting the folder's `Icon\r` does **not** update the sidebar. The only refresh path is manual: right-click the stale sidebar item → Remove from Sidebar, then drag the folder back from a Finder window into Favorites. Don't waste time looking for a programmatic refresh API; the framework doesn't expose one, and the recommended workaround used by Synology / Dropbox is the same drag-and-drop.

## Formatting

`rustfmt.toml`: `max_width = 100`, `tab_spaces = 4`, edition 2021.

## Testing

**Convention:** Colocated test files using `#[path]` attribute. Every source file `foo.rs` has a companion `foo_tests.rs` in the same directory.

In the source file:
```rust
#[cfg(test)]
#[path = "foo_tests.rs"]
mod tests;
```

The test file contains `use super::*;` and all `#[test]` / `#[tokio::test]` functions.

**Do not** write inline `#[cfg(test)] mod tests { ... }` blocks; always use separate `_tests.rs` files.

**Integration tests** live in `crates/git-same-cli/tests/integration_test.rs`. They spawn the binary via `env!("CARGO_BIN_EXE_git-same")` (compile-time path), so they always run against the freshly built CLI binary at the workspace `target/`.

**Cross-crate test helpers:** `Repo::test()` in `git-same-core` is gated on `cfg(any(test, feature = "test-utils"))`. The CLI crate enables the `test-utils` feature in its `[dev-dependencies]` so its tests can call the helper without exposing it in production builds.

## CI/CD Workflows

All workflows are `workflow_dispatch` (manual trigger) in `.github/workflows/`:

| Workflow | Purpose | Trigger |
|----------|---------|---------|
| `S1-Test-CI.yml` | fmt, clippy, test, build dry-run, coverage, audit | Manual dispatch |
| `S2-Release-GitHub.yml` | Full CI + cross-compile 4 targets (per `toolkit/packaging/targets.txt`) + build/notarize the macOS app DMGs (aarch64, x86_64) + GitHub Release (all assets attached atomically) | Manual dispatch (select tag) |
| `S3-Publish-Homebrew.yml` | Download CLI tarballs + app DMGs and render `git-same-cli` formula + `git-same` cask templates into `zaai-com/homebrew-tap` | Manual dispatch (select tag) |
| `S4-Publish-Crates.yml` | Two-stage publish to crates.io: `git-same-core` → poll until indexed → `git-same` | Manual dispatch (select tag) |

S2 runs all S1 jobs (test, coverage, audit) as gates before building release artifacts.

## Specs & Docs

End-user docs in `docs/README.md`. Contributor/build-from-source docs in `docs/DEVELOPMENT.md`. Sync-screen design notes in `docs/Sync-Screen.md`. In-flight design plans live under `docs/plans/`.
