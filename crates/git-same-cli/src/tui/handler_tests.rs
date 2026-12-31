use super::*;
use crate::setup::state::{OrgEntry, SetupState, SetupStep};
use crate::tui::event::{AppEvent, BackendMessage};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use git_same_core::config::{Config, WorkspaceConfig};
use git_same_core::types::OpSummary;
use tokio::sync::mpsc::unbounded_channel;

fn running_state(operation: Operation) -> OperationState {
    OperationState::Running {
        operation,
        total: 5,
        completed: 3,
        failed: 0,
        skipped: 0,
        current_repo: String::new(),
        with_updates: 0,
        cloned: 0,
        synced: 0,
        to_clone: 0,
        to_sync: 5,
        total_new_commits: 0,
        started_at: std::time::Instant::now(),
        active_repos: Vec::new(),
        throughput_samples: Vec::new(),
        last_sample_completed: 0,
    }
}

#[tokio::test]
async fn q_quits_immediately() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, _rx) = unbounded_channel();

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert!(app.should_quit);
}

#[tokio::test]
async fn setup_cancel_returns_to_previous_screen_when_present() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    app.screen = Screen::WorkspaceSetup;
    app.screen_stack = vec![Screen::Settings, Screen::Workspaces];
    let mut setup = SetupState::new("~/Git-Same/GitHub");
    setup.step = crate::setup::state::SetupStep::SelectProvider;
    app.setup_state = Some(setup);

    let (tx, _rx) = unbounded_channel();
    handle_setup_wizard_key(
        &mut app,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert!(app.setup_state.is_none());
    assert_eq!(app.screen, Screen::Workspaces);
    assert_eq!(app.screen_stack, vec![Screen::Settings]);
}

#[tokio::test]
async fn setup_cancel_without_history_quits() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    app.screen = Screen::WorkspaceSetup;
    app.screen_stack.clear();
    let mut setup = SetupState::new("~/Git-Same/GitHub");
    setup.step = crate::setup::state::SetupStep::SelectProvider;
    app.setup_state = Some(setup);

    let (tx, _rx) = unbounded_channel();
    handle_setup_wizard_key(
        &mut app,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert!(app.setup_state.is_none());
    assert!(app.should_quit);
}

#[tokio::test]
async fn setup_right_moves_to_next_step() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    app.screen = Screen::WorkspaceSetup;
    let mut setup = SetupState::new("~/Git-Same/GitHub");
    setup.step = SetupStep::SelectProvider;
    app.setup_state = Some(setup);

    let (tx, _rx) = unbounded_channel();
    handle_setup_wizard_key(
        &mut app,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert_eq!(
        app.setup_state.as_ref().map(|s| s.step),
        Some(SetupStep::Authenticate)
    );
}

#[tokio::test]
async fn setup_org_discovery_backend_message_populates_state() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, _rx) = unbounded_channel();
    app.screen = Screen::WorkspaceSetup;
    app.setup_state = Some(SetupState::new("~/Git-Same/GitHub"));
    let setup = app.setup_state.as_mut().expect("setup state");
    setup.step = SetupStep::SelectOrgs;
    setup.org_loading = true;
    setup.org_discovery_in_progress = true;

    handle_event(
        &mut app,
        AppEvent::Backend(BackendMessage::SetupOrgsDiscovered(vec![OrgEntry {
            name: "acme".to_string(),
            repo_count: 3,
            selected: true,
        }])),
        &tx,
    )
    .await;

    let setup = app.setup_state.as_ref().expect("setup state");
    assert!(!setup.org_loading);
    assert!(!setup.org_discovery_in_progress);
    assert!(setup.org_error.is_none());
    assert_eq!(setup.orgs.len(), 1);
    assert_eq!(setup.orgs[0].name, "acme");
}

#[tokio::test]
async fn setup_check_results_preserve_suggestions() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, _rx) = unbounded_channel();
    app.screen = Screen::WorkspaceSetup;
    app.setup_state = Some(SetupState::new("~/Git-Same/GitHub"));

    handle_event(
        &mut app,
        AppEvent::Backend(BackendMessage::SetupCheckResults(vec![CheckEntry {
            name: "gh".to_string(),
            passed: false,
            message: "Not authenticated".to_string(),
            suggestion: Some("Run: gh auth login".to_string()),
            critical: true,
        }])),
        &tx,
    )
    .await;

    assert_eq!(app.check_results.len(), 1);
    assert_eq!(
        app.check_results[0].suggestion.as_deref(),
        Some("Run: gh auth login")
    );

    let setup = app.setup_state.as_ref().expect("setup state");
    assert_eq!(setup.check_results.len(), 1);
    assert_eq!(
        setup.check_results[0].suggestion.as_deref(),
        Some("Run: gh auth login")
    );
}

#[tokio::test]
async fn status_results_clears_discovering_status_state() {
    let mut app = App::new(Config::default(), Vec::new(), false);
    let (tx, _rx) = unbounded_channel();
    app.operation_state = OperationState::Discovering {
        operation: Operation::Status,
        message: "Starting Status...".to_string(),
    };
    app.status_loading = true;

    handle_event(
        &mut app,
        AppEvent::Backend(BackendMessage::StatusResults(Vec::new())),
        &tx,
    )
    .await;

    assert!(matches!(app.operation_state, OperationState::Idle));
    assert!(!app.status_loading);
    assert!(app.last_status_scan.is_some());
}

