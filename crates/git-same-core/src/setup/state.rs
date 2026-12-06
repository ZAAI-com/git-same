//! Setup wizard state (the "Model" in Elm architecture).

use crate::config::{WorkspaceConfig, WorkspaceProvider};
use crate::types::ProviderKind;
use std::sync::atomic::{AtomicU64, Ordering};

/// Source of [`SetupState::auth_request`] and [`SetupState::save_request`]
/// numbers. One counter for the whole process, not one per wizard: a wizard
/// that is closed and opened again is a new `SetupState`, and an answer left
/// over from the old one must not match the first request of the new one.
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

/// Which step of the wizard is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupStep {
    /// Step 1: System requirements check.
    Requirements,
    /// Step 2: Select a provider.
    SelectProvider,
    /// Step 3: Authenticate and detect username.
    Authenticate,
    /// Step 4: Discover and select organizations.
    SelectOrgs,
    /// Step 5: Enter the base path.
    SelectPath,
    /// Step 6: Review and save.
    Confirm,
    /// Success / completion screen.
    Complete,
}

/// An organization entry in the org selector.
#[derive(Debug, Clone)]
pub struct OrgEntry {
    pub name: String,
    pub repo_count: usize,
    pub selected: bool,
}

/// A write the wizard asked for, copied out of the state when the user
/// confirmed, so it can run on another thread. It holds no token.
#[derive(Debug, Clone)]
pub enum SetupSave {
    /// Create the workspace the wizard describes.
    Workspace {
        base_path: String,
        provider: WorkspaceProvider,
        username: String,
        orgs: Vec<String>,
    },
    /// Write a changed org selection onto the edited workspace.
    Orgs { selected: Box<WorkspaceConfig> },
}

/// The outcome of the setup wizard.
#[derive(Debug, Clone)]
pub enum SetupOutcome {
    /// User completed the wizard.
    Completed,
    /// User cancelled.
    Cancelled,
}

/// Represents one of the provider choices shown in step 2.
#[derive(Debug, Clone)]
pub struct ProviderChoice {
    pub kind: ProviderKind,
    pub label: String,
    pub available: bool,
}

/// A suggested directory path for the path selector.
#[derive(Debug, Clone)]
pub struct PathSuggestion {
    pub path: String,
    pub label: String,
}

/// A selectable directory entry in the inline path navigator.
#[derive(Debug, Clone)]
pub struct PathBrowseEntry {
    pub label: String,
    pub path: String,
    pub depth: u16,
    pub expanded: bool,
    pub has_children: bool,
}

/// The wizard state (model).
pub struct SetupState {
    /// Current wizard step.
    pub step: SetupStep,
    /// Whether to quit the wizard.
    pub should_quit: bool,
    /// Outcome when done.
    pub outcome: Option<SetupOutcome>,

    // Step 1: Requirements check
    pub check_results: Vec<crate::checks::CheckResult>,
    pub checks_loading: bool,
    pub checks_triggered: bool,
    pub config_path_display: Option<String>,
    pub config_was_created: bool,

    // Step 2: Provider selection
    pub provider_choices: Vec<ProviderChoice>,
    pub provider_index: usize,

    // Step 3: Authentication
    pub auth_status: AuthStatus,
    /// Number of the latest authentication check that was asked for, 0 before
    /// the first. A check answers one request: an answer for another number
    /// is dropped, so a check the user walked away from (in this wizard or
    /// one opened before it) never stands in for a new one.
    pub auth_request: u64,
    /// The request a host has started a check for. Only a host that runs the
    /// check in the background (the TUI) uses it, to start each request once.
    pub auth_request_started: u64,
    pub username: Option<String>,
    pub auth_token: Option<String>,

    // Step 4: Org selection
    pub orgs: Vec<OrgEntry>,
    pub org_index: usize,
    pub org_loading: bool,
    pub org_discovery_in_progress: bool,
    pub org_error: Option<String>,

