//! Headless setup wizard state and services.
//!
//! UI hosts own input mapping and rendering, while this module owns the shared
//! setup state machine plus side-effecting setup services.

pub mod state;

use crate::auth::{get_auth_for_provider, gh_cli};
use crate::cache::invalidate_workspace_cache;
use crate::checks::CheckResult;
use crate::config::{
    with_config_lock, Config, WorkspaceConfig, WorkspaceManager, WorkspaceProvider, WorkspaceStore,
};
use crate::errors::{AppError, Result};
use crate::provider::create_provider;
pub use state::{
    tilde_collapse, AuthStatus, OrgEntry, PathBrowseEntry, PathSuggestion, ProviderChoice,
    SetupOutcome, SetupSave, SetupState, SetupStep,
};

/// Authentication result for setup hosts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupAuthResult {
    /// Token returned by the configured provider auth flow.
    pub token: String,
    /// Authenticated username when it can be detected.
    pub username: Option<String>,
}

/// Marks the requirements step as loading and records the config path.
pub fn maybe_start_requirements_checks(state: &mut SetupState) -> bool {
    if state.step != SetupStep::Requirements || state.checks_triggered {
        return false;
    }

    state.checks_triggered = true;
    state.checks_loading = true;
    state.config_path_display = Config::default_path().ok().map(|p| p.display().to_string());
    true
}

/// Applies completed requirements checks to setup state.
pub fn apply_requirements_check_results(state: &mut SetupState, results: Vec<CheckResult>) {
    state.check_results = results;
    state.checks_loading = false;
}

/// Runs system requirements checks and applies the results.
pub async fn run_requirements_checks(state: &mut SetupState) {
    let results = crate::checks::check_requirements().await;
    apply_requirements_check_results(state, results);
}

/// Authenticates the selected provider and returns token plus username details.
pub async fn authenticate_provider(
    ws_provider: WorkspaceProvider,
) -> std::result::Result<SetupAuthResult, String> {
    let result = tokio::task::spawn_blocking(move || match get_auth_for_provider(&ws_provider) {
        Ok(auth) => {
            let username = auth.username.or_else(|| gh_cli::get_username().ok());
            Ok(SetupAuthResult {
                token: auth.token,
                username,
            })
        }
        Err(e) => Err(e.to_string()),
    })
    .await;

    match result {
        Ok(result) => result,
        Err(e) => Err(format!("Auth task failed: {}", e)),
    }
}

/// Discovers selectable organization entries for setup.
pub async fn discover_org_entries(
    ws_provider: WorkspaceProvider,
    token: String,
) -> std::result::Result<Vec<OrgEntry>, String> {
    match create_provider(&ws_provider, &token) {
        Ok(provider) => match provider.get_organizations().await {
            Ok(orgs) => {
                let mut org_entries: Vec<OrgEntry> = Vec::new();
                for org in &orgs {
                    let repo_count = provider
                        .get_org_repos(&org.login)
                        .await
                        .map(|r| r.len())
                        .unwrap_or(0);
                    org_entries.push(OrgEntry {
                        name: org.login.clone(),
                        repo_count,
                        selected: true,
                    });
                }
                org_entries.sort_by(|a, b| a.name.cmp(&b.name));
                Ok(org_entries)
            }
            Err(e) => Err(e.to_string()),
        },
        Err(e) => Err(e.to_string()),
    }
}

/// Returns the edited workspace with its orgs replaced by the current selection.
///
/// Every other field round-trips unchanged, so `last_synced`, filters, and
/// provider settings survive the edit.
///
/// An empty org list means "every org", including ones joined later. It
/// stays empty while nothing is deselected, so saving without changes never
/// freezes it into today's list.
pub fn workspace_with_selected_orgs(state: &SetupState) -> Result<WorkspaceConfig> {
    let Some(ws) = &state.edit_workspace else {
        return Err(AppError::config("No workspace is being edited"));
    };
    if ws.orgs.is_empty() && state.orgs.iter().all(|org| org.selected) {
        return Ok(ws.clone());
    }
    let orgs = state.selected_orgs();
    if orgs.is_empty() {
        return Err(AppError::config("Select at least one organization"));
    }
    let mut ws = ws.clone();
    ws.orgs = orgs;
    Ok(ws)
}

/// The save that confirming an org edit asks for, or `None` when the
/// selection is the one the picker opened with (in any order): that needs no
/// write and no lock. "Select at least one organization" comes back as an
/// error at once, before anything is asked for. Pure: runs in the key handler.
pub fn prepare_org_save(state: &SetupState) -> Result<Option<SetupSave>> {
    Ok(
        changed_org_selection(state)?.map(|selected| SetupSave::Orgs {
            selected: Box::new(selected),
        }),
    )
}

/// The save that confirming a new workspace asks for. Pure: runs in the key
/// handler, and copies everything the write needs out of the state.
pub fn prepare_workspace_save(state: &SetupState) -> SetupSave {
    SetupSave::Workspace {
        base_path: state.base_path.clone(),
        provider: state.build_workspace_provider(),
        username: state.username.clone().unwrap_or_default(),
        orgs: state.selected_orgs(),
    }
}