#[test]
fn status_results_clear_running_status_state() {
    let mut app = App::new(Config::default(), Vec::new(), false);
    let (tx, _rx) = unbounded_channel();
    app.operation_state = running_state(Operation::Status);
    app.status_loading = true;

    handle_backend_message(&mut app, BackendMessage::StatusResults(Vec::new()), &tx);

    assert!(matches!(app.operation_state, OperationState::Idle));
    assert!(!app.status_loading);
    assert!(app.last_status_scan.is_some());
}

#[test]
fn status_results_do_not_clear_active_sync_states() {
    let states = [
        OperationState::Discovering {
            operation: Operation::Sync,
            message: "Discovering repositories".to_string(),
        },
        running_state(Operation::Sync),
    ];

    for state in states {
        let mut app = App::new(Config::default(), Vec::new(), false);
        let (tx, _rx) = unbounded_channel();
        app.operation_state = state;
        app.status_loading = true;

        handle_backend_message(&mut app, BackendMessage::StatusResults(Vec::new()), &tx);

        assert!(matches!(
            app.operation_state,
            OperationState::Discovering {
                operation: Operation::Sync,
                ..
            } | OperationState::Running {
                operation: Operation::Sync,
                ..
            }
        ));
        assert!(!app.status_loading);
        assert!(app.last_status_scan.is_some());
    }
}

#[tokio::test]
async fn status_refresh_does_not_block_sync() {
    let temp = tempfile::tempdir().expect("temp workspace");
    let workspace = WorkspaceConfig::new_from_root(temp.path());
    let mut app = App::new(Config::default(), vec![workspace], false);
    let (tx, _rx) = unbounded_channel();
    app.screen = Screen::Dashboard;
    app.checks_loading = true;

    handle_event(
        &mut app,
        AppEvent::Terminal(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE)),
        &tx,
    )
    .await;
    assert!(matches!(app.operation_state, OperationState::Idle));
    assert!(app.status_loading);

    handle_event(
        &mut app,
        AppEvent::Backend(BackendMessage::StatusResults(Vec::new())),
        &tx,
    )
    .await;
    assert!(!app.status_loading);

    // Avoid provider/network work while still exercising the full key-routing path.
    app.active_workspace = None;
    handle_event(
        &mut app,
        AppEvent::Terminal(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE)),
        &tx,
    )
    .await;

    assert!(matches!(
        app.operation_state,
        OperationState::Discovering {
            operation: Operation::Sync,
            ..
        }
    ));
    assert!(app.error_message.is_none());
}

#[tokio::test]
async fn status_loading_tick_advances_animation_while_operation_is_idle() {
    let mut app = App::new(Config::default(), Vec::new(), false);
    let (tx, _rx) = unbounded_channel();
    app.screen = Screen::Dashboard;
    app.checks_loading = true;
    app.status_loading = true;
    app.tick_count = 9;

    handle_event(&mut app, AppEvent::Tick, &tx).await;

    assert_eq!(app.tick_count, 10);
    assert!(matches!(app.operation_state, OperationState::Idle));
}

#[tokio::test]
async fn operation_complete_starts_one_guarded_status_refresh() {
    let temp = tempfile::tempdir().expect("temp directory");
    let blocked_parent = temp.path().join("not-a-directory");
    std::fs::write(&blocked_parent, b"block workspace persistence").expect("create blocking file");
    let workspace = WorkspaceConfig::new_from_root(&blocked_parent.join("workspace"));
    let mut app = App::new(Config::default(), vec![workspace], false);
    let (tx, mut rx) = unbounded_channel();
    app.screen = Screen::Dashboard;
    app.checks_loading = true;
    app.operation_state = running_state(Operation::Sync);

    handle_backend_message(
        &mut app,
        BackendMessage::OperationComplete(OpSummary::new()),
        &tx,
    );

    assert!(matches!(
        app.operation_state,
        OperationState::Finished {
            operation: Operation::Sync,
            ..
        }
    ));
    assert!(app.status_loading);

    let tick_before = app.tick_count;
    handle_event(&mut app, AppEvent::Tick, &tx).await;
    assert_eq!(app.tick_count, tick_before.wrapping_add(1));

    // Two answers are on their way, in either order: the status scan, and the
    // `last_synced` stamp, which fails because this workspace cannot be read.
    let mut status_scans = 0;
    let mut failed_stamps = 0;
    for _ in 0..2 {
        let event = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv())
            .await
            .expect("post-sync status scan and stamp should complete promptly")
            .expect("backend event");
        match event {
            AppEvent::Backend(BackendMessage::StatusResults(_)) => status_scans += 1,
            AppEvent::Backend(BackendMessage::LastSyncedStamped { result: Err(_), .. }) => {
                failed_stamps += 1
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
    assert_eq!((status_scans, failed_stamps), (1, 1));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), rx.recv())
            .await
            .is_err(),
        "the following dashboard tick must not launch a duplicate status scan"
    );
}

#[test]
fn discovery_error_keeps_an_in_flight_operation_running() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, _rx) = unbounded_channel();
    app.operation_state = running_state(Operation::Sync);

    // A per-org discovery failure is non-fatal in the provider: the sync task is
    // still running, so the state must not fall back to Idle.
    handle_backend_message(
        &mut app,
        BackendMessage::DiscoveryError("Error fetching repos for acme: 404".to_string()),
        &tx,
    );

    assert!(matches!(
        app.operation_state,
        OperationState::Running {
            operation: Operation::Sync,
            ..
        }
    ));
    assert!(app.error_message.is_some());
}