    // Step 5: Path
    pub base_path: String,
    pub path_cursor: usize,
    pub path_suggestions_mode: bool,
    pub path_suggestions: Vec<PathSuggestion>,
    pub path_suggestion_index: usize,
    pub path_completions: Vec<String>,
    pub path_completion_index: usize,
    pub path_browse_mode: bool,
    pub path_browse_current_dir: String,
    pub path_browse_entries: Vec<PathBrowseEntry>,
    pub path_browse_index: usize,
    pub path_browse_show_hidden: bool,
    pub path_browse_error: Option<String>,
    pub path_browse_info: Option<String>,

    // Saving (Confirm, and the org step of an org edit)
    /// Number of the latest save that was asked for, 0 before the first. A
    /// save answers one request: an answer for another number is dropped.
    pub save_request: u64,
    /// The save asked for and not yet started. A host takes it to start it,
    /// so one request starts one write.
    pub pending_save: Option<SetupSave>,
    /// From the request until its answer is applied. A started write cannot
    /// be cancelled, so the wizard ignores its keys meanwhile.
    pub saving: bool,
    /// A save went through: leaving the wizard now is `Completed`.
    pub saved: bool,
    /// The host quits once the running save has answered (the TUI's quit
    /// key while saving). Pressing it again quits at once.
    pub quit_after_save: bool,

    // General
    pub error_message: Option<String>,

    // Animation / UX
    /// Tick counter for spinner and animation effects.
    pub tick_count: u64,
    /// Whether this is the first workspace setup (controls UI text).
    pub is_first_setup: bool,
    /// Existing workspace whose org selection is being edited. When set, the
    /// wizard only shows the org step and saves straight back to this workspace.
    pub edit_workspace: Option<WorkspaceConfig>,
}

/// Authentication status during step 3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStatus {
    /// Haven't checked yet.
    Pending,
    /// Currently checking. Entering this state only asks for the check: the
    /// host runs it after the state was drawn, off its key handler.
    Checking,
    /// Authenticated successfully.
    Success,
    /// Authentication failed.
    Failed(String),
}

/// Collapse an absolute path's home directory prefix into `~`.
pub fn tilde_collapse(path: &str) -> String {
    let home_var = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE"));
    if let Ok(home) = home_var {
        let home_path = std::path::Path::new(&home);
        let p = std::path::Path::new(path);
        if let Ok(suffix) = p.strip_prefix(home_path) {
            if suffix.as_os_str().is_empty() {
                return "~".to_string();
            }
            return format!("~{}{}", std::path::MAIN_SEPARATOR, suffix.to_string_lossy());
        }
    }
    path.to_string()
}

impl SetupState {
    /// Create initial wizard state.
    pub fn new(default_base_path: &str) -> Self {
        Self::with_first_setup(default_base_path, false)
    }

    /// Create wizard state, optionally marking as first-time setup.
    pub fn with_first_setup(default_base_path: &str, is_first_setup: bool) -> Self {
        let provider_choices = vec![
            ProviderChoice {
                kind: ProviderKind::GitHub,
                label: "GitHub".to_string(),
                available: true,
            },
            ProviderChoice {
                kind: ProviderKind::GitHubEnterprise,
                label: "GitHub Enterprise (coming soon)".to_string(),
                available: false,
            },
            ProviderChoice {
                kind: ProviderKind::GitLab,
                label: "GitLab.com (coming soon)".to_string(),
                available: false,
            },
            ProviderChoice {
                kind: ProviderKind::GitLabSelfManaged,
                label: "GitLab Self-Managed (coming soon)".to_string(),
                available: false,
            },
            ProviderChoice {
                kind: ProviderKind::Codeberg,
                label: "Codeberg.org (coming soon)".to_string(),
                available: false,
            },
            ProviderChoice {
                kind: ProviderKind::Bitbucket,
                label: "Bitbucket.org (coming soon)".to_string(),
                available: false,
            },
        ];

        let base_path = default_base_path.to_string();
        let path_cursor = base_path.len();

        Self {
            step: SetupStep::Requirements,
            should_quit: false,
            outcome: None,
            check_results: Vec::new(),
            checks_loading: false,
            checks_triggered: false,
            config_path_display: None,
            config_was_created: false,
            provider_choices,
            provider_index: 0,
            auth_status: AuthStatus::Pending,
            auth_request: 0,
            auth_request_started: 0,
            username: None,
            auth_token: None,
            base_path,
            path_cursor,
            path_suggestions_mode: false,
            path_suggestions: Vec::new(),
            path_suggestion_index: 0,
            path_completions: Vec::new(),
            path_completion_index: 0,
            path_browse_mode: false,
            path_browse_current_dir: String::new(),
            path_browse_entries: Vec::new(),
            path_browse_index: 0,
            path_browse_show_hidden: false,
            path_browse_error: None,
            path_browse_info: None,
            orgs: Vec::new(),
            org_index: 0,
            org_loading: false,
            org_discovery_in_progress: false,
            org_error: None,
            save_request: 0,
            pending_save: None,
            saving: false,
            saved: false,
            quit_after_save: false,
            error_message: None,
            tick_count: 0,
            is_first_setup,
            edit_workspace: None,
        }
    }

