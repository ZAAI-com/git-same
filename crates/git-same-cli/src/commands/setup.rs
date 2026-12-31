//! Setup command handler.
//!
//! Thin wrapper that launches the interactive setup wizard.

#[cfg(feature = "tui")]
use crate::cli::SetupArgs;
#[cfg(feature = "tui")]
use git_same_core::config::Config;
#[cfg(feature = "tui")]
use git_same_core::errors::{AppError, Result};
#[cfg(feature = "tui")]
use git_same_core::output::{format_success, Output};
#[cfg(feature = "tui")]
use std::path::Path;

/// Run the setup wizard. Returns `true` when a workspace was configured.
///
/// `--config` is refused before anything is written: the wizard registers the
/// workspace in the default config, so accepting it would change another file
/// than the one the caller named.
#[cfg(feature = "tui")]
pub async fn run(_args: &SetupArgs, config_path: Option<&Path>, output: &Output) -> Result<bool> {
    if config_path.is_some() {
        return Err(AppError::config(
            "'gisa setup' does not support --config: it always registers the workspace in the \
             default configuration. Set GIT_SAME_CONFIG_DIR to use another config directory.",
        ));
    }
    // The wizard registers the workspace in the default config. Create a
    // missing one first, as the TUI does at start, so the save at the end of
    // the wizard does not fail with "Run 'gisa init' first".
    let config_was_created = Config::create_default_if_missing()?;
    let completed = crate::setup::run_setup(config_was_created).await?;
    for line in result_lines(completed) {
        output.summary(&line);
    }
    Ok(completed)
}

/// What `gisa setup` prints once the wizard closed. These are summary lines,
/// shown at the default verbosity: `info` and `success` need `-v`.
#[cfg(feature = "tui")]
fn result_lines(completed: bool) -> Vec<String> {
    if completed {
        vec![
            format_success("Workspace configured successfully"),
            "Run 'gisa sync' to sync your repositories".to_string(),
        ]
    } else {
        vec!["Setup cancelled".to_string()]
    }
}

#[cfg(all(test, feature = "tui"))]
#[path = "setup_tests.rs"]
mod tests;