#[test]
fn discovery_error_keeps_a_discovering_operation_running() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, _rx) = unbounded_channel();
    app.operation_state = OperationState::Discovering {
        operation: Operation::Sync,
        message: "Starting Sync...".to_string(),
    };

    handle_backend_message(
        &mut app,
        BackendMessage::DiscoveryError("Error fetching repos for acme: 404".to_string()),
        &tx,
    );

    assert!(matches!(
        app.operation_state,
        OperationState::Discovering {
            operation: Operation::Sync,
            ..
        }
    ));
}

#[test]
fn discovery_error_still_reports_when_no_operation_is_running() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, _rx) = unbounded_channel();
    app.operation_state = OperationState::Idle;

    handle_backend_message(
        &mut app,
        BackendMessage::DiscoveryError("no orgs configured".to_string()),
        &tx,
    );

    assert!(matches!(app.operation_state, OperationState::Idle));
    assert_eq!(
        app.error_message.as_deref(),
        Some("no orgs configured"),
        "a discovery error outside a run must still surface"
    );
}

#[tokio::test]
async fn discovery_error_during_sync_does_not_open_a_status_refresh_window() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, mut rx) = unbounded_channel();
    app.screen = Screen::Dashboard;
    app.operation_state = running_state(Operation::Sync);

    handle_backend_message(
        &mut app,
        BackendMessage::DiscoveryError("Error fetching repos for acme: 404".to_string()),
        &tx,
    );
    // The dashboard tick previously saw an Idle state here and started a scan
    // that was still in flight when the sync completed.
    handle_event(&mut app, AppEvent::Tick, &tx).await;

    assert!(!app.status_loading);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), rx.recv())
            .await
            .is_err(),
        "no status scan may start while the sync task is still running"
    );
}

#[test]
fn operation_error_clears_the_status_refresh_flag() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, _rx) = unbounded_channel();
    app.status_loading = true;

    handle_backend_message(
        &mut app,
        BackendMessage::OperationError("scan failed".to_string()),
        &tx,
    );

    assert!(
        !app.status_loading,
        "a latched flag would block every later refresh and sync"
    );
    assert!(matches!(app.operation_state, OperationState::Idle));
}

#[test]
fn operation_complete_from_discovering_keeps_its_own_operation() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    let (tx, _rx) = unbounded_channel();
    app.operation_state = OperationState::Discovering {
        operation: Operation::Status,
        message: "Scanning...".to_string(),
    };

    handle_backend_message(
        &mut app,
        BackendMessage::OperationComplete(OpSummary::new()),
        &tx,
    );

    assert!(
        matches!(
            app.operation_state,
            OperationState::Finished {
                operation: Operation::Status,
                ..
            }
        ),
        "a Status run that short-circuits must not be recorded as a sync"
    );
    assert!(
        app.active_workspace
            .as_ref()
            .is_none_or(|ws| ws.last_synced.is_none()),
        "a Status completion must not stamp last_synced"
    );
}

fn app_with_active_workspace(orgs: &[&str]) -> (App, WorkspaceConfig) {
    let mut ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    ws.orgs = orgs.iter().map(|org| org.to_string()).collect();
    let mut app = App::new(Config::default(), vec![ws.clone()], false);
    app.active_workspace = Some(ws.clone());
    // Stand-ins for what a sync and a status scan left behind.
    app.orgs = ws.orgs.clone();
    app.last_status_scan = Some(std::time::Instant::now());
    (app, ws)
}

#[test]
fn org_edit_of_the_active_workspace_drops_data_from_the_old_orgs() {
    let (mut app, ws) = app_with_active_workspace(&["kept", "removed"]);
    let mut edited = ws.clone();
    edited.orgs = vec!["kept".to_string()];

    apply_org_edit(&mut app, vec![edited], &ws.root_path);

    assert_eq!(app.active_workspace.as_ref().unwrap().orgs, vec!["kept"]);
    assert_eq!(app.workspaces[0].orgs, vec!["kept"]);
    assert!(app.orgs.is_empty(), "the removed org must not linger");
    assert!(app.last_status_scan.is_none(), "forces a fresh status scan");
}

#[test]
fn org_edit_keeps_dashboard_data_when_the_active_orgs_did_not_change() {
    // Saved without changes.
    let (mut app, ws) = app_with_active_workspace(&["kept"]);
    apply_org_edit(&mut app, vec![ws.clone()], &ws.root_path);
    assert_eq!(app.orgs, vec!["kept"]);
    assert!(app.last_status_scan.is_some());

    // Another workspace was edited.
    let mut other = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/other-ws"));
    other.orgs = vec!["elsewhere".to_string()];
    let other_root = other.root_path.clone();
    apply_org_edit(&mut app, vec![ws.clone(), other], &other_root);
    assert_eq!(app.workspaces.len(), 2);
    assert_eq!(app.active_workspace.as_ref().unwrap().orgs, vec!["kept"]);
    assert_eq!(app.orgs, vec!["kept"]);
    assert!(app.last_status_scan.is_some());
}

