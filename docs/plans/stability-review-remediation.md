# Stability review remediation

This plan covers all eight review findings on `C/Stability`. Fix the lock and error handling first, then update the desktop and terminal callers. Verify the release version after the public API settles.

## 1. Bound lock waits and preserve retryable errors

- **Finding 8.** Make `lock_within` crate-private. Reject a zero polling interval when the wait budget is positive, cap each sleep at the remaining budget, and keep zero wait as a single attempt. Test these cases with an injected sleep function.
- **Finding 7.** Use `AppError::exit_code()` when default config creation fails during TUI startup. Preserve `ConfigBusy` as a retryable monitor error in the preference-write adapter, including Start and its rollback. Keep Stop's existing guarantee that launchd disable and shutdown are attempted even when the preference write fails. Verify that lock contention reports code 9 and that malformed TOML still gets a configuration error.
- **Finding 4.** Stop `scan --register` on the first lock timeout and return the typed busy error. Keep successful registrations already written and include their count in the command output. Preserve aggregated reporting for ordinary per-workspace failures. Test with multiple unregistered workspaces, including a custom registry, and verify that the command makes no further registration attempts after the timeout. A retry should skip entries that were already saved.

## 2. Honor the config selection and keep the desktop responsive

- **Finding 2.** Reject `setup --config <path>` in the CLI dispatcher before creating a file or opening the wizard. Explain that setup uses the default registry and that `GIT_SAME_CONFIG_DIR` can select another config directory. Test that rejection leaves both the default and supplied files untouched. Verify that ordinary setup still creates a missing default config.
- **Finding 3.** Make the Tauri config-creation and workspace mutation commands async. Move their blocking work to `tauri::async_runtime::spawn_blocking`, following `save_app_config`. Keep the command names and response shapes so the frontend needs no API change. With the config lock held, verify that Create Config and workspace actions keep the window responsive and surface failures through the existing error UI or an explicit error handler.

## 3. Handle quit while a TUI save is in flight

- **Findings 5 and 6.** Count only quit key press events. While a save is running, make every quit request use the same path. Record that the user wants to quit, keep the screen visible, and exit after success. On failure, clear the quit request and leave the wizard open with the error and retry prompt. Remove the “Quit now” hint, since Tokio waits for the running save before returning to the shell.
- Add regression tests for a press followed by a Windows-style release, repeated quit presses, and both save outcomes. Hold a temporary config lock during a TUI smoke test, then release it and verify that the terminal returns after the save completes.

## 4. Choose the release version before tagging

- **Finding 1.** Recommend a 4.0.0 release if removing Chrono remains a requirement. The proposed public API changes include removing the setup save functions, changing `Repo::pushed_at` to `jiff::Timestamp`, and adding `AppError::ConfigBusy` to an exhaustive enum. Cargo can otherwise resolve a consumer's `git-same-core = "3.3"` to an incompatible 3.4.0.
- If 3.4.0 must ship, preserve the 3.3 public surface. Restore the setup entry points as wrappers, keep `Repo::pushed_at` compatible, and represent lock contention without adding a variant to the existing exhaustive enum. Keeping the Chrono type requires revisiting the dependency removal and audit changes.
- Confirm compatibility against the published 3.3.0 API. Once the release path is chosen, align the workspace and CLI dependency versions, Cargo.lock, Tauri and UI manifests, and Finder extension bundle versions. For a major release, document the API migration for downstream Rust callers.

## Verification before release

- Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`, and `cargo test --workspace --all-features --locked -- --test-threads=1`.
- Run the Rust tests on Linux, macOS, and Windows through S1. Recheck the macOS desktop lock wait and the Windows quit behavior on their respective platforms.
- Repeat the parallel core test run separately. The review saw one monitor-controller test fail in parallel and pass in the single-threaded rerun. If it recurs, establish whether it also occurs on the base branch before assigning it to this change.
- Run the release version checks and confirm saved timestamps still round-trip across the previous and candidate versions.
