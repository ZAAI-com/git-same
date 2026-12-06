//! TUI application state (the "Model" in Elm architecture).

use crate::setup::state::{self, SetupState};
use git_same_core::config::{Config, WorkspaceConfig};
use git_same_core::types::{OpSummary, OwnedRepo, RepoEntry, SyncHistoryEntry};
use ratatui::widgets::TableState;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

/// Which screen is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    WorkspaceSetup,
    Workspaces,
    Dashboard,
    Sync,
    Settings,
}

/// Focused pane on the Workspace screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspacePane {
    Left,
    Right,
}

/// Which operation is running or was last selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Sync,
    Status,
}

impl std::fmt::Display for Operation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Operation::Sync => write!(f, "Sync"),
            Operation::Status => write!(f, "Status"),
        }
    }
}

/// State of an ongoing async operation.
#[derive(Debug, Clone)]
pub enum OperationState {
    Idle,
    Discovering {
        operation: Operation,
        message: String,
    },
    Running {
        operation: Operation,
        total: usize,
        completed: usize,
        failed: usize,
        skipped: usize,
        current_repo: String,
        /// Repos that had new commits (updated or cloned).
        with_updates: usize,
        /// New repos cloned so far.
        cloned: usize,
        /// Existing repos synced so far.
        synced: usize,
        /// Planned clone count (for phase indicator).
        to_clone: usize,
        /// Planned sync count (for phase indicator).
        to_sync: usize,
        /// Aggregate new commits fetched.
        total_new_commits: u32,
        /// When the operation started (for elapsed/ETA).
        started_at: Instant,
        /// Repos currently being processed (for worker slots).
        active_repos: Vec<String>,
        /// Throughput samples (repos completed per second window).
        throughput_samples: Vec<u64>,
        /// Completed count at last throughput sample.
        last_sample_completed: usize,
    },
    Finished {
        operation: Operation,
        summary: OpSummary,
        /// Repos that had new commits.
        with_updates: usize,
        /// New repos cloned.
        cloned: usize,
        /// Existing repos synced.
        synced: usize,
        /// Aggregate new commits fetched.
        total_new_commits: u32,
        /// Wall-clock duration in seconds.
        duration_secs: f64,
    },
}

/// A structured log entry from a sync operation.
#[derive(Debug, Clone)]
pub struct SyncLogEntry {
    pub repo_name: String,
    pub status: SyncLogStatus,
    pub message: String,
    pub had_updates: bool,
    pub is_clone: bool,
    pub new_commits: Option<u32>,
    pub path: Option<PathBuf>,
}

/// Status classification for a sync log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncLogStatus {
    Success,
    Updated,
    Cloned,
    Failed,
    Skipped,
}

/// Filter for post-sync log view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFilter {
    All,
    Updated,
    Failed,
    Skipped,
    Changelog,
}

/// A requirement check result for the init check screen.
#[derive(Debug, Clone)]
pub struct CheckEntry {
    pub name: String,
    pub passed: bool,
    pub message: String,
    pub suggestion: Option<String>,
    pub critical: bool,
}

/// The application model (all TUI state).
pub struct App {
    /// Whether the user has requested quit.
    pub should_quit: bool,

    /// Active screen.
    pub screen: Screen,

    /// Screen history for back navigation.
    pub screen_stack: Vec<Screen>,

    /// Loaded configuration.
    pub config: Config,

    /// Available workspaces.
    pub workspaces: Vec<WorkspaceConfig>,

    /// Active workspace (selected or auto-selected).
    pub active_workspace: Option<WorkspaceConfig>,

    /// Selected index in workspace selector.
    pub workspace_index: usize,

    /// Focused pane in the Workspaces screen.
    pub workspace_pane: WorkspacePane,

    /// Base path for repos (derived from active workspace).
    pub base_path: Option<PathBuf>,

    /// Discovered repos grouped by org.
    pub repos_by_org: HashMap<String, Vec<OwnedRepo>>,

    /// All discovered repos (flat list).
    pub all_repos: Vec<OwnedRepo>,

    /// Org names (sorted).
    pub orgs: Vec<String>,

    /// Local repo entries with status.
    pub local_repos: Vec<RepoEntry>,

    /// Current async operation state.
    pub operation_state: OperationState,