    /// Create state that edits the org selection of an existing workspace.
    ///
    /// Starts directly on the org step with discovery pending, since the caller
    /// has already authenticated.
    pub fn for_org_edit(ws: WorkspaceConfig, token: String, username: Option<String>) -> Self {
        let mut state = Self::new(&tilde_collapse(&ws.root_path.to_string_lossy()));
        state.step = SetupStep::SelectOrgs;
        state.auth_status = AuthStatus::Success;
        state.auth_token = Some(token);
        state.username = username;
        state.org_loading = true;
        state.edit_workspace = Some(ws);
        state
    }

    /// Whether this state edits an existing workspace's orgs.
    pub fn is_org_edit(&self) -> bool {
        self.edit_workspace.is_some()
    }

    /// Store discovered orgs, preselecting the edited workspace's current orgs.
    ///
    /// An empty org list in the workspace means "all", so everything stays
    /// selected. Configured orgs that discovery did not return are kept as
    /// selected entries so saving never drops them silently.
    pub fn apply_discovered_orgs(&mut self, mut entries: Vec<OrgEntry>) {
        if let Some(ws) = &self.edit_workspace {
            if !ws.orgs.is_empty() {
                for entry in &mut entries {
                    entry.selected = ws.orgs.contains(&entry.name);
                }
                for name in &ws.orgs {
                    if !entries.iter().any(|e| &e.name == name) {
                        entries.push(OrgEntry {
                            name: name.clone(),
                            repo_count: 0,
                            selected: true,
                        });
                    }
                }
                entries.sort_by(|a, b| a.name.cmp(&b.name));
            }
        }
        self.orgs = entries;
        self.org_index = 0;
        self.org_loading = false;
        self.org_error = None;
    }

    /// Get the selected provider kind.
    pub fn selected_provider(&self) -> ProviderKind {
        self.provider_choices[self.provider_index].kind
    }

    /// Build the WorkspaceProvider from current state.
    ///
    /// An org edit keeps the edited workspace's provider (kind, `api_url`,
    /// `prefer_ssh`): its token came from that provider, so discovery must
    /// ask the same host.
    pub fn build_workspace_provider(&self) -> WorkspaceProvider {
        if let Some(ws) = &self.edit_workspace {
            return ws.provider.clone();
        }
        let kind = self.selected_provider();
        WorkspaceProvider {
            kind,
            api_url: None,
            ..WorkspaceProvider::default()
        }
    }

    /// Get selected org names.
    pub fn selected_orgs(&self) -> Vec<String> {
        self.orgs
            .iter()
            .filter(|o| o.selected)
            .map(|o| o.name.clone())
            .collect()
    }

    /// Populate the path suggestions list for the SelectPath step.
    pub fn populate_path_suggestions(&mut self) {
        // Keep step 5 path fixed unless the user explicitly selects a folder
        // from the folder navigator popup.
        self.path_suggestions = vec![PathSuggestion {
            path: self.base_path.clone(),
            label: "terminal folder".to_string(),
        }];
        self.path_suggestion_index = 0;
        self.path_suggestions_mode = false;
        self.path_browse_mode = false;
        self.path_browse_current_dir.clear();
        self.path_browse_entries.clear();
        self.path_browse_index = 0;
        self.path_browse_show_hidden = false;
        self.path_browse_error = None;
        self.path_browse_info = None;
        self.path_completions.clear();
        self.path_completion_index = 0;
        self.path_cursor = self.base_path.len();
    }

