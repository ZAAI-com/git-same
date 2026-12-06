//! Init command handler.
//!
//! Checks system requirements and writes the global configuration file.

use crate::cli::InitArgs;
use git_same_core::checks::{self, CheckResult};
use git_same_core::config::{with_config_lock, Config};
use git_same_core::errors::{AppError, Result};
use git_same_core::output::Output;

/// Initialize gisa configuration.
pub async fn run(args: &InitArgs, output: &Output) -> Result<()> {
    // Step 1: Run requirement checks
    output.info("Checking requirements...");
    let results = checks::check_requirements().await;
    display_check_results(&results, output);

    let critical_failures: Vec<&CheckResult> =
        results.iter().filter(|r| !r.passed && r.critical).collect();
    if !critical_failures.is_empty() {
        output.warn("Some critical checks failed. You can still create the config, but gisa may not work correctly.");
    }

    // Step 2: Write global config
    let config_path = match args.path.clone() {
        Some(p) => p,
        None => Config::default_path()?,
    };

    let write = || {
        if config_path.exists() && !args.force {
            return Err(AppError::config(format!(
                "Config file already exists at {}. Use --force to overwrite.",
                config_path.display()
            )));
        }
        // In one step, so a host reading the config never sees half of it.
        Config::write_default_to(&config_path)
    };
    // The default config is shared with every other host, so it is checked
    // and written under the config lock. A `--path` file is the caller's own.
    if args.path.is_none() {
        with_config_lock(write)?;
    } else {
        write()?;
    }

    output.success(&format!("Created config at {}", config_path.display()));

    // Step 3: Next steps
    output.info("Run 'git-same setup' to configure a local folder as workspace.");

    Ok(())
}

/// Display check results with pass/fail indicators.
fn display_check_results(results: &[CheckResult], output: &Output) {
    for result in results {
        if result.passed {
            output.success(&format!("  {} — {}", result.name, result.message));
        } else if result.critical {
            output.error(&format!("  {} — {}", result.name, result.message));
            if let Some(ref suggestion) = result.suggestion {
                output.info(&format!("    {}", suggestion));
            }
        } else {
            output.warn(&format!("  {} — {}", result.name, result.message));
            if let Some(ref suggestion) = result.suggestion {
                output.info(&format!("    {}", suggestion));
            }
        }
    }
}

#[cfg(test)]
#[path = "init_tests.rs"]
mod tests;