    /// Operation log lines (last N events).
    pub log_lines: Vec<String>,

    // -- Selection state --
    /// Selected repo index in current view.
    pub repo_index: usize,

    /// Scroll offset for tables.
    pub scroll_offset: usize,

    /// Filter/search text.
    pub filter_text: String,

    /// Whether filter input is active.
    pub filter_active: bool,

    /// Whether dry-run is toggled in command picker.
    pub dry_run: bool,

    /// Error message to display (clears on next keypress).
    pub error_message: Option<String>,

    /// Requirement check results (populated on InitCheck screen).
    pub check_results: Vec<CheckEntry>,

    /// Whether checks are still running.
    pub checks_loading: bool,

    /// Whether to use pull mode for sync (vs fetch).
    pub sync_pull: bool,

    /// Setup wizard state (active when on SetupWizard screen).
    pub setup_state: Option<SetupState>,

    /// Root of the workspace whose org edit (`[e]`) is authenticating in the
    /// background. The picker opens when the result arrives; leaving the
    /// Workspaces screen or pressing Esc drops the request.
    pub org_edit_auth: Option<std::path::PathBuf>,

    /// Number of the latest org edit authentication that was started. Its
    /// answer is the only one taken: after `[e]`, Esc, `[e]` on the same
    /// workspace, the first answer would otherwise pass for the second.
    pub org_edit_request: u64,

    /// Whether status scan is in progress.
    pub status_loading: bool,

    /// When the last status scan completed (for auto-refresh cooldown).
    pub last_status_scan: Option<std::time::Instant>,

    /// Selected stat box index on dashboard (0-5) for ←/→ navigation.
    pub stat_index: usize,

    /// Table state for dashboard tab content (tracks selection + scroll offset).
    pub dashboard_table_state: TableState,

    /// Selected category index in settings screen (0 = Requirements, 1 = Options, 2+ = Workspaces).
    pub settings_index: usize,

    /// Whether the config TOML section is expanded in workspace detail.
    pub settings_config_expanded: bool,

    /// Scroll offset for the workspace detail right pane.
    pub workspace_detail_scroll: u16,

    /// Tick counter for driving Sync and Dashboard animations.
    pub tick_count: u64,

    /// Structured sync log entries (enriched data).
    pub sync_log_entries: Vec<SyncLogEntry>,

    /// Active log filter for post-sync view.
    pub log_filter: LogFilter,

    /// Sync history (last N summaries for comparison).
    pub sync_history: Vec<SyncHistoryEntry>,

    /// Whether sync history overlay is visible.
    pub show_sync_history: bool,

    /// Expanded repo in post-sync view (for commit deep dive).
    pub expanded_repo: Option<String>,

    /// Commit log for expanded repo.
    pub repo_commits: Vec<String>,

    /// Selected index in the post-sync filterable log.
    pub sync_log_index: usize,

    /// Aggregated commits per repo for changelog view.
    pub changelog_commits: HashMap<String, Vec<String>>,

    /// Total number of repos to fetch commits for in changelog.
    pub changelog_total: usize,

    /// Number of repos whose commits have been loaded for changelog.
    pub changelog_loaded: usize,

    /// Scroll offset for the changelog view.
    pub changelog_scroll: usize,
}

