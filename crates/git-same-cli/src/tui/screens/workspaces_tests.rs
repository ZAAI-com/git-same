use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::sync::mpsc::error::TryRecvError;

#[test]
fn wrap_comma_separated_values_wraps_and_preserves_order() {
    let values = vec![
        "CommitBook".to_string(),
        "GenAI-Wednesday".to_string(),
        "M-com".to_string(),
        "Manuel-Forks".to_string(),
    ];

    let lines = wrap_comma_separated_values(&values, 20);
    assert!(lines.len() > 1);
    assert_eq!(lines.join(", "), values.join(", "));
}

#[test]
fn wrap_comma_separated_values_empty_means_all() {
    let lines = wrap_comma_separated_values(&[], 20);
    assert_eq!(lines, vec!["all".to_string()]);
}

fn build_workspace_app(default_workspace: Option<&str>) -> App {
    let config = Config {
        default_workspace: default_workspace.map(ToString::to_string),
        ..Config::default()
    };

    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(config, vec![ws.clone()], false);
    app.screen = Screen::Workspaces;
    app.workspace_index = 0;
    app.active_workspace = Some(ws);
    app
}

#[tokio::test]
async fn workspace_key_f_opens_folder_for_selected_workspace() {
    let mut app = build_workspace_app(None);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let _ = take_open_workspace_folder_call_count();

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert_eq!(take_open_workspace_folder_call_count(), 1);
}

#[tokio::test]
async fn workspace_key_c_toggles_config_expansion() {
    let mut app = build_workspace_app(None);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert_eq!(app.workspace_pane, WorkspacePane::Right);
    assert!(app.settings_config_expanded);

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert!(!app.settings_config_expanded);
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
}

#[tokio::test]
async fn workspace_left_right_controls_panel_focus_and_list_movement() {
    let config = Config::default();
    let ws1 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws1"));
    let ws2 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws2"));
    let mut app = App::new(config, vec![ws1.clone(), ws2], false);
    app.screen = Screen::Workspaces;
    app.workspace_index = 0;
    app.active_workspace = Some(ws1);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
        &tx,
    )
    .await;
    assert_eq!(app.workspace_pane, WorkspacePane::Right);

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
        &tx,
    )
    .await;
    assert_eq!(app.workspace_index, 0);

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Left, KeyModifiers::NONE),
        &tx,
    )
    .await;
    assert_eq!(app.workspace_pane, WorkspacePane::Left);

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
        &tx,
    )
    .await;
    assert_eq!(app.workspace_index, 1);
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
}

#[tokio::test]
async fn workspace_key_o_is_noop() {
    let mut app = build_workspace_app(None);
    let before_index = app.workspace_index;
    let before_scroll = app.workspace_detail_scroll;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let _ = take_open_workspace_folder_call_count();

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert_eq!(app.workspace_index, before_index);
    assert_eq!(app.workspace_detail_scroll, before_scroll);
    assert_eq!(take_open_workspace_folder_call_count(), 0);
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
}

#[tokio::test]
async fn workspace_enter_selects_workspace_even_if_active() {
    let mut app = build_workspace_app(None);
    app.settings_config_expanded = true;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert_eq!(app.screen, Screen::Dashboard);
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
}

#[tokio::test]
async fn workspace_key_d_does_not_clear_when_already_default() {
    // The tilde_collapse_path of /tmp/test-ws should be "/tmp/test-ws" (no ~ replacement)
    let mut app = build_workspace_app(Some("/tmp/test-ws"));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
        &tx,
    )
    .await;

    assert_eq!(
        app.config.default_workspace.as_deref(),
        Some("/tmp/test-ws")
    );
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
}

fn render_output(app: &App) -> String {
    let backend = ratatui::backend::TestBackend::new(110, 32);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| render(app, frame)).unwrap();

    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            text.push_str(buffer[(x, y)].symbol());
        }
        text.push('\n');
    }
    text
}

