use super::*;
use crate::tui::app::{Operation, Screen};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use git_same_core::config::{Config, WorkspaceConfig};
use git_same_core::types::OpSummary;
use tokio::sync::mpsc::unbounded_channel;

fn build_app() -> App {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test-ws"));
    let mut app = App::new(Config::default(), vec![ws], false);
    app.screen = Screen::Sync;
    app.screen_stack = vec![Screen::Dashboard];
    app
}

#[test]
fn sync_key_p_hides_progress_popup() {
    let mut app = build_app();
    let (tx, _rx) = unbounded_channel();
    app.scroll_offset = 5;

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE),
        &tx,
    );

    assert_eq!(app.screen, Screen::Dashboard);
    assert_eq!(app.scroll_offset, 5);
}

#[tokio::test]
async fn sync_key_s_starts_sync() {
    let mut app = build_app();
    let (tx, _rx) = unbounded_channel();

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
        &tx,
    );

    assert_eq!(app.screen, Screen::Sync);
    assert!(matches!(
        app.operation_state,
        OperationState::Discovering {
            operation: Operation::Sync,
            ..
        }
    ));
}

#[test]
fn right_arrow_cycles_finished_filter() {
    let mut app = build_app();
    let (tx, _rx) = unbounded_channel();
    app.operation_state = OperationState::Finished {
        operation: Operation::Sync,
        summary: OpSummary {
            success: 1,
            failed: 0,
            skipped: 0,
        },
        with_updates: 0,
        cloned: 0,
        synced: 1,
        total_new_commits: 0,
        duration_secs: 1.0,
    };
    app.log_filter = LogFilter::All;

    handle_key(
        &mut app,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
        &tx,
    );

    assert_eq!(app.log_filter, LogFilter::Updated);
}

fn render_output(app: &App) -> String {
    let backend = ratatui::backend::TestBackend::new(140, 40);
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
fn render_shows_an_error_in_place_of_the_action_hints() {
    let mut app = build_app();
    let output = render_output(&app);
    assert!(output.contains("Start Sync"));
    assert!(!output.contains("Error:"));

    // What a `last_synced` stamp that could not be written leaves behind.
    app.error_message = Some("Could not record the last sync: busy".to_string());
    let output = render_output(&app);
    assert!(output.contains("Error: Could not record the last sync: busy"));
    assert!(!output.contains("Start Sync"));
}
