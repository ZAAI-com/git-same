//! One lock for every write to the configuration.
//!
//! The global `config.toml` and the workspace configs are changed by
//! read-modify-write cycles in three hosts (CLI, TUI, app) and by the monitor
//! lifecycle commands. Two cycles that overlap would drop one of the two
//! changes, so every entry point that writes takes this lock first. The
//! low-level writers (`WorkspaceStore`, `Config::*_at`, `edit::*`) never take
//! it themselves: the lock is not re-entrant, so only the entry point of an
//! operation may hold it.
//!
//! The lock is a file next to the global config, `<config dir>/config.lock`,
//! taken with an exclusive OS file lock (flock, `LockFileEx`). It follows
//! `GIT_SAME_CONFIG_DIR` and covers the global config and every workspace
//! config that a process using that config dir writes. `--config` does not
//! move it: such a process still writes shared workspace configs. Two
//! processes with different config dirs that reach the same workspace are
//! not serialized.
//!
//! On macOS, in the real user's environment, the monitor's control lock is
//! taken first and this lock inside it, so a config write never interleaves
//! with Start, Stop, or an installation either. The controller writes the
//! `[monitor]` preference in the same order. Nothing takes them the other way
//! round.
//!
//! The file is never removed, because locks are per inode.

use super::Config;
use crate::errors::{AppError, MonitorAgentError};
use crate::macos::monitor_agent;
use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Duration;

/// How long a writer waits for another one before it fails as busy.
pub(crate) const CONFIG_LOCK_WAIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(100);

thread_local! {
    /// Set while this thread holds the config lock, so a nested call fails
    /// at once in debug builds instead of waiting for itself.
    static HELD: Cell<bool> = const { Cell::new(false) };
}

/// Runs `write` under the lock shared by every configuration writer.
///
/// A competing writer is waited for a bounded time; after that the call
/// fails with [`AppError::ConfigBusy`] and `write` does not run.
///
/// The lock is not re-entrant: take it at the entry point of an operation,
/// never in a function that another locked operation calls.
pub fn with_config_lock<T>(write: impl FnOnce() -> Result<T, AppError>) -> Result<T, AppError> {
    with_config_lock_waiting(CONFIG_LOCK_WAIT, write)
}

/// [`with_config_lock`] with a chosen wait for the config file lock.
pub(crate) fn with_config_lock_waiting<T>(
    wait: Duration,
    write: impl FnOnce() -> Result<T, AppError>,
) -> Result<T, AppError> {
    let _reentry = ReentryGuard::enter();
    let lock_path = config_lock_path(&Config::default_path()?);
    flatten(monitor_agent::with_preference_lock(|| {
        let _lock = ConfigFileLock::acquire(&lock_path, wait, &std::thread::sleep)?;
        write()
    }))
}

/// The result of a write run under the control lock, as one config error.
fn flatten<T>(locked: Result<Result<T, AppError>, MonitorAgentError>) -> Result<T, AppError> {
    match locked {
        Ok(result) => result,
        // The holder may be a config writer, not a monitor operation.
        Err(MonitorAgentError::Busy) => Err(AppError::ConfigBusy),
        Err(e) => Err(AppError::from(e)),
    }
}

/// The lock file that serializes writes to `config` and the workspaces
/// registered in it: `config.lock` next to `config.toml`.
pub fn config_lock_path(config: &Path) -> PathBuf {
    config.with_extension("lock")
}

/// Held while one writer changes the configuration. Dropping it releases
/// the lock.
#[derive(Debug)]
pub(crate) struct ConfigFileLock {
    /// `None` where the filesystem has no file locks: the write runs unlocked.
    _file: Option<File>,
}

impl ConfigFileLock {
    /// Takes the lock at `path`, waiting up to `wait` for another holder.
    pub(crate) fn acquire(
        path: &Path,
        wait: Duration,
        sleep: &dyn Fn(Duration),
    ) -> Result<Self, AppError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::config(format!(
                    "Failed to create config directory '{}': {}",
                    parent.display(),
                    e
                ))
            })?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|e| {
                AppError::config(format!(
                    "Failed to open the config lock '{}': {}",
                    path.display(),
                    e
                ))
            })?;
        match crate::fsutil::lock_within(&file, wait, POLL, sleep) {
            Ok(true) => Ok(Self { _file: Some(file) }),
            Ok(false) => Err(AppError::ConfigBusy),
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                static WARNED: Once = Once::new();
                WARNED.call_once(|| {
                    tracing::warn!(
                        path = %path.display(),
                        error = %e,
                        "File locks are not supported here; config writes are not serialized"
                    );
                });
                Ok(Self { _file: None })
            }
            Err(e) => Err(AppError::config(format!(
                "Failed to lock the config lock '{}': {}",
                path.display(),
                e
            ))),
        }
    }
}

/// Marks this thread as holding the config lock until dropped.
struct ReentryGuard {
    was_held: bool,
}

impl ReentryGuard {
    fn enter() -> Self {
        let was_held = HELD.with(|held| held.replace(true));
        debug_assert!(
            !was_held,
            "with_config_lock is not re-entrant: this thread already holds the config lock"
        );
        Self { was_held }
    }
}

impl Drop for ReentryGuard {
    fn drop(&mut self) {
        HELD.with(|held| held.set(self.was_held));
    }
}

#[cfg(test)]
#[path = "lock_tests.rs"]
mod tests;
