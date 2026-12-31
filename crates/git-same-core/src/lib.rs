//! # git-same-core
//!
//! Engine for git-same: discovery, clone/sync orchestration, IPC, status.
//! See the `git-same` (CLI) crate for the user-facing binary.
//!
//! This is the internal engine of `git-same`, published so that `git-same`
//! itself can be installed from crates.io. Its Rust API is not stable: a minor
//! release may change or remove public items. Depend on it with an exact
//! version, for example `git-same-core = "=3.4.0"`.

pub mod api;
pub mod auth;
pub mod cache;
pub mod checks;
pub mod config;
/// Public discovery planning APIs.
///
/// This module is part of the crate's public surface and is re-exported by
/// [`prelude`]. Prefer the higher-level [`workflows`] and [`api`] modules for
/// end-user flows unless callers need to build an action plan directly.
pub mod discovery;
pub mod domain;
pub mod errors;
pub mod fsutil;
pub mod git;
#[deprecated(
    since = "3.2.0",
    note = "use the cache, config, git, and provider modules directly; infra is a legacy facade"
)]
pub mod infra;
pub mod ipc;
pub mod macos;
pub mod monitor;
pub mod operations;
pub mod output;
pub mod progress;
pub mod provider;
pub mod setup;
pub mod timestamp;
pub mod types;
pub mod workflows;

/// Shared helpers for this crate's unit tests.
#[cfg(test)]
pub(crate) mod test_support {
    /// Serializes tests that read or write process-wide environment variables
    /// or the working directory.
    ///
    /// `HOME`, `XDG_CONFIG_HOME` and `GIT_SAME_CONFIG_DIR` are process state, so
    /// a test that swaps them races every test that resolves a config or IPC
    /// path. Both sides must take this lock: a per-file lock only disciplines
    /// the writers and still lets readers in other modules observe a temp home
    /// mid-flight. The same holds for `std::env::set_current_dir`: a test that
    /// changes the working directory takes this lock too, never one of its own.
    /// Poisoning is ignored so one failing test does not cascade.
    pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Acquire [`ENV_LOCK`], ignoring poisoning from an unrelated failure.
    pub(crate) fn lock_env() -> std::sync::MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Points `GIT_SAME_CONFIG_DIR` at a folder until dropped, holding
    /// [`ENV_LOCK`] for that time. A redirected config also keeps a test away
    /// from the real user's control lock.
    pub(crate) struct RedirectedConfigDir {
        original: Option<std::ffi::OsString>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl RedirectedConfigDir {
        pub(crate) fn to(dir: &std::path::Path) -> Self {
            let lock = lock_env();
            let original = std::env::var_os("GIT_SAME_CONFIG_DIR");
            std::env::set_var("GIT_SAME_CONFIG_DIR", dir);
            Self {
                original,
                _lock: lock,
            }
        }
    }

    impl Drop for RedirectedConfigDir {
        fn drop(&mut self) {
            match self.original.take() {
                Some(value) => std::env::set_var("GIT_SAME_CONFIG_DIR", value),
                None => std::env::remove_var("GIT_SAME_CONFIG_DIR"),
            }
        }
    }
}

/// Re-export commonly used types for convenience.
pub mod prelude {
    pub use crate::auth::{get_auth, get_auth_for_provider, AuthResult};
    pub use crate::cache::{
        CacheManager, DiscoveryCache, DiscoveryInputs, SyncHistoryManager, CACHE_VERSION,
    };
    pub use crate::config::{
        Config, ConfigCloneOptions, FilterOptions, SyncMode as ConfigSyncMode, WorkspaceConfig,
        WorkspaceProvider,
    };
    pub use crate::discovery::DiscoveryOrchestrator;
    pub use crate::domain::RepoPathTemplate;
    pub use crate::errors::{AppError, GitError, ProviderError, Result};
    pub use crate::git::{
        CloneOptions, FetchResult, GitOperations, PullResult, RepoStatus, ShellGit,
    };
    pub use crate::operations::clone::{
        CloneManager, CloneManagerOptions, CloneProgress, CloneResult,
    };
    pub use crate::operations::sync::{
        LocalRepo, SyncManager, SyncManagerOptions, SyncMode, SyncResult,
    };
    pub use crate::output::{
        CloneProgressBar, DiscoveryProgressBar, Output, SyncProgressBar, Verbosity,
    };
    pub use crate::progress::{ProgressEvent, ProgressReporter};
    pub use crate::provider::{
        create_provider, Credentials, DiscoveryOptions, DiscoveryProgress, NoProgress, Provider,
        RateLimitInfo,
    };
    pub use crate::setup::{
        apply_requirements_check_results, authenticate_provider, discover_org_entries,
        maybe_start_requirements_checks, run_requirements_checks, write_setup_save, AuthStatus,
        OrgEntry, PathBrowseEntry, PathSuggestion, ProviderChoice, SetupAuthResult, SetupOutcome,
        SetupSave, SetupState, SetupStep,
    };
    pub use crate::types::{
        ActionPlan, OpResult, OpSummary, Org, OwnedRepo, ProviderKind, Repo, RepoEntry,
        SyncHistoryEntry,
    };
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