#[test]
fn render_shows_a_failed_action() {
    let mut app = build_workspace_app(None);
    assert!(!render_output(&app).contains("Error:"));

    // What [e] sets when the provider cannot be authenticated.
    app.error_message = Some("Cannot edit organizations: not logged in".to_string());
    assert!(render_output(&app).contains("Error: Cannot edit organizations: not logged in"));
}

use crate::tui::app::{Operation, OperationState};

fn discovering(operation: Operation) -> OperationState {
    OperationState::Discovering {
        operation,
        message: "Discovering".to_string(),
    }
}

fn running(operation: Operation) -> OperationState {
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

/// Both states a sync is in while it works: discovery, then clone and fetch.
fn sync_states() -> [OperationState; 2] {
    [discovering(Operation::Sync), running(Operation::Sync)]
}

async fn press(app: &mut App, code: KeyCode) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    handle_key(app, KeyEvent::new(code, KeyModifiers::NONE), &tx).await;
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
}

#[tokio::test]
async fn workspace_key_e_is_refused_while_that_workspace_syncs() {
    for state in sync_states() {
        let mut app = build_workspace_app(None);
        app.operation_state = state;

        press(&mut app, KeyCode::Char('e')).await;

        assert_eq!(app.screen, Screen::Workspaces, "the picker must not open");
        assert!(app.setup_state.is_none());
        let message = app.error_message.as_deref().unwrap_or_default();
        assert!(message.contains("syncing"), "{message}");
    }
}

#[test]
fn only_the_syncing_workspace_is_locked_for_org_edits() {
    let mut app = build_workspace_app(None);
    let active = app.active_workspace.clone().unwrap();
    let other = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/other-ws"));
    assert!(!is_being_synced(&app, &active), "no sync is running");

    for state in sync_states() {
        app.operation_state = state;
        assert!(is_being_synced(&app, &active));
        assert!(
            !is_being_synced(&app, &other),
            "a sync only holds the orgs of the active workspace"
        );
    }

    // A status scan reads the disk, not the org selection.
    for state in [discovering(Operation::Status), running(Operation::Status)] {
        app.operation_state = state;
        assert!(!is_being_synced(&app, &active));
    }
}

/// Two workspaces, the first one active, the cursor on the second.
fn app_with_second_workspace_selected() -> (App, WorkspaceConfig, WorkspaceConfig) {
    let mut app = build_workspace_app(None);
    let active = app.active_workspace.clone().unwrap();
    let other = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/other-ws"));
    app.workspaces.push(other.clone());
    app.workspace_index = 1;
    (app, active, other)
}

#[tokio::test]
async fn workspace_enter_cannot_leave_a_syncing_workspace() {
    for state in sync_states() {
        let (mut app, active, _other) = app_with_second_workspace_selected();
        app.operation_state = state;

        press(&mut app, KeyCode::Enter).await;

        assert_eq!(app.screen, Screen::Workspaces);
        assert_eq!(
            app.active_workspace.as_ref().map(|ws| &ws.root_path),
            Some(&active.root_path),
            "the sync reports to the active workspace, so it must stay"
        );
        let message = app.error_message.as_deref().unwrap_or_default();
        assert!(message.contains("sync is running"), "{message}");
    }
}

#[tokio::test]
async fn workspace_enter_switches_when_no_sync_runs() {
    // A status scan does not pin the workspace.
    for state in [OperationState::Idle, running(Operation::Status)] {
        let (mut app, _active, other) = app_with_second_workspace_selected();
        app.operation_state = state;

        press(&mut app, KeyCode::Enter).await;

        assert_eq!(app.screen, Screen::Dashboard);
        assert_eq!(
            app.active_workspace.as_ref().map(|ws| &ws.root_path),
            Some(&other.root_path)
        );
        assert!(app.error_message.is_none());
    }
}