#[test]
fn a_new_workspace_becomes_active_unless_a_sync_is_running() {
    let created = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/a-created-ws"));

    // Idle: the first workspace of the reloaded list is taken over.
    let (mut app, ws) = app_with_active_workspace(&["acme"]);
    adopt_created_workspaces(&mut app, vec![created.clone(), ws.clone()]);
    assert_eq!(app.workspaces.len(), 2);
    assert_eq!(
        app.active_workspace
            .as_ref()
            .map(|active| &active.root_path),
        Some(&created.root_path)
    );
    assert!(
        app.orgs.is_empty(),
        "what was discovered belongs to the workspace that was active before"
    );
    assert!(app.last_status_scan.is_none(), "forces a fresh status scan");

    // Idle, and the active workspace is still the first one: nothing to drop.
    let (mut app, ws) = app_with_active_workspace(&["acme"]);
    adopt_created_workspaces(&mut app, vec![ws.clone(), created.clone()]);
    assert_eq!(app.workspaces.len(), 2);
    assert_eq!(app.orgs, vec!["acme"]);
    assert!(app.last_status_scan.is_some());

    // Syncing: the list is reloaded, the syncing workspace stays active.
    let (mut app, ws) = app_with_active_workspace(&["acme"]);
    app.operation_state = running_state(Operation::Sync);
    adopt_created_workspaces(&mut app, vec![created.clone(), ws.clone()]);
    assert_eq!(app.workspaces.len(), 2);
    assert_eq!(
        app.active_workspace
            .as_ref()
            .map(|active| &active.root_path),
        Some(&ws.root_path),
        "the sync reports to the active workspace, so it must stay"
    );
    assert_eq!(app.orgs, vec!["acme"], "and so does what it discovered");
}

#[tokio::test]
async fn sync_completion_keeps_an_org_edit_made_while_the_sync_ran() {
    use git_same_core::config::WorkspaceStore;

    let temp = tempfile::tempdir().unwrap();
    let _config = crate::test_support::RedirectedConfig::to(temp.path()).await;
    let global = temp.path().join("config.toml");
    std::fs::write(&global, Config::default_toml()).unwrap();
    let root = temp.path().join("ws");
    std::fs::create_dir_all(&root).unwrap();
    let mut on_disk = WorkspaceConfig::new_from_root(&root);
    on_disk.orgs = vec!["acme".to_string()];
    WorkspaceStore::save_with_registry_config_path(&on_disk, &global).unwrap();

    // The TUI holds the copy it loaded before the sync started.
    let held = WorkspaceStore::load(&root).unwrap();
    let mut app = App::new(Config::default(), vec![held.clone()], false);
    app.active_workspace = Some(held);
    app.operation_state = running_state(Operation::Sync);

    // Another process adds an org while the sync runs.
    WorkspaceStore::update(&root, |ws| ws.orgs.push("acme-labs".to_string())).unwrap();

    let (tx, mut rx) = unbounded_channel();
    handle_backend_message(
        &mut app,
        BackendMessage::OperationComplete(OpSummary::new()),
        &tx,
    );

    // Shown at once: the handler does not wait for the config lock.
    let shown = app.active_workspace.as_ref().unwrap().last_synced.clone();
    assert!(shown.is_some());
    assert_eq!(app.workspaces[0].last_synced, shown);

    // The write runs in the background and answers with what it saved.
    let stamped = loop {
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .expect("the stamp reports back")
            .expect("backend event");
        if let AppEvent::Backend(message @ BackendMessage::LastSyncedStamped { .. }) = event {
            break message;
        }
    };
    handle_backend_message(&mut app, stamped, &tx);
    assert!(app.error_message.is_none());

    let saved = WorkspaceStore::load(&root).unwrap();
    assert_eq!(
        saved.orgs,
        vec!["acme", "acme-labs"],
        "the finished sync must not undo the edit"
    );
    assert_eq!(saved.last_synced, shown);
    let active = app.active_workspace.as_ref().unwrap();
    assert_eq!(
        active.orgs, saved.orgs,
        "the TUI takes over what is on disk"
    );
    assert_eq!(active.last_synced, saved.last_synced);
    assert_eq!(app.workspaces[0].orgs, saved.orgs);
}

#[test]
fn a_failed_last_synced_stamp_is_reported() {
    let (mut app, ws) = app_with_active_workspace(&["acme"]);
    let (tx, _rx) = unbounded_channel();

    handle_backend_message(
        &mut app,
        BackendMessage::LastSyncedStamped {
            root: ws.root_path.clone(),
            result: Err("the configuration is busy".to_string()),
        },
        &tx,
    );

    assert_eq!(
        app.error_message.as_deref(),
        Some("Could not record the last sync: the configuration is busy")
    );
    assert_eq!(app.active_workspace.as_ref().unwrap().orgs, vec!["acme"]);
}

#[test]
fn a_stamp_that_comes_back_with_other_orgs_drops_what_the_sync_discovered() {
    let (mut app, ws) = app_with_active_workspace(&["kept", "removed"]);
    let (tx, _rx) = unbounded_channel();
    let stamped = |saved: &WorkspaceConfig| BackendMessage::LastSyncedStamped {
        root: saved.root_path.clone(),
        result: Ok(Box::new(saved.clone())),
    };

    // Only the timestamp is new: what was discovered stays.
    let mut saved = ws.clone();
    saved.last_synced = Some("2026-12-06T10:03:00+00:00".to_string());
    handle_backend_message(&mut app, stamped(&saved), &tx);
    assert_eq!(app.orgs, vec!["kept", "removed"]);
    assert!(app.last_status_scan.is_some());

    // Another process removed an org while the sync ran.
    saved.orgs = vec!["kept".to_string()];
    handle_backend_message(&mut app, stamped(&saved), &tx);
    assert_eq!(app.active_workspace.as_ref().unwrap().orgs, vec!["kept"]);
    assert!(app.orgs.is_empty(), "the removed org must not linger");
    assert!(app.last_status_scan.is_none(), "forces a fresh status scan");
}

