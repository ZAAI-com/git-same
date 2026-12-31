//! Input handler: keyboard events → state mutations (the "Update").

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::sync::mpsc::UnboundedSender;

use super::app::{
    App, CheckEntry, LogFilter, Operation, OperationState, Screen, SyncLogEntry, SyncLogStatus,
};
use super::event::{AppEvent, BackendMessage};
use super::screens;
use crate::setup::state::{AuthStatus, SetupOutcome, SetupState, SetupStep};
use git_same_core::cache::SyncHistoryManager;
use git_same_core::config::{WorkspaceConfig, WorkspaceManager};
use git_same_core::domain::RepoPathTemplate;
use git_same_core::setup::SetupAuthResult;
use git_same_core::types::SyncHistoryEntry;

const MAX_THROUGHPUT_SAMPLES: usize = 240;
const MAX_LOG_LINES: usize = 5_000;

/// Handle an incoming event, updating app state and optionally spawning backend work.
pub async fn handle_event(app: &mut App, event: AppEvent, backend_tx: &UnboundedSender<AppEvent>) {
    match event {
        AppEvent::Terminal(key) => handle_key(app, key, backend_tx).await,
        AppEvent::Backend(msg) => handle_backend_message(app, msg, backend_tx),
        AppEvent::Tick => {
            let sync_in_progress = app.sync_in_progress();

            // Keep operation animations active even when their UI is hidden.
            if sync_in_progress || app.status_loading {
                app.tick_count = app.tick_count.wrapping_add(1);

                // Sample throughput every 10 ticks (1 second at 100ms tick rate)
                if sync_in_progress && app.tick_count.is_multiple_of(10) {
                    if let OperationState::Running {
                        operation: Operation::Sync,
                        completed,
                        ref mut throughput_samples,
                        ref mut last_sample_completed,
                        ..
                    } = app.operation_state
                    {
                        let delta = completed.saturating_sub(*last_sample_completed) as u64;
                        throughput_samples.push(delta);
                        if throughput_samples.len() > MAX_THROUGHPUT_SAMPLES {
                            let drop_count = throughput_samples.len() - MAX_THROUGHPUT_SAMPLES;
                            throughput_samples.drain(0..drop_count);
                        }
                        *last_sample_completed = completed;
                    }
                }
            }
            // Drive setup wizard tick and org discovery on tick
            if app.screen == Screen::WorkspaceSetup {
                if let Some(ref mut setup) = app.setup_state {
                    setup.tick_count = setup.tick_count.wrapping_add(1);
                    // Auto-trigger requirement checks on first tick
                    if crate::setup::maybe_start_requirements_checks(setup) {
                        let tx = backend_tx.clone();
                        tokio::spawn(async move {
                            let results = git_same_core::checks::check_requirements().await;
                            let entries: Vec<CheckEntry> = results
                                .into_iter()
                                .map(|r| CheckEntry {
                                    name: r.name,
                                    passed: r.passed,
                                    message: r.message,
                                    suggestion: r.suggestion,
                                    critical: r.critical,
                                })
                                .collect();
                            let _ = tx.send(AppEvent::Backend(BackendMessage::SetupCheckResults(
                                entries,
                            )));
                        });
                    }
                    start_setup_save(setup, backend_tx);
                    // The auth step asked for its check: run it in the
                    // background, so "Checking" is drawn and keys still work.
                    if setup.step == SetupStep::Authenticate
                        && setup.auth_status == AuthStatus::Checking
                        && setup.auth_request_started != setup.auth_request
                    {
                        setup.auth_request_started = setup.auth_request;
                        super::backend::spawn_setup_auth(
                            setup.build_workspace_provider(),
                            setup.auth_request,
                            backend_tx.clone(),
                        );
                    }
                    if setup.step == SetupStep::SelectOrgs
                        && setup.org_loading
                        && !setup.org_discovery_in_progress
                    {
                        if let Some(token) = setup.auth_token.clone() {
                            setup.org_discovery_in_progress = true;
                            let ws_provider = setup.build_workspace_provider();
                            super::backend::spawn_setup_org_discovery(
                                ws_provider,
                                token,
                                backend_tx.clone(),
                            );
                        } else {
                            setup.org_error = Some("Not authenticated".to_string());
                            setup.org_loading = false;
                            setup.org_discovery_in_progress = false;
                        }
                    }
                }
            }
            // Run background requirement checks when on Dashboard
            if app.screen == Screen::Dashboard
                && app.check_results.is_empty()
                && !app.checks_loading
            {
                app.checks_loading = true;
                let tx = backend_tx.clone();
                tokio::spawn(async move {
                    let results = git_same_core::checks::check_requirements().await;
                    let entries: Vec<CheckEntry> = results
                        .into_iter()
                        .map(|r| CheckEntry {
                            name: r.name,
                            passed: r.passed,
                            message: r.message,
                            suggestion: r.suggestion,
                            critical: r.critical,
                        })
                        .collect();
                    let _ = tx.send(AppEvent::Backend(BackendMessage::CheckResults(entries)));
                });
            }
            // Auto-trigger status scan when data is stale or missing
            let refresh_interval = app
                .active_workspace
                .as_ref()
                .and_then(|ws| ws.refresh_interval)
                .unwrap_or(app.config.refresh_interval);
            if app.screen == Screen::Dashboard
                && app
                    .last_status_scan
                    .is_none_or(|t| t.elapsed().as_secs() >= refresh_interval)
            {
                super::backend::try_start_status_refresh(app, backend_tx);
            }
        }
        AppEvent::Resize(_, _) => {} // ratatui handles resize
    }
}

