//! Setup command handler.
//!
//! Thin wrapper that launches the interactive setup wizard.

#[cfg(feature = "tui")]
use crate::cli::SetupArgs;
#[cfg(feature = "tui")]
use git_same_core::config::Config;
#[cfg(feature = "tui")]
use git_same_core::errors::Result;
#[cfg(feature = "tui")]
use git_same_core::output::Output;

/// Run the setup wizard. Returns `true` when a workspace was configured.
#[cfg(feature = "tui")]
pub async fn run(_args: &SetupArgs, output: &Output) -> Result<bool> {
    // The wizard registers the workspace in the default config. Create a
    // missing one first, as the TUI does at start, so the save at the end of
    // the wizard does not fail with "Run 'gisa init' first".
    let config_was_created = Config::create_default_if_missing()?;
    let completed = crate::setup::run_setup(config_was_created).await?;
    if completed {
        output.success("Workspace configured successfully");
        output.info("Run 'gisa sync' to sync your repositories");
    } else {
        output.info("Setup cancelled");
    }
    Ok(completed)
}