impl App {
    /// Create a new App with the given config and workspaces.
    pub fn new(config: Config, workspaces: Vec<WorkspaceConfig>, config_was_created: bool) -> Self {
        let (screen, active_workspace, base_path) = match workspaces.len() {
            0 => (Screen::WorkspaceSetup, None, None),
            1 => {
                let ws = workspaces[0].clone();
                let bp = Some(ws.expanded_base_path());
                (Screen::Dashboard, Some(ws), bp)
            }
            _ => {
                // Check for default workspace
                if let Some(ref default_path) = config.default_workspace {
                    let expanded = shellexpand::tilde(default_path.as_str());
                    let default_root = std::path::PathBuf::from(expanded.as_ref());
                    if let Some(ws) = workspaces.iter().find(|w| w.root_path == default_root) {
                        let bp = Some(ws.expanded_base_path());
                        (Screen::Dashboard, Some(ws.clone()), bp)
                    } else {
                        (Screen::Workspaces, None, None)
                    }
                } else {
                    (Screen::Workspaces, None, None)
                }
            }
        };

        let sync_history = active_workspace
            .as_ref()
            .and_then(|ws| {
                git_same_core::cache::SyncHistoryManager::for_workspace(&ws.root_path)
                    .and_then(|m| m.load())
                    .ok()
            })
            .unwrap_or_default();

        Self {
            should_quit: false,
            screen,
            screen_stack: Vec::new(),
            config,
            workspaces,
            active_workspace,
            workspace_index: 0,
            workspace_pane: WorkspacePane::Left,
            base_path,
            repos_by_org: HashMap::new(),
            all_repos: Vec::new(),
            orgs: Vec::new(),
            local_repos: Vec::new(),
            operation_state: OperationState::Idle,
            log_lines: Vec::new(),
            repo_index: 0,
            scroll_offset: 0,
            filter_text: String::new(),
            filter_active: false,
            dry_run: false,
            error_message: None,
            org_edit_auth: None,
            org_edit_request: 0,
            check_results: Vec::new(),
            checks_loading: false,
            sync_pull: false,
            setup_state: if screen == Screen::WorkspaceSetup {
                let default_path = std::env::current_dir()
                    .map(|p| state::tilde_collapse(&p.to_string_lossy()))
                    .unwrap_or_else(|_| "~/Git-Same/GitHub".to_string());
                let mut setup = SetupState::with_first_setup(&default_path, config_was_created);
                setup.config_was_created = config_was_created;
                Some(setup)
            } else {
                None
            },
            status_loading: false,
            last_status_scan: None,
            stat_index: 0,
            dashboard_table_state: TableState::default().with_selected(0),
            settings_index: 0,
            settings_config_expanded: false,
            workspace_detail_scroll: 0,
            tick_count: 0,
            sync_log_entries: Vec::new(),
            log_filter: LogFilter::All,
            sync_history,
            show_sync_history: false,
            expanded_repo: None,
            repo_commits: Vec::new(),
            sync_log_index: 0,
            changelog_commits: HashMap::new(),
            changelog_total: 0,
            changelog_loaded: 0,
            changelog_scroll: 0,
        }
    }

    /// Select a workspace and navigate to dashboard.
    ///
    /// A switch starts from nothing. Re-opening the workspace that is
    /// already active keeps what is discovered and scanned for it (a running
    /// sync may just have filled it in) and only asks for a fresh status scan.
    pub fn select_workspace(&mut self, index: usize) {
        if let Some(ws) = self.workspaces.get(index).cloned() {
            let reopened = self
                .active_workspace
                .as_ref()
                .is_some_and(|active| active.root_path == ws.root_path);
            self.base_path = Some(ws.expanded_base_path());
            // Load sync history for this workspace
            self.sync_history =
                git_same_core::cache::SyncHistoryManager::for_workspace(&ws.root_path)
                    .and_then(|m| m.load())
                    .unwrap_or_default();
            self.active_workspace = Some(ws);
            if reopened {
                self.last_status_scan = None;
            } else {
                self.reset_discovered_data();
            }
        }
    }

    /// Whether a sync is discovering or running.
    ///
    /// A sync always works on the active workspace: it starts there, and the
    /// Workspaces screen and the setup wizard keep that workspace active
    /// until the sync is done.
    pub fn sync_in_progress(&self) -> bool {
        matches!(
            &self.operation_state,
            OperationState::Discovering {
                operation: Operation::Sync,
                ..
            } | OperationState::Running {
                operation: Operation::Sync,
                ..
            }
        )
    }

    /// Drop what was discovered and scanned for the active workspace. Used
    /// when the workspace is switched or its orgs change, so the dashboard
    /// never shows repos of another workspace or of a deselected org.
    pub fn reset_discovered_data(&mut self) {
        self.repos_by_org.clear();
        self.all_repos.clear();
        self.orgs.clear();
        self.local_repos.clear();
        self.last_status_scan = None;
    }

    /// Navigate to a new screen, pushing current onto the stack.
    pub fn navigate_to(&mut self, screen: Screen) {
        self.screen_stack.push(self.screen);
        self.screen = screen;
        self.repo_index = 0;
        self.scroll_offset = 0;
    }

    /// Go back to previous screen.
    pub fn go_back(&mut self) {
        if let Some(prev) = self.screen_stack.pop() {
            self.screen = prev;
        }
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