#[test]
fn a_last_synced_stamp_is_adopted_by_its_own_workspace_only() {
    let (mut app, active) = app_with_active_workspace(&["acme"]);
    let mut other = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/other-ws"));
    other.orgs = vec!["elsewhere".to_string()];
    app.workspaces.push(other.clone());
    let (tx, _rx) = unbounded_channel();

    // The user moved on to another workspace before the stamp was back.
    let mut saved = other.clone();
    saved.orgs.push("added-on-disk".to_string());
    saved.last_synced = Some("2026-12-06T10:03:00+00:00".to_string());
    handle_backend_message(
        &mut app,
        BackendMessage::LastSyncedStamped {
            root: other.root_path.clone(),
            result: Ok(Box::new(saved.clone())),
        },
        &tx,
    );

    assert_eq!(app.workspaces[1].orgs, saved.orgs);
    assert_eq!(app.workspaces[1].last_synced, saved.last_synced);
    let still_active = app.active_workspace.as_ref().unwrap();
    assert_eq!(still_active.root_path, active.root_path);
    assert_eq!(still_active.orgs, vec!["acme"]);
    assert!(still_active.last_synced.is_none());
    assert_eq!(app.workspaces[0].orgs, vec!["acme"]);
}

fn auth_ok() -> Result<git_same_core::setup::SetupAuthResult, String> {
    Ok(git_same_core::setup::SetupAuthResult {
        token: "token".to_string(),
        username: Some("octo".to_string()),
    })
}

/// An app on the Workspaces screen with `[e]` authenticating for its workspace.
fn app_authenticating_an_org_edit() -> (App, WorkspaceConfig) {
    let (mut app, ws) = app_with_active_workspace(&["acme"]);
    app.screen = Screen::Workspaces;
    app.org_edit_auth = Some(ws.root_path.clone());
    app.org_edit_request += 1;
    (app, ws)
}

fn deliver_org_edit_auth(
    app: &mut App,
    root: &std::path::Path,
    result: Result<git_same_core::setup::SetupAuthResult, String>,
) {
    let (tx, _rx) = unbounded_channel();
    handle_backend_message(
        app,
        BackendMessage::OrgEditAuth {
            request: app.org_edit_request,
            root: root.to_path_buf(),
            result,
        },
        &tx,
    );
}

#[test]
fn org_edit_auth_of_an_abandoned_request_is_dropped() {
    // [e], Esc, [e] on the same workspace: two requests for one root.
    let (mut app, ws) = app_authenticating_an_org_edit();
    let abandoned = app.org_edit_request;
    app.org_edit_request += 1;
    let (tx, _rx) = unbounded_channel();

    handle_backend_message(
        &mut app,
        BackendMessage::OrgEditAuth {
            request: abandoned,
            root: ws.root_path.clone(),
            result: Err("not logged in".to_string()),
        },
        &tx,
    );
    assert!(app.error_message.is_none());
    assert_eq!(
        app.org_edit_auth.as_deref(),
        Some(ws.root_path.as_path()),
        "the second request is still pending"
    );

    deliver_org_edit_auth(&mut app, &ws.root_path, auth_ok());
    assert_eq!(app.screen, Screen::WorkspaceSetup);
    assert!(app.setup_state.is_some());
}

#[test]
fn org_edit_auth_opens_the_picker_for_that_workspace() {
    let (mut app, ws) = app_authenticating_an_org_edit();

    deliver_org_edit_auth(&mut app, &ws.root_path, auth_ok());

    assert_eq!(app.screen, Screen::WorkspaceSetup);
    assert!(app.org_edit_auth.is_none());
    let setup = app.setup_state.as_ref().expect("the org picker");
    assert_eq!(setup.step, SetupStep::SelectOrgs);
    assert_eq!(setup.auth_token.as_deref(), Some("token"));
    assert_eq!(
        setup
            .edit_workspace
            .as_ref()
            .map(|edited| &edited.root_path),
        Some(&ws.root_path)
    );
}

#[test]
fn org_edit_auth_failure_is_shown_on_the_workspaces_screen() {
    let (mut app, ws) = app_authenticating_an_org_edit();

    deliver_org_edit_auth(
        &mut app,
        &ws.root_path,
        Err("gh is not installed".to_string()),
    );

    assert_eq!(app.screen, Screen::Workspaces);
    assert!(app.setup_state.is_none());
    assert!(app.org_edit_auth.is_none());
    let message = app.error_message.as_deref().unwrap_or_default();
    assert!(message.contains("gh is not installed"), "{message}");
}

#[test]
fn org_edit_auth_is_dropped_when_the_edit_is_no_longer_wanted() {
    // Cancelled: nothing is pending any more.
    let (mut app, ws) = app_authenticating_an_org_edit();
    app.org_edit_auth = None;
    deliver_org_edit_auth(&mut app, &ws.root_path, auth_ok());
    assert_eq!(app.screen, Screen::Workspaces);
    assert!(app.setup_state.is_none());

    // An answer for another workspace leaves the pending one alone.
    let (mut app, ws) = app_authenticating_an_org_edit();
    deliver_org_edit_auth(&mut app, std::path::Path::new("/tmp/other-ws"), auth_ok());
    assert!(app.setup_state.is_none());
    assert_eq!(app.org_edit_auth.as_deref(), Some(ws.root_path.as_path()));

    // The workspace was removed while authenticating.
    let (mut app, ws) = app_authenticating_an_org_edit();
    app.workspaces.clear();
    deliver_org_edit_auth(&mut app, &ws.root_path, auth_ok());
    assert_eq!(app.screen, Screen::Workspaces);
    assert!(app.setup_state.is_none());
    assert!(app.org_edit_auth.is_none());
}