async fn handle_key(app: &mut App, key: KeyEvent, backend_tx: &UnboundedSender<AppEvent>) {
    dispatch_key(app, key, backend_tx).await;

    // An org edit that is still authenticating belongs to the Workspaces
    // screen: Esc or leaving the screen drops it, so its answer cannot open
    // the picker somewhere unexpected.
    if key.code == KeyCode::Esc || app.screen != Screen::Workspaces {
        app.org_edit_auth = None;
    }
}

async fn dispatch_key(app: &mut App, key: KeyEvent, backend_tx: &UnboundedSender<AppEvent>) {
    // Clear error message on any keypress
    app.error_message = None;

    // If filter input is active, handle text input
    if app.filter_active {
        match key.code {
            KeyCode::Esc => {
                app.filter_active = false;
                app.filter_text.clear();
            }
            KeyCode::Enter => {
                app.filter_active = false;
            }
            KeyCode::Backspace => {
                app.filter_text.pop();
            }
            KeyCode::Char(c) => {
                app.filter_text.push(c);
            }
            _ => {}
        }
        return;
    }

    // Global keybindings
    if (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
        || key.code == KeyCode::Char('q')
    {
        request_quit(app);
        return;
    }

    // WorkspaceSetup handles its own screen-specific keys.
    if app.screen == Screen::WorkspaceSetup {
        handle_setup_wizard_key(app, key, backend_tx).await;
        return;
    }

    if key.code == KeyCode::Esc {
        // On Sync screen, collapse expanded entry before navigating back
        if app.screen == Screen::Sync && app.expanded_repo.is_some() {
            app.expanded_repo = None;
            app.repo_commits.clear();
            return;
        }
        // Ensure Sync can always minimize back to Dashboard.
        if app.screen == Screen::Sync && app.screen_stack.is_empty() {
            app.screen = Screen::Dashboard;
            return;
        }
        // Workspace screen: only go back if navigated to (has screen stack)
        if app.screen == Screen::Workspaces && app.screen_stack.is_empty() {
            return;
        }
        app.go_back();
        return;
    }

    // Screen-specific keybindings
    match app.screen {
        Screen::WorkspaceSetup => unreachable!(), // handled above
        Screen::Workspaces => screens::workspaces::handle_key(app, key, backend_tx).await,
        Screen::Dashboard => screens::dashboard::handle_key(app, key, backend_tx).await,
        Screen::Sync => screens::sync::handle_key(app, key, backend_tx),
        Screen::Settings => screens::settings::handle_key(app, key),
    }
}

/// Quit, unless the setup wizard's save is running: a started write cannot
/// be cancelled, and the process would wait for it anyway. The app then quits
/// once the save went through; a failed one keeps it open to show why.
/// Pressing again changes nothing.
fn request_quit(app: &mut App) {
    let setup = app
        .setup_state
        .as_mut()
        .filter(|setup| app.screen == Screen::WorkspaceSetup && setup.is_saving());
    match setup {
        Some(setup) => setup.quit_after_save = true,
        None => app.should_quit = true,
    }
}

async fn handle_setup_wizard_key(
    app: &mut App,
    key: KeyEvent,
    backend_tx: &UnboundedSender<AppEvent>,
) {
    let Some(ref mut setup) = app.setup_state else {
        return;
    };

    crate::setup::handler::handle_key(setup, key).await;
    // Started from the key, not only from the next tick: ticks only come
    // after 100 ms without input.
    start_setup_save(setup, backend_tx);
    conclude_setup_wizard(app);
}

/// Start the save the wizard asked for, once, in the background.
fn start_setup_save(setup: &mut SetupState, backend_tx: &UnboundedSender<AppEvent>) {
    if let Some((request, save)) = setup.take_pending_save() {
        super::backend::spawn_setup_save(save, request, backend_tx.clone());
    }
}

/// Take over a wizard that has finished: a finished org edit returns to the
/// Workspaces screen, a completed setup to the dashboard, a cancelled one to
/// where it came from. Runs after keys and after a save's answer.
fn conclude_setup_wizard(app: &mut App) {
    let Some(ref setup) = app.setup_state else {
        return;
    };

    if setup.should_quit {
        let completed = matches!(setup.outcome, Some(SetupOutcome::Completed));
        let edited_root = setup.edit_workspace.as_ref().map(|ws| ws.root_path.clone());
        if let (true, Some(root)) = (completed, edited_root) {
            finish_org_edit(app, &root);
        } else if matches!(setup.outcome, Some(SetupOutcome::Completed)) {
            // Reload workspaces and go to dashboard
            match WorkspaceManager::list() {
                Ok(workspaces) => adopt_created_workspaces(app, workspaces),
                Err(e) => {
                    app.error_message = Some(format!("Failed to load workspaces: {}", e));
                    app.workspaces.clear();
                    app.base_path = None;
                    app.active_workspace = None;
                    app.sync_history.clear();
                }
            }
            app.setup_state = None;
            app.screen = Screen::Dashboard;
            app.screen_stack.clear();
        } else {
            // Cancelled: return to previous screen when available, else quit.
            app.setup_state = None;
            if app.screen_stack.is_empty() {
                app.should_quit = true;
            } else {
                app.go_back();
            }
        }
    }
}

/// Open the org picker once the authentication started by `[e]` is back.
///
/// The answer is dropped when that edit is no longer wanted: the request was
/// cancelled (Esc, or the user left the Workspaces screen) or replaced.
fn finish_org_edit_auth(
    app: &mut App,
    request: u64,
    root: &std::path::Path,
    result: Result<SetupAuthResult, String>,
) {
    if request != app.org_edit_request || app.org_edit_auth.as_deref() != Some(root) {
        return;
    }
    app.org_edit_auth = None;
    if app.screen != Screen::Workspaces {
        return;
    }
    let auth = match result {
        Ok(auth) => auth,
        Err(e) => {
            app.error_message = Some(format!("Cannot edit organizations: {}", e));
            return;
        }
    };
    let Some(ws) = app.workspaces.iter().find(|ws| ws.root_path == root) else {
        return;
    };
    app.setup_state = Some(SetupState::for_org_edit(
        ws.clone(),
        auth.token,
        auth.username,
    ));
    app.navigate_to(Screen::WorkspaceSetup);
}

/// Take over the workspaces reloaded after the wizard created one.
///
/// The first workspace becomes the active one, except while a sync runs:
/// that sync reports to the active workspace, so the one it started on stays.
fn adopt_created_workspaces(app: &mut App, workspaces: Vec<WorkspaceConfig>) {
    app.workspaces = workspaces;
    if app.sync_in_progress() && app.active_workspace.is_some() {
        return;
    }
    if let Some(ws) = app.workspaces.first().cloned() {
        let switched = app
            .active_workspace
            .as_ref()
            .is_none_or(|active| active.root_path != ws.root_path);
        app.base_path = Some(ws.expanded_base_path());
        app.sync_history = SyncHistoryManager::for_workspace(&ws.root_path)
            .and_then(|m| m.load())
            .unwrap_or_default();
        app.active_workspace = Some(ws);
        if switched {
            // What is discovered and scanned belongs to the workspace that
            // was active until now.
            app.reset_discovered_data();
        }
    }
}

/// Take over a workspace as the `last_synced` stamp left it on disk.
///
/// The copies held here are as old as this session, and what was saved
/// includes an edit another process made while the sync ran. When that edit
/// changed what a sync discovers (an org was removed, say), the repos this
/// sync found belong to the old selection and are dropped, as after an org
/// edit made here.
fn adopt_stamped_workspace(app: &mut App, root: &std::path::Path, saved: WorkspaceConfig) {
    if let Some(entry) = app.workspaces.iter_mut().find(|w| w.root_path == root) {
        *entry = saved.clone();
    }
    let Some(active) = app
        .active_workspace
        .as_mut()
        .filter(|active| active.root_path == root)
    else {
        return;
    };
    let rediscover = !discovers_the_same(active, &saved);
    *active = saved;
    if rediscover {
        app.reset_discovered_data();
    }
}

/// Whether two copies of a workspace config make a sync discover the same
/// repos: the same orgs, repo lists and filters.
fn discovers_the_same(a: &WorkspaceConfig, b: &WorkspaceConfig) -> bool {
    a.orgs == b.orgs
        && a.include_repos == b.include_repos
        && a.exclude_repos == b.exclude_repos
        && a.filters.include_archived == b.filters.include_archived
        && a.filters.include_forks == b.filters.include_forks
        && a.filters.orgs == b.filters.orgs
        && a.filters.exclude_repos == b.filters.exclude_repos
}

/// Reload workspaces after an org edit and return to the Workspaces screen.
fn finish_org_edit(app: &mut App, root: &std::path::Path) {
    match WorkspaceManager::list() {
        Ok(workspaces) => apply_org_edit(app, workspaces, root),
        Err(e) => {
            app.error_message = Some(format!("Failed to load workspaces: {}", e));
        }
    }
    app.setup_state = None;
    app.go_back();
}

/// Take over the workspaces reloaded after an org edit.
///
/// When the edited workspace is the active one and its orgs changed, what was
/// discovered and scanned under the old orgs is dropped, as on a workspace
/// switch. Otherwise the dashboard would keep counting a deselected org until
/// the next sync.
fn apply_org_edit(app: &mut App, workspaces: Vec<WorkspaceConfig>, root: &std::path::Path) {
    let edited = workspaces.iter().find(|ws| ws.root_path == root).cloned();
    app.workspaces = workspaces;
    let Some(edited) = edited else {
        return;
    };
    let Some(active) = app
        .active_workspace
        .as_ref()
        .filter(|active| active.root_path == root)
    else {
        return;
    };
    let orgs_changed = active.orgs != edited.orgs;
    app.active_workspace = Some(edited);
    if orgs_changed {
        app.reset_discovered_data();
    }
}

/// Compute the filesystem path for a repo from its full name (e.g. "org/repo").
/// Mirrors `DiscoveryOrchestrator::compute_path()` logic using workspace config.
fn compute_repo_path(app: &App, repo_name: &str) -> Option<std::path::PathBuf> {
    let ws = app.active_workspace.as_ref()?;
    let base_path = ws.expanded_base_path();
    let template = ws
        .structure
        .clone()
        .unwrap_or_else(|| app.config.structure.clone());
    let provider_name = ws.provider.kind.slug().to_string();

    RepoPathTemplate::new(template).render_full_name(&base_path, &provider_name, repo_name)
}

fn handle_backend_message(
    app: &mut App,
    msg: BackendMessage,
    backend_tx: &UnboundedSender<AppEvent>,
) {
    match msg {
        BackendMessage::OrgsDiscovered(count) => {
            app.operation_state = OperationState::Discovering {
                operation: Operation::Sync,
                message: format!("Found {} organizations", count),
            };
        }
        BackendMessage::OrgStarted(name) => {
            app.operation_state = OperationState::Discovering {
                operation: Operation::Sync,
                message: format!("Discovering: {}", name),
            };
        }
        BackendMessage::OrgComplete(name, count) => {
            app.log_lines
                .push(format!("[ok] {} ({} repos)", name, count));
        }
        BackendMessage::DiscoveryComplete(repos) => {
            // Populate org data
            let mut by_org: std::collections::HashMap<String, Vec<_>> =
                std::collections::HashMap::new();
            for repo in &repos {
                by_org
                    .entry(repo.owner.clone())
                    .or_default()
                    .push(repo.clone());
            }
            let mut org_names: Vec<String> = by_org.keys().cloned().collect();
            org_names.sort();
            app.orgs = org_names;
            app.repos_by_org = by_org;
            app.all_repos = repos;
        }
        BackendMessage::DiscoveryError(msg) => {
            // Discovery errors are per-org and non-fatal: the provider logs the
            // failure and keeps walking the remaining orgs, so the operation is
            // still in flight. Resetting to Idle here would drop the guards that
            // keep a status refresh (and a second sync) from starting mid-run,
            // and the operation would then finish into an already-idle state.
            // Only clear state that is not backed by a running task.
            if matches!(
                app.operation_state,
                OperationState::Idle | OperationState::Finished { .. }
            ) {
                app.operation_state = OperationState::Idle;
            }
            app.error_message = Some(msg);
        }
        BackendMessage::SetupOrgsDiscovered(orgs) => {
            if let Some(setup) = app.setup_state.as_mut() {
                setup.org_discovery_in_progress = false;
                if setup.step == SetupStep::SelectOrgs {
                    setup.apply_discovered_orgs(orgs);
                }
            }
        }
        BackendMessage::SetupAuthFinished { request, result } => {
            if let Some(setup) = app.setup_state.as_mut() {
                crate::setup::handler::apply_auth_result(setup, request, result);
            }
        }
        BackendMessage::SetupSaveFinished { request, result } => {
            let saved = result.is_ok();
            let Some(setup) = app.setup_state.as_mut() else {
                return;
            };
            if !crate::setup::handler::apply_save_result(setup, request, result) {
                return;
            }
            let quit = std::mem::take(&mut setup.quit_after_save) && saved;
            if app.screen == Screen::WorkspaceSetup {
                conclude_setup_wizard(app);
            }
            if quit {
                app.should_quit = true;
            }
        }
        BackendMessage::LastSyncedStamped { root, result } => match result {
            Ok(saved) => adopt_stamped_workspace(app, &root, *saved),
            Err(e) => {
                app.error_message = Some(format!("Could not record the last sync: {}", e));
            }
        },
        BackendMessage::OrgEditAuth {
            request,
            root,
            result,
        } => finish_org_edit_auth(app, request, &root, result),
        BackendMessage::SetupOrgsError(msg) => {
            if let Some(setup) = app.setup_state.as_mut() {
                setup.org_discovery_in_progress = false;
                if setup.step == SetupStep::SelectOrgs {
                    setup.org_loading = false;
                    setup.org_error = Some(msg);
                }
            }
        }
        BackendMessage::OperationStarted {
            operation,
            total,
            to_clone,
            to_sync,
        } => {
            app.log_lines.clear();
            app.sync_log_entries.clear();
            app.log_filter = LogFilter::All;
            app.sync_log_index = 0;
            app.expanded_repo = None;
            app.repo_commits.clear();
            app.show_sync_history = false;
            app.operation_state = OperationState::Running {
                operation,
                total,
                completed: 0,
                failed: 0,
                skipped: 0,
                current_repo: String::new(),
                with_updates: 0,
                cloned: 0,
                synced: 0,
                to_clone,
                to_sync,
                total_new_commits: 0,
                started_at: std::time::Instant::now(),
                active_repos: Vec::new(),
                throughput_samples: Vec::new(),
                last_sample_completed: 0,
            };
        }
        BackendMessage::RepoStarted { repo_name } => {
            if let OperationState::Running {
                ref mut active_repos,
                ..
            } = app.operation_state
            {
                active_repos.push(repo_name);
            }
        }
        BackendMessage::RepoProgress {
            repo_name,
            success,
            skipped,
            message,
            had_updates,
            is_clone,
            new_commits,
            skip_reason: _,
        } => {
            if let OperationState::Running {
                ref mut completed,
                ref mut failed,
                skipped: ref mut skip_count,
                ref mut current_repo,
                ref mut with_updates,
                ref mut cloned,
                ref mut synced,
                ref mut total_new_commits,
                ref mut active_repos,
                ..
            } = app.operation_state
            {
                *completed += 1;
                *current_repo = repo_name.clone();

                // Remove from active workers
                active_repos.retain(|r| r != &repo_name);

                if skipped {
                    *skip_count += 1;
                } else if !success {
                    *failed += 1;
                } else {
                    if is_clone {
                        *cloned += 1;
                    } else {
                        *synced += 1;
                    }
                    if had_updates {
                        *with_updates += 1;
                        if let Some(n) = new_commits {
                            *total_new_commits += n;
                        }
                    }
                }
            }

            // Build structured log entry
            let log_status = if !success {
                SyncLogStatus::Failed
            } else if skipped {
                SyncLogStatus::Skipped
            } else if is_clone {
                SyncLogStatus::Cloned
            } else if had_updates {
                SyncLogStatus::Updated
            } else {
                SyncLogStatus::Success
            };

            app.sync_log_entries.push(SyncLogEntry {
                repo_name: repo_name.clone(),
                status: log_status,
                message: message.clone(),
                had_updates,
                is_clone,
                new_commits,
                path: compute_repo_path(app, &repo_name),
            });

            // Build legacy log line with enriched prefixes
            let prefix = match log_status {
                SyncLogStatus::Failed => "[!!]",
                SyncLogStatus::Skipped => "[--]",
                SyncLogStatus::Cloned => "[++]",
                SyncLogStatus::Updated => "[**]",
                SyncLogStatus::Success => "[ok]",
            };

            let commit_info = if had_updates {
                if let Some(n) = new_commits {
                    if n > 0 {
                        format!(" ({} new commits)", n)
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                }
            } else {
                String::new()
            };

            if app.log_lines.len() >= MAX_LOG_LINES {
                let drop_count = app.log_lines.len() + 1 - MAX_LOG_LINES;
                app.log_lines.drain(0..drop_count);
                app.scroll_offset = app.scroll_offset.saturating_sub(drop_count);
            }
            app.log_lines.push(format!(
                "{} {} - {}{}",
                prefix, repo_name, message, commit_info
            ));
            // Auto-scroll to bottom
            app.scroll_offset = app.log_lines.len().saturating_sub(1);
        }
        BackendMessage::OperationComplete(summary) => {
            // Extract accumulated metrics from Running state before transitioning
            let (op, wu, cl, sy, tnc, dur) = match &app.operation_state {
                OperationState::Running {
                    operation,
                    with_updates,
                    cloned,
                    synced,
                    total_new_commits,
                    started_at,
                    ..
                } => (
                    *operation,
                    *with_updates,
                    *cloned,
                    *synced,
                    *total_new_commits,
                    started_at.elapsed().as_secs_f64(),
                ),
                // A run that short-circuits (for example an empty repo set)
                // completes while still Discovering; keep its real operation so
                // a Status run is never recorded as a sync.
                OperationState::Discovering { operation, .. } => (*operation, 0, 0, 0, 0, 0.0),
                _ => (Operation::Sync, 0, 0, 0, 0, 0.0),
            };

            // Update last_synced after a successful sync
            if op == Operation::Sync {
                let now = git_same_core::timestamp::now_rfc3339();
                if let Some(ref mut ws) = app.active_workspace {
                    // Shown at once. The write to disk waits for the config
                    // lock, so it runs in the background and answers with
                    // `BackendMessage::LastSyncedStamped`.
                    ws.last_synced = Some(now.clone());
                    if let Some(entry) = app
                        .workspaces
                        .iter_mut()
                        .find(|w| w.root_path == ws.root_path)
                    {
                        entry.last_synced = Some(now.clone());
                    }
                    super::backend::spawn_last_synced_stamp(
                        ws.root_path.clone(),
                        now.clone(),
                        backend_tx.clone(),
                    );
                }

                // Save to sync history
                app.sync_history.push(SyncHistoryEntry {
                    timestamp: now,
                    duration_secs: dur,
                    success: summary.success,
                    failed: summary.failed,
                    skipped: summary.skipped,
                    with_updates: wu,
                    cloned: cl,
                    total_new_commits: tnc,
                });
                // Cap in-memory history
                if app.sync_history.len() > 50 {
                    app.sync_history.remove(0);
                }

                // Persist history to disk
                if let Some(ref ws) = app.active_workspace {
                    if let Ok(manager) = SyncHistoryManager::for_workspace(&ws.root_path) {
                        let _ = manager.save(&app.sync_history);
                    }
                }
            }

            // Default to Updated filter if there were updates, else All
            app.log_filter = if wu > 0 || cl > 0 {
                LogFilter::Updated
            } else {
                LogFilter::All
            };
            app.sync_log_index = 0;

            app.operation_state = OperationState::Finished {
                operation: op,
                summary,
                with_updates: wu,
                cloned: cl,
                synced: sy,
                total_new_commits: tnc,
                duration_secs: dur,
            };

            // Auto-trigger a guarded status scan after leaving the active Sync state.
            // Setting status_loading in the shared helper prevents the next dashboard
            // tick from launching a duplicate scan.
            if op == Operation::Sync {
                super::backend::try_start_status_refresh(app, backend_tx);
            }
        }
        BackendMessage::OperationError(msg) => {
            app.operation_state = OperationState::Idle;
            // A failed status scan must not leave the flag latched: it gates both
            // the next refresh and every sync.
            app.status_loading = false;
            app.error_message = Some(msg);
        }
        BackendMessage::StatusResults(entries) => {
            app.local_repos = entries;
            if matches!(
                app.operation_state,
                OperationState::Discovering {
                    operation: Operation::Status,
                    ..
                } | OperationState::Running {
                    operation: Operation::Status,
                    ..
                }
            ) {
                app.operation_state = OperationState::Idle;
            }
            app.status_loading = false;
            app.last_status_scan = Some(std::time::Instant::now());
        }
        BackendMessage::RepoCommitLog { repo_name, commits } => {
            // Single repo deep dive (Enter key)
            if app.expanded_repo.as_deref() == Some(&repo_name) {
                app.repo_commits = commits.clone();
            }
            // Changelog aggregation (c key)
            if app.log_filter == LogFilter::Changelog {
                app.changelog_commits.insert(repo_name, commits);
                app.changelog_loaded += 1;
            }
        }
        BackendMessage::SetupCheckResults(entries) => {
            // Populate app-level check_results (for Settings screen)
            app.check_results = entries.clone();
            app.checks_loading = false;
            // Also populate setup state if on Requirements step
            if let Some(ref mut setup) = app.setup_state {
                // Map CheckEntry back to CheckResult for setup state storage
                let results = entries
                    .iter()
                    .map(|e| git_same_core::checks::CheckResult {
                        name: e.name.clone(),
                        passed: e.passed,
                        message: e.message.clone(),
                        suggestion: e.suggestion.clone(),
                        critical: e.critical,
                    })
                    .collect();
                crate::setup::apply_requirements_check_results(setup, results);
            }
        }
        BackendMessage::DefaultWorkspaceUpdated(name) => {
            app.config.default_workspace = name;
        }
        BackendMessage::DefaultWorkspaceError(msg) => {
            app.error_message = Some(msg);
        }
        BackendMessage::CheckResults(entries) => {
            app.check_results = entries;
            app.checks_loading = false;
        }
    }
}

#[cfg(test)]
#[path = "handler_tests.rs"]
mod tests;
