//! Setup wizard screen renderers.

pub mod auth;
pub mod complete;
pub mod confirm;
pub mod orgs;
pub mod path;
pub mod provider;
pub mod requirements;

/// Shown under "Saving...": why a save can take a while. A started save
/// waits for the config lock and cannot be cancelled.
pub(crate) const SAVE_WAIT_NOTE: &str =
    "Waits up to 20 s if another git-same process is changing the configuration";

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