#[tokio::test]
async fn esc_or_leaving_the_workspaces_screen_drops_a_pending_org_edit() {
    let (tx, _rx) = unbounded_channel();
    let key = |code| AppEvent::Terminal(KeyEvent::new(code, KeyModifiers::NONE));

    // Other keys on the Workspaces screen keep it.
    let (mut app, ws) = app_authenticating_an_org_edit();
    handle_event(&mut app, key(KeyCode::Down), &tx).await;
    assert_eq!(app.org_edit_auth.as_deref(), Some(ws.root_path.as_path()));

    // Esc cancels, even when there is no screen to go back to.
    handle_event(&mut app, key(KeyCode::Esc), &tx).await;
    assert_eq!(app.screen, Screen::Workspaces);
    assert!(app.org_edit_auth.is_none());

    // Leaving the screen cancels: Enter opens the dashboard.
    let (mut app, _ws) = app_authenticating_an_org_edit();
    handle_event(&mut app, key(KeyCode::Enter), &tx).await;
    assert_eq!(app.screen, Screen::Dashboard);
    assert!(app.org_edit_auth.is_none());
}

/// An app whose setup wizard asked for the auth check.
fn app_with_wizard_checking_auth() -> App {
    let mut app = App::new(Config::default(), Vec::new(), false);
    app.screen = Screen::WorkspaceSetup;
    let mut setup = SetupState::new("~/Git-Same/GitHub");
    setup.step = SetupStep::Authenticate;
    setup.request_auth_check();
    setup.checks_triggered = true;
    app.setup_state = Some(setup);
    app
}

#[tokio::test]
async fn wizard_auth_runs_in_the_background_once_per_request() {
    use crate::setup::state::AuthStatus;
    let mut app = app_with_wizard_checking_auth();
    let (tx, mut rx) = unbounded_channel();

    // Two ticks while the check is pending start exactly one authentication.
    handle_event(&mut app, AppEvent::Tick, &tx).await;
    handle_event(&mut app, AppEvent::Tick, &tx).await;
    let setup = app.setup_state.as_ref().unwrap();
    assert_eq!(setup.auth_request_started, setup.auth_request);
    assert_eq!(setup.auth_status, AuthStatus::Checking);

    let answer = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("the background authentication reports back")
        .expect("backend event");
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), rx.recv())
            .await
            .is_err(),
        "one request, one answer"
    );

    handle_event(&mut app, answer, &tx).await;
    let setup = app.setup_state.as_ref().unwrap();
    assert_eq!(setup.auth_status, AuthStatus::Success);
    assert_eq!(setup.auth_token.as_deref(), Some("test-token"));
    assert_eq!(
        setup.step,
        SetupStep::Authenticate,
        "Enter advances, not the answer"
    );
}

#[test]
fn wizard_auth_answer_is_dropped_after_the_user_moved_on() {
    use crate::setup::state::AuthStatus;
    let mut app = app_with_wizard_checking_auth();
    let setup = app.setup_state.as_mut().unwrap();
    let request = setup.auth_request;
    setup.auth_request_started = request;
    setup.step = SetupStep::SelectProvider;
    setup.auth_status = AuthStatus::Pending;

    let (tx, _rx) = unbounded_channel();
    let answer = BackendMessage::SetupAuthFinished {
        request,
        result: auth_ok(),
    };
    handle_backend_message(&mut app, answer, &tx);

    let setup = app.setup_state.as_ref().unwrap();
    assert_eq!(setup.auth_status, AuthStatus::Pending);
    assert!(setup.auth_token.is_none());
}

#[test]
fn a_reopened_wizard_does_not_take_the_answer_of_the_one_before() {
    use crate::setup::state::AuthStatus;
    // The first wizard asked for a check and was closed while it ran.
    let closed = app_with_wizard_checking_auth();
    let abandoned = closed.setup_state.as_ref().unwrap().auth_request;

    // A new wizard, at the same step, asks for its own check.
    let mut app = app_with_wizard_checking_auth();
    let current = app.setup_state.as_ref().unwrap().auth_request;
    assert_ne!(current, abandoned, "numbers are not reused by a new wizard");
    let (tx, _rx) = unbounded_channel();

    let late = BackendMessage::SetupAuthFinished {
        request: abandoned,
        result: Err("gh is not installed".to_string()),
    };
    handle_backend_message(&mut app, late, &tx);
    let setup = app.setup_state.as_ref().unwrap();
    assert_eq!(setup.auth_status, AuthStatus::Checking);

    let own = BackendMessage::SetupAuthFinished {
        request: current,
        result: auth_ok(),
    };
    handle_backend_message(&mut app, own, &tx);
    let setup = app.setup_state.as_ref().unwrap();
    assert_eq!(setup.auth_status, AuthStatus::Success);
}

#[tokio::test]
async fn a_new_wizard_auth_request_starts_at_once_and_outdates_the_old_answer() {
    use crate::setup::state::AuthStatus;
    let mut app = app_with_wizard_checking_auth();
    let (tx, mut rx) = unbounded_channel();
    handle_event(&mut app, AppEvent::Tick, &tx).await;
    let first = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("the first check reports back")
        .expect("backend event");

    // Before that answer is handled the user asks again (after walking away
    // and coming back, possibly for another provider).
    app.setup_state.as_mut().unwrap().request_auth_check();
    handle_event(&mut app, first, &tx).await;
    let setup = app.setup_state.as_ref().unwrap();
    assert_eq!(
        setup.auth_status,
        AuthStatus::Checking,
        "the answer of the first check is not taken for the second"
    );
    assert!(setup.auth_token.is_none());

    // The next tick starts the new request without waiting for anything.
    handle_event(&mut app, AppEvent::Tick, &tx).await;
    let second = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("the second check reports back")
        .expect("backend event");
    handle_event(&mut app, second, &tx).await;
    let setup = app.setup_state.as_ref().unwrap();
    assert_eq!(setup.auth_status, AuthStatus::Success);
}