/// Runs a save the wizard asked for. Blocking: it waits for the config lock,
/// which another git-same process can hold for seconds, so a host with a
/// screen runs it off its event loop. Takes the lock once; never call it from
/// inside another locked operation.
///
/// An org edit writes only the orgs, onto the workspace as it is on disk
/// now, not onto the snapshot taken when the picker opened: a sync that
/// finished meanwhile has stamped `last_synced`, and the app may have changed
/// filters. It also drops the workspace's discovery cache, which only holds
/// repos found under the old orgs, so a sync that reused it would never
/// clone a newly added org.
pub fn write_setup_save(save: SetupSave) -> Result<()> {
    match save {
        SetupSave::Workspace {
            base_path,
            provider,
            username,
            orgs,
        } => write_new_workspace(&base_path, provider, username, orgs),
        SetupSave::Orgs { selected } => {
            let global_config_path = Config::default_path()?;
            with_config_lock(|| write_org_selection(&selected, &global_config_path))
        }
    }
}

/// [`write_setup_save`] on the blocking pool, for a host that awaits it.
pub async fn run_setup_save(save: SetupSave) -> std::result::Result<(), String> {
    match tokio::task::spawn_blocking(move || write_setup_save(save)).await {
        Ok(result) => result.map_err(|e| e.to_string()),
        Err(e) => Err(format!("Save task failed: {}", e)),
    }
}

/// An org edit's save against a specific global config file, without the
/// config lock.
#[cfg(test)]
fn save_workspace_orgs_at(state: &SetupState, global_config_path: &std::path::Path) -> Result<()> {
    match changed_org_selection(state)? {
        Some(selected) => write_org_selection(&selected, global_config_path),
        None => Ok(()),
    }
}

/// The edited workspace with its new orgs, or `None` when the selection is
/// the one the picker opened with.
fn changed_org_selection(state: &SetupState) -> Result<Option<WorkspaceConfig>> {
    let selected = workspace_with_selected_orgs(state)?;
    let unchanged = state
        .edit_workspace
        .as_ref()
        .is_some_and(|opened| same_orgs(&opened.orgs, &selected.orgs));
    Ok((!unchanged).then_some(selected))
}

/// Writes the orgs of `selected` onto the workspace as it is on disk now.
fn write_org_selection(
    selected: &WorkspaceConfig,
    global_config_path: &std::path::Path,
) -> Result<()> {
    let mut orgs_changed = true;
    if WorkspaceStore::load(&selected.root_path).is_ok() {
        // A write that fails here is the error: saving the snapshot instead
        // would undo what changed on disk since the picker opened.
        WorkspaceStore::update(&selected.root_path, |current| {
            orgs_changed = !same_orgs(&current.orgs, &selected.orgs);
            current.orgs = selected.orgs.clone();
        })?;
    } else {
        // A workspace that no longer loads is written from the snapshot.
        WorkspaceStore::save_with_registry_config_path(selected, global_config_path)?;
    }
    if orgs_changed {
        invalidate_workspace_cache(&selected.root_path);
    }
    Ok(())
}

/// Whether two org lists name the same orgs, in any order.
///
/// The picker lists orgs sorted by name, while a hand-edited config can hold
/// them in any order, so comparing the lists as written would take a
/// reordering for a change.
fn same_orgs(left: &[String], right: &[String]) -> bool {
    let left: std::collections::BTreeSet<&String> = left.iter().collect();
    let right: std::collections::BTreeSet<&String> = right.iter().collect();
    left == right
}

/// Creates the workspace a finished wizard describes: its root, its config,
/// its registry entry, and the folder icon.
fn write_new_workspace(
    base_path: &str,
    provider: WorkspaceProvider,
    username: String,
    orgs: Vec<String>,
) -> Result<()> {
    let expanded = shellexpand::tilde(base_path);
    let root = std::path::Path::new(expanded.as_ref());
    std::fs::create_dir_all(root).map_err(|e| {
        AppError::config(format!(
            "Failed to create workspace directory '{}': {}",
            root.display(),
            e
        ))
    })?;
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());

    let mut ws = WorkspaceConfig::new_from_root(&root);
    ws.provider = provider;
    ws.username = username;
    ws.orgs = orgs;

    with_config_lock(|| WorkspaceManager::save(&ws))?;

    // Paint the Git-Same workspace folder icon onto the root so Finder marks
    // it the way Synology Drive marks its synced folders. Failure is logged
    // but non-fatal: the workspace is already persisted at this point and
    // we don't want a Cocoa-level glitch to abort setup. Opt-out via
    // `[ui] custom_folder_icon = false` in the global config.
    let ui = Config::load().map(|c| c.ui).unwrap_or_default();
    if ui.custom_folder_icon {
        crate::macos::folder_icon::set_or_log(
            &root,
            crate::macos::folder_icon::WORKSPACE_FOLDER_ICNS,
        );
    }

    Ok(())
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