    /// Whether all critical requirement checks have passed.
    pub fn requirements_passed(&self) -> bool {
        !self.check_results.is_empty()
            && self
                .check_results
                .iter()
                .filter(|r| r.critical)
                .all(|r| r.passed)
    }

    /// The 1-based step number for display.
    pub fn step_number(&self) -> usize {
        match self.step {
            SetupStep::Requirements => 1,
            SetupStep::SelectProvider => 2,
            SetupStep::Authenticate => 3,
            SetupStep::SelectOrgs => 4,
            SetupStep::SelectPath => 5,
            SetupStep::Confirm => 6,
            SetupStep::Complete => 6,
        }
    }

    /// Total number of numbered steps (excluding Complete).
    pub const TOTAL_STEPS: usize = 6;

    /// Move to the next step.
    pub fn next_step(&mut self) {
        self.error_message = None;
        self.step = match self.step {
            SetupStep::Requirements => SetupStep::SelectProvider,
            SetupStep::SelectProvider => SetupStep::Authenticate,
            SetupStep::Authenticate => {
                self.org_loading = true;
                self.org_discovery_in_progress = false;
                self.orgs.clear();
                self.org_index = 0;
                self.org_error = None;
                SetupStep::SelectOrgs
            }
            SetupStep::SelectOrgs => {
                self.populate_path_suggestions();
                SetupStep::SelectPath
            }
            SetupStep::SelectPath => SetupStep::Confirm,
            SetupStep::Confirm => SetupStep::Complete,
            SetupStep::Complete => {
                self.outcome = Some(SetupOutcome::Completed);
                self.should_quit = true;
                SetupStep::Complete
            }
        };
    }

    /// Ask for the authentication check. The host runs it and hands the
    /// answer back together with the [`Self::auth_request`] it was for.
    pub fn request_auth_check(&mut self) {
        self.auth_status = AuthStatus::Checking;
        self.auth_request = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    }

    /// Ask for `save`. The host runs it off its key handler and hands the
    /// answer back together with the [`Self::save_request`] it was for.
    pub fn request_save(&mut self, save: SetupSave) {
        self.error_message = None;
        self.saving = true;
        self.save_request = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        self.pending_save = Some(save);
    }

    /// The save to start now, with its request number. `None` once taken.
    pub fn take_pending_save(&mut self) -> Option<(u64, SetupSave)> {
        self.pending_save
            .take()
            .map(|save| (self.save_request, save))
    }

    /// Whether a save was asked for and not started yet.
    pub fn has_pending_save(&self) -> bool {
        self.pending_save.is_some()
    }

    /// Whether a save was asked for and its answer is not applied yet.
    pub fn is_saving(&self) -> bool {
        self.saving
    }

    /// Close the wizard. After a save went through that is `Completed`,
    /// however the user leaves, so the host takes over what was saved.
    pub fn leave(&mut self) {
        self.outcome = Some(if self.saved {
            SetupOutcome::Completed
        } else {
            SetupOutcome::Cancelled
        });
        self.should_quit = true;
    }

    /// Move to the previous step.
    pub fn prev_step(&mut self) {
        self.error_message = None;
        self.step = match self.step {
            SetupStep::Requirements => {
                self.leave();
                SetupStep::Requirements
            }
            SetupStep::SelectProvider => SetupStep::Requirements,
            SetupStep::Authenticate => SetupStep::SelectProvider,
            SetupStep::SelectOrgs if self.is_org_edit() => {
                self.leave();
                SetupStep::SelectOrgs
            }
            SetupStep::SelectOrgs => SetupStep::Authenticate,
            SetupStep::SelectPath => SetupStep::SelectOrgs,
            SetupStep::Confirm => SetupStep::SelectPath,
            SetupStep::Complete => SetupStep::Confirm,
        };
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