// ------------------------------------------------------- wizard saves

fn terminal(code: KeyCode) -> AppEvent {
    AppEvent::Terminal(KeyEvent::new(code, KeyModifiers::NONE))
}

async fn next_event(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>) -> AppEvent {
    tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
        .await
        .expect("the background save reports back")
        .expect("backend event")
}

/// The wizard's Confirm step, for a workspace at `root`.
fn app_confirming(root: &std::path::Path) -> App {
    let mut app = App::new(Config::default(), Vec::new(), false);
    app.screen = Screen::WorkspaceSetup;
    let mut setup = SetupState::new(&root.to_string_lossy());
    setup.step = SetupStep::Confirm;
    setup.username = Some("octocat".to_string());
    app.setup_state = Some(setup);
    app
}

/// A save that was asked for and started, without running anything.
fn started_save(app: &mut App) -> u64 {
    let setup = app.setup_state.as_mut().unwrap();
    setup.request_save(git_same_core::setup::prepare_workspace_save(setup));
    setup.take_pending_save().unwrap().0
}

/// A redirected config dir with a global config and a registered workspace
/// with `orgs = ["acme"]`, and the TUI editing its orgs from the Workspaces
/// screen with "labs" newly ticked.
fn app_editing_orgs(dir: &std::path::Path) -> (App, std::path::PathBuf) {
    use git_same_core::config::WorkspaceStore;
    let global = dir.join("config.toml");
    std::fs::write(&global, "[ui]\ncustom_folder_icon = false\n").unwrap();
    let root = dir.join("ws");
    std::fs::create_dir_all(&root).unwrap();
    let mut ws = WorkspaceConfig::new_from_root(&root);
    ws.orgs = vec!["acme".to_string()];
    WorkspaceStore::save_with_registry_config_path(&ws, &global).unwrap();
    let held = WorkspaceStore::load(&root).unwrap();

    let mut app = App::new(Config::default(), vec![held.clone()], false);
    app.active_workspace = Some(held.clone());
    app.orgs = vec!["acme".to_string()];
    app.screen = Screen::Workspaces;
    let mut setup = SetupState::for_org_edit(held, "token".to_string(), None);
    setup.apply_discovered_orgs(vec![
        OrgEntry {
            name: "acme".to_string(),
            repo_count: 1,
            selected: true,
        },
        OrgEntry {
            name: "labs".to_string(),
            repo_count: 1,
            selected: true,
        },
    ]);
    let labs = setup.orgs.iter().position(|o| o.name == "labs").unwrap();
    setup.orgs[labs].selected = true;
    app.setup_state = Some(setup);
    app.navigate_to(Screen::WorkspaceSetup);
    let root = app.active_workspace.as_ref().unwrap().root_path.clone();
    (app, root)
}

#[tokio::test]
async fn wizard_save_runs_in_the_background_once_per_request() {
    use git_same_core::config::WorkspaceStore;
    let temp = tempfile::tempdir().unwrap();
    let _config = crate::test_support::RedirectedConfig::to(temp.path()).await;
    std::fs::write(
        temp.path().join("config.toml"),
        "[ui]\ncustom_folder_icon = false\n",
    )
    .unwrap();
    let root = temp.path().join("new-ws");
    let mut app = app_confirming(&root);
    let (tx, mut rx) = unbounded_channel();

    // Started from the key; the ticks after it start nothing more.
    handle_event(&mut app, terminal(KeyCode::Enter), &tx).await;
    handle_event(&mut app, AppEvent::Tick, &tx).await;
    handle_event(&mut app, AppEvent::Tick, &tx).await;
    let setup = app.setup_state.as_ref().unwrap();
    assert!(setup.is_saving() && !setup.has_pending_save());

    let answer = next_event(&mut rx).await;
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), rx.recv())
            .await
            .is_err(),
        "one request, one answer"
    );
    handle_event(&mut app, answer, &tx).await;
    assert_eq!(app.setup_state.as_ref().unwrap().step, SetupStep::Complete);
    assert!(WorkspaceStore::load(&root).is_ok());

    // Leaving the Complete step after the save takes over the new workspace.
    handle_event(&mut app, terminal(KeyCode::Esc), &tx).await;
    assert!(app.setup_state.is_none());
    assert_eq!(app.screen, Screen::Dashboard);
    assert_eq!(app.workspaces.len(), 1);
}

#[tokio::test]
async fn an_org_edit_finished_by_its_save_returns_to_workspaces_with_the_new_orgs() {
    let temp = tempfile::tempdir().unwrap();
    let _config = crate::test_support::RedirectedConfig::to(temp.path()).await;
    let (mut app, _root) = app_editing_orgs(temp.path());
    let (tx, mut rx) = unbounded_channel();

    handle_event(&mut app, terminal(KeyCode::Enter), &tx).await;
    assert_eq!(app.screen, Screen::WorkspaceSetup, "saving, not finished");
    let answer = next_event(&mut rx).await;
    handle_event(&mut app, answer, &tx).await;

    assert!(app.setup_state.is_none());
    assert_eq!(app.screen, Screen::Workspaces);
    assert_eq!(
        app.active_workspace.as_ref().unwrap().orgs,
        vec!["acme", "labs"]
    );
    assert!(app.orgs.is_empty(), "what the old orgs found is dropped");
}

