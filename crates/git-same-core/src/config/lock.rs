//! One lock for every write to the configuration.
//!
//! The global `config.toml` and the workspace configs are changed by
//! read-modify-write cycles in three hosts (CLI, TUI, app) and by the monitor
//! lifecycle commands. Two cycles that overlap would drop one of the two
//! changes, so every entry point that writes takes this lock first.

use crate::errors::AppError;
use crate::macos::monitor_agent;

/// Runs `write` under the lock shared by every configuration writer.
///
/// It is the monitor's control lock, so a config write also never interleaves
/// with Start, Stop, or an installation. A competing writer is waited for a
/// bounded time; after that the call fails as busy and `write` does not run.
///
/// The lock is not re-entrant: take it at the entry point of an operation,
/// never in a function that another locked operation calls.
///
/// Where the managed service does not apply (other platforms, a redirected
/// `HOME` or `GIT_SAME_CONFIG_DIR`) there is no lock and `write` simply runs.
/// Two processes that write the same file at the same instant are not
/// serialized there: a writer that reloads right before it writes
/// (`WorkspaceStore::update`) keeps that window to the write itself, but
/// does not close it.
pub fn with_config_lock<T>(write: impl FnOnce() -> Result<T, AppError>) -> Result<T, AppError> {
    match monitor_agent::with_preference_lock(write) {
        Ok(result) => result,
        Err(e) => Err(AppError::from(e)),
    }
}

#[cfg(test)]
#[path = "lock_tests.rs"]
mod tests;