#[tokio::test]
async fn workspace_enter_reopens_the_syncing_workspace() {
    let (mut app, active, _other) = app_with_second_workspace_selected();
    app.workspace_index = 0;
    app.operation_state = running(Operation::Sync);
    // What the running sync discovered.
    app.all_repos = vec![git_same_core::types::OwnedRepo::new(
        "acme",
        git_same_core::types::Repo::test("rocket", "acme"),
    )];

    press(&mut app, KeyCode::Enter).await;

    assert_eq!(app.screen, Screen::Dashboard);
    assert_eq!(
        app.active_workspace.as_ref().map(|ws| &ws.root_path),
        Some(&active.root_path)
    );
    assert!(app.error_message.is_none());
    assert_eq!(
        app.all_repos.len(),
        1,
        "the dashboard keeps the totals of the sync that is still running"
    );
}

#[tokio::test]
async fn workspace_key_e_starts_authenticating_and_returns_at_once() {
    let mut app = build_workspace_app(None);
    let root = app.workspaces[0].root_path.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let key = KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE);

    handle_key(&mut app, key, &tx).await;

    // Nothing was awaited: the picker is not open yet, the request is noted.
    assert_eq!(app.screen, Screen::Workspaces);
    assert!(app.setup_state.is_none());
    assert_eq!(app.org_edit_auth.as_deref(), Some(root.as_path()));

    // A second [e] while the first is in flight starts nothing new.
    handle_key(&mut app, key, &tx).await;

    let answer = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("the background authentication reports back")
        .expect("backend event");
    match answer {
        AppEvent::Backend(BackendMessage::OrgEditAuth {
            request,
            root: for_root,
            result,
        }) => {
            assert_eq!(request, app.org_edit_request);
            assert_eq!(for_root, root);
            assert!(result.is_ok());
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), rx.recv())
            .await
            .is_err(),
        "one request, one answer"
    );
}

#[tokio::test]
async fn workspace_key_e_on_another_workspace_replaces_the_pending_request() {
    let (mut app, first, second) = app_with_second_workspace_selected();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let key = KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE);

    // [e] on the first workspace, then on the second before the answer is in.
    app.workspace_index = 0;
    handle_key(&mut app, key, &tx).await;
    assert_eq!(
        app.org_edit_auth.as_deref(),
        Some(first.root_path.as_path())
    );
    app.workspace_index = 1;
    handle_key(&mut app, key, &tx).await;
    assert_eq!(
        app.org_edit_auth.as_deref(),
        Some(second.root_path.as_path()),
        "the workspace asked for last is the one that opens"
    );

    // Both checks answer. The one for the first workspace is handled first.
    let mut answers = Vec::new();
    for _ in 0..2 {
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .expect("the background authentication reports back")
            .expect("backend event");
        let for_first = matches!(
            &event,
            AppEvent::Backend(BackendMessage::OrgEditAuth { root, .. }) if *root == first.root_path
        );
        answers.push((!for_first, event));
    }
    answers.sort_by_key(|(for_second, _)| *for_second);
    assert_eq!(
        answers.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
        [false, true]
    );
    let mut answers = answers.into_iter().map(|(_, event)| event);

    crate::tui::handler::handle_event(&mut app, answers.next().unwrap(), &tx).await;
    assert!(app.setup_state.is_none(), "the replaced request is dropped");
    assert_eq!(app.screen, Screen::Workspaces);

    crate::tui::handler::handle_event(&mut app, answers.next().unwrap(), &tx).await;
    assert_eq!(app.screen, Screen::WorkspaceSetup);
    assert!(app.setup_state.is_some());
    assert!(app.org_edit_auth.is_none());
}

#[test]
fn render_shows_an_org_edit_that_is_authenticating() {
    let mut app = build_workspace_app(None);
    assert!(!render_output(&app).contains("Authenticating"));

    app.org_edit_auth = Some(app.workspaces[0].root_path.clone());
    assert!(render_output(&app).contains("Authenticating..."));

    // A failure is the more important line.
    app.error_message = Some("gh is not installed".to_string());
    let output = render_output(&app);
    assert!(output.contains("Error: gh is not installed"));
    assert!(!output.contains("Authenticating"));
}