#[tokio::test]
async fn keys_are_handled_while_the_save_waits_for_the_config_lock() {
    use git_same_core::config::config_lock_path;
    let temp = tempfile::tempdir().unwrap();
    let _config = crate::test_support::RedirectedConfig::to(temp.path()).await;
    let (mut app, _root) = app_editing_orgs(temp.path());
    let (tx, mut rx) = unbounded_channel();

    // Another git-same process holds the config lock.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(config_lock_path(&temp.path().join("config.toml")))
        .unwrap();
    held.lock().unwrap();

    handle_event(&mut app, terminal(KeyCode::Enter), &tx).await;
    let selection = |app: &App| {
        app.setup_state
            .as_ref()
            .unwrap()
            .orgs
            .iter()
            .map(|o| o.selected)
            .collect::<Vec<_>>()
    };
    let before = selection(&app);
    for code in [
        KeyCode::Esc,
        KeyCode::Down,
        KeyCode::Char(' '),
        KeyCode::Enter,
    ] {
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            handle_event(&mut app, terminal(code), &tx),
        )
        .await
        .expect("a key is handled while the save waits");
        handle_event(&mut app, AppEvent::Tick, &tx).await;
    }
    assert_eq!(app.screen, Screen::WorkspaceSetup);
    let setup = app.setup_state.as_ref().unwrap();
    assert!(setup.is_saving());
    assert_eq!(
        selection(&app),
        before,
        "no key changes a selection being saved"
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(200), rx.recv())
            .await
            .is_err(),
        "the save waits for the lock"
    );

    drop(held);
    let answer = next_event(&mut rx).await;
    handle_event(&mut app, answer, &tx).await;
    assert_eq!(app.screen, Screen::Workspaces);
    assert_eq!(
        app.active_workspace.as_ref().unwrap().orgs,
        vec!["acme", "labs"]
    );
}

#[test]
fn a_failed_or_stale_save_answer_keeps_the_wizard_open() {
    let mut app = app_confirming(std::path::Path::new("/tmp/git-same-never-written"));
    let request = started_save(&mut app);
    let (tx, _rx) = unbounded_channel();

    let stale = BackendMessage::SetupSaveFinished {
        request: request + 1,
        result: Ok(()),
    };
    handle_backend_message(&mut app, stale, &tx);
    assert!(app.setup_state.as_ref().unwrap().is_saving());

    let failed = BackendMessage::SetupSaveFinished {
        request,
        result: Err("Another git-same process is changing the configuration".to_string()),
    };
    handle_backend_message(&mut app, failed, &tx);
    assert_eq!(app.screen, Screen::WorkspaceSetup);
    let setup = app.setup_state.as_ref().unwrap();
    assert!(!setup.is_saving());
    assert_eq!(setup.step, SetupStep::Confirm);
    assert!(setup.error_message.as_deref().unwrap().contains("Another"));
}

#[tokio::test]
async fn esc_while_saving_keeps_the_wizard() {
    let mut app = app_confirming(std::path::Path::new("/tmp/git-same-never-written"));
    let _request = started_save(&mut app);
    let (tx, _rx) = unbounded_channel();

    handle_event(&mut app, terminal(KeyCode::Esc), &tx).await;

    assert_eq!(app.screen, Screen::WorkspaceSetup);
    assert!(app.setup_state.as_ref().unwrap().is_saving());
}

#[tokio::test]
async fn quitting_while_saving_waits_for_the_answer() {
    let (tx, _rx) = unbounded_channel();
    let answer = |request, result| BackendMessage::SetupSaveFinished { request, result };

    // Quits once the save went through.
    let mut app = app_confirming(std::path::Path::new("/tmp/git-same-never-written"));
    let request = started_save(&mut app);
    handle_event(&mut app, terminal(KeyCode::Char('q')), &tx).await;
    assert!(!app.should_quit);
    assert!(app.setup_state.as_ref().unwrap().quit_after_save);
    handle_backend_message(&mut app, answer(request, Ok(())), &tx);
    assert!(app.should_quit);

    // Stays open to show why a save failed.
    let mut app = app_confirming(std::path::Path::new("/tmp/git-same-never-written"));
    let request = started_save(&mut app);
    handle_event(
        &mut app,
        AppEvent::Terminal(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        &tx,
    )
    .await;
    handle_backend_message(&mut app, answer(request, Err("busy".to_string())), &tx);
    assert!(!app.should_quit);
    let setup = app.setup_state.as_ref().unwrap();
    assert!(!setup.quit_after_save);
    assert_eq!(setup.error_message.as_deref(), Some("busy"));

    // Pressing again changes nothing, whichever way the save goes.
    for (result, quits) in [(Ok(()), true), (Err("busy".to_string()), false)] {
        let mut app = app_confirming(std::path::Path::new("/tmp/git-same-never-written"));
        let request = started_save(&mut app);
        for _ in 0..3 {
            handle_event(&mut app, terminal(KeyCode::Char('q')), &tx).await;
            assert!(!app.should_quit, "never before the answer");
        }
        handle_backend_message(&mut app, answer(request, result), &tx);
        assert_eq!(app.should_quit, quits);
    }
}
