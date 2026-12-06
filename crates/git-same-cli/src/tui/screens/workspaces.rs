//! Workspace screen: two-pane layout with workspace list (left) and detail (right).
//!
//! Left sidebar lists all workspaces plus a "Create New Workspace" entry.
//! Right panel shows detail for the selected workspace or a create prompt.

use chrono::{DateTime, Utc};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph},
    Frame,
};

use crossterm::event::{KeyCode, KeyEvent};
use tokio::sync::mpsc::UnboundedSender;

#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::banner::render_banner;
use crate::setup::state::SetupState;
use crate::tui::app::{App, Screen, WorkspacePane};
use crate::tui::event::{AppEvent, BackendMessage};
use git_same_core::config::{
    with_config_lock, Config, SyncMode, WorkspaceConfig, WorkspaceManager,
};

#[cfg(test)]
static OPEN_WORKSPACE_FOLDER_CALLS: AtomicUsize = AtomicUsize::new(0);

// ── Key handler ─────────────────────────────────────────────────────────────

pub async fn handle_key(app: &mut App, key: KeyEvent, backend_tx: &UnboundedSender<AppEvent>) {
    let num_ws = app.workspaces.len();
    let total_entries = num_ws + 1; // workspaces + "Create New Workspace"

    match key.code {
        KeyCode::Left => {
            app.workspace_pane = WorkspacePane::Left;
        }
        KeyCode::Right => {
            app.workspace_pane = WorkspacePane::Right;
        }
        KeyCode::Tab => {
            app.workspace_pane = match app.workspace_pane {
                WorkspacePane::Left => WorkspacePane::Right,
                WorkspacePane::Right => WorkspacePane::Left,
            };
        }
        // Right pane: scroll detail when config is expanded
        KeyCode::Down
            if app.workspace_pane == WorkspacePane::Right && app.settings_config_expanded =>
        {
            app.workspace_detail_scroll = app.workspace_detail_scroll.saturating_add(1);
        }
        KeyCode::Up
            if app.workspace_pane == WorkspacePane::Right && app.settings_config_expanded =>
        {
            app.workspace_detail_scroll = app.workspace_detail_scroll.saturating_sub(1);
        }
        // Left pane: navigate workspace list
        KeyCode::Down if app.workspace_pane == WorkspacePane::Left && total_entries > 0 => {
            app.workspace_index = (app.workspace_index + 1) % total_entries;
            app.settings_config_expanded = false;
            app.workspace_detail_scroll = 0;
        }
        KeyCode::Up if app.workspace_pane == WorkspacePane::Left && total_entries > 0 => {
            app.workspace_index = (app.workspace_index + total_entries - 1) % total_entries;
            app.settings_config_expanded = false;
            app.workspace_detail_scroll = 0;
        }
        KeyCode::Enter => {
            if leaves_syncing_workspace(app, app.workspace_index) {
                app.error_message =
                    Some("Cannot switch workspaces while a sync is running".to_string());
            } else if app.workspace_index < num_ws {
                // Select workspace and go to dashboard
                app.select_workspace(app.workspace_index);
                app.screen = Screen::Dashboard;
                app.screen_stack.clear();
            } else {
                // "Create New Workspace" entry
                let default_path = std::env::current_dir()
                    .map(|p| crate::setup::state::tilde_collapse(&p.to_string_lossy()))
                    .unwrap_or_else(|_| "~/Git-Same/GitHub".to_string());
                app.setup_state = Some(SetupState::new(&default_path));
                app.navigate_to(Screen::WorkspaceSetup);
            }
        }
        KeyCode::Char('c') if app.workspace_index < num_ws => {
            app.workspace_pane = WorkspacePane::Right;
            app.settings_config_expanded = !app.settings_config_expanded;
            app.workspace_detail_scroll = 0;
        }
        KeyCode::Char('n') => {
            // Shortcut to create workspace
            let default_path = std::env::current_dir()
                .map(|p| crate::setup::state::tilde_collapse(&p.to_string_lossy()))
                .unwrap_or_else(|_| "~/Git-Same/GitHub".to_string());
            app.setup_state = Some(SetupState::new(&default_path));
            app.navigate_to(Screen::WorkspaceSetup);
        }
        KeyCode::Char('d') if app.workspace_index < num_ws => {
            // Set default workspace
            if let Some(ws) = app.workspaces.get(app.workspace_index) {
                let ws_path = git_same_core::config::workspace::tilde_collapse_path(&ws.root_path);
                let current_default = app.config.default_workspace.as_deref();
                if current_default == Some(ws_path.as_str()) {
                    // Already default, do nothing
                    return;
                }
                let new_default = Some(ws_path);
                let tx = backend_tx.clone();
                let default_clone = new_default.clone();
                // Blocking: the write waits for the config lock.
                tokio::task::spawn_blocking(move || {
                    let saved = with_config_lock(|| {
                        Config::save_default_workspace(default_clone.as_deref())
                    });
                    match saved {
                        Ok(()) => {
                            let _ = tx.send(AppEvent::Backend(
                                BackendMessage::DefaultWorkspaceUpdated(default_clone),
                            ));
                        }
                        Err(e) => {
                            let _ = tx.send(AppEvent::Backend(
                                BackendMessage::DefaultWorkspaceError(format!("{}", e)),
                            ));
                        }
                    }
                });
            }
        }
        KeyCode::Char('e') if app.workspace_index < num_ws => {
            if let Some(ws) = app.workspaces.get(app.workspace_index).cloned() {
                if is_being_synced(app, &ws) {
                    app.error_message = Some(
                        "Cannot edit organizations while this workspace is syncing".to_string(),
                    );
                } else if app.org_edit_auth.as_deref() != Some(ws.root_path.as_path()) {
                    // The picker opens when the authentication is back
                    // (`BackendMessage::OrgEditAuth`); until then the bottom
                    // line says so and every key still works. Asking again
                    // (for another workspace, or after Esc) replaces the
                    // request: the answer to an older number is dropped.
                    app.org_edit_auth = Some(ws.root_path.clone());
                    app.org_edit_request += 1;
                    crate::tui::backend::spawn_org_edit_auth(
                        ws,
                        app.org_edit_request,
                        backend_tx.clone(),
                    );
                }
            }
        }
        KeyCode::Char('f') if app.workspace_index < num_ws => {
            // Open workspace folder
            if let Some(ws) = app.workspaces.get(app.workspace_index) {
                let path = ws.expanded_base_path();
                open_workspace_folder(&path);
            }
        }
        _ => {}
    }
}

/// Whether selecting the workspace at `index` would switch away from one
/// that is syncing.
///
/// A sync reports its progress, its history entry and its `last_synced`
/// stamp to the active workspace, so the workspace it started on has to stay
/// active until it is done.
fn leaves_syncing_workspace(app: &App, index: usize) -> bool {
    let Some(target) = app.workspaces.get(index) else {
        return false;
    };
    app.sync_in_progress()
        && app
            .active_workspace
            .as_ref()
            .is_some_and(|active| active.root_path != target.root_path)
}

/// Whether a running sync is working on this workspace.
///
/// That sync holds the orgs it started with: it would finish on the old
/// selection, and its discovery result would put a deselected org back on the
/// dashboard and into the discovery cache after the edit had cleared both.
fn is_being_synced(app: &App, ws: &WorkspaceConfig) -> bool {
    app.sync_in_progress()
        && app
            .active_workspace
            .as_ref()
            .is_some_and(|active| active.root_path == ws.root_path)
}

#[cfg(all(not(test), target_os = "macos"))]
fn open_workspace_folder(path: &std::path::Path) {
    let _ = std::process::Command::new("open").arg(path).spawn();
}

#[cfg(all(not(test), target_os = "linux"))]
fn open_workspace_folder(path: &std::path::Path) {
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

#[cfg(all(not(test), target_os = "windows"))]
fn open_workspace_folder(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

#[cfg(all(
    not(test),
    not(any(target_os = "macos", target_os = "linux", target_os = "windows"))
))]
fn open_workspace_folder(_path: &std::path::Path) {}

#[cfg(test)]
fn open_workspace_folder(_path: &std::path::Path) {
    OPEN_WORKSPACE_FOLDER_CALLS.fetch_add(1, Ordering::SeqCst);
}

#[cfg(test)]
fn take_open_workspace_folder_call_count() -> usize {
    OPEN_WORKSPACE_FOLDER_CALLS.swap(0, Ordering::SeqCst)
}

// ── Render ──────────────────────────────────────────────────────────────────

pub fn render(app: &App, frame: &mut Frame) {
    let chunks = Layout::vertical([
        Constraint::Length(6), // Banner
        Constraint::Length(3), // Title
        Constraint::Min(5),    // Content (two panes)
        Constraint::Length(2), // Bottom actions (2 lines)
    ])
    .split(frame.area());

    render_banner(frame, chunks[0]);

    // Title
    let title = Paragraph::new(Line::from(vec![Span::styled(
        " Workspaces ",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    )
    .centered();
    frame.render_widget(title, chunks[1]);

    // Two-pane split
    let panes = Layout::horizontal([Constraint::Percentage(25), Constraint::Percentage(75)])
        .split(chunks[2]);

    render_workspace_nav(app, frame, panes[0]);

    if app.workspace_index < app.workspaces.len() {
        if let Some(ws) = app.workspaces.get(app.workspace_index) {
            render_workspace_detail(app, ws, frame, panes[1]);
        }
    } else {
        render_create_workspace_detail(frame, panes[1]);
    }

    render_bottom_actions(app, frame, chunks[3]);
}

fn render_workspace_nav(app: &App, frame: &mut Frame, area: Rect) {
    let dim = Style::default().fg(Color::DarkGray);
    let mut items: Vec<ListItem> = Vec::new();

    if app.workspaces.is_empty() {
        items.push(ListItem::new(Line::from(Span::styled(
            "    (no workspaces)",
            dim,
        ))));
    }

    if !app.workspaces.is_empty() {
        items.push(ListItem::new(Line::from("")));
    }

    for (i, ws) in app.workspaces.iter().enumerate() {
        let selected = app.workspace_index == i;
        let is_active = app
            .active_workspace
            .as_ref()
            .map(|aw| aw.root_path == ws.root_path)
            .unwrap_or(false);
        let ws_path = git_same_core::config::workspace::tilde_collapse_path(&ws.root_path);
        let is_default = app.config.default_workspace.as_deref() == Some(ws_path.as_str());

        let folder_name = ws
            .root_path
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or(ws_path.as_str());

        let (marker, style) = if selected {
            (
                ">",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            (" ", Style::default())
        };

        let mut spans = vec![
            Span::styled(format!("  {} ", marker), style),
            Span::styled(folder_name.to_string(), style),
        ];

        if is_active {
            spans.push(Span::styled(
                " \u{25CF}",
                Style::default()
                    .fg(Color::Rgb(21, 128, 61))
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if is_default {
            spans.push(Span::styled(
                " (default)",
                Style::default().fg(Color::Rgb(21, 128, 61)),
            ));
        }

        items.push(ListItem::new(Line::from(spans)));
    }

    // Spacer before Create entry
    if !app.workspaces.is_empty() {
        items.push(ListItem::new(Line::from("")));
    }

    // "Create New Workspace" entry
    let create_selected = app.workspace_index == app.workspaces.len();
    let (create_marker, create_style) = if create_selected {
        (
            ">",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        (" ", Style::default().fg(Color::Rgb(21, 128, 61)))
    };
    items.push(ListItem::new(Line::from(vec![
        Span::styled(format!("  {} ", create_marker), create_style),
        Span::styled("Create New Workspace [n]", create_style),
    ])));

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(list, area);
}

fn render_workspace_detail(app: &App, ws: &WorkspaceConfig, frame: &mut Frame, area: Rect) {
    let dim = Style::default().fg(Color::DarkGray);
    let section_style = Style::default()
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);
    let val_style = Style::default().fg(Color::White);
    let key_style = Style::default()
        .fg(Color::Rgb(37, 99, 235))
        .add_modifier(Modifier::BOLD);

    let ws_tilde_path = git_same_core::config::workspace::tilde_collapse_path(&ws.root_path);

    let is_default = app
        .config
        .default_workspace
        .as_deref()
        .map(|d| d == ws_tilde_path)
        .unwrap_or(false);

    let is_active = app
        .active_workspace
        .as_ref()
        .map(|aw| aw.root_path == ws.root_path)
        .unwrap_or(false);

    let full_path = ws.root_path.display().to_string();

    let config_file = WorkspaceManager::dot_dir(&ws.root_path)
        .join("config.toml")
        .display()
        .to_string();

    let cache_file = WorkspaceManager::cache_path(&ws.root_path)
        .display()
        .to_string();

    let username = if ws.username.is_empty() {
        "\u{2014}".to_string()
    } else {
        ws.username.clone()
    };

    let sync_mode = ws
        .sync_mode
        .map(sync_mode_name)
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("{} (global default)", sync_mode_name(app.config.sync_mode)));

    let concurrency = ws
        .concurrency
        .map(|c| c.to_string())
        .unwrap_or_else(|| format!("{} (global default)", app.config.concurrency));

    let (last_synced_relative, last_synced_absolute) =
        format_last_synced(ws.last_synced.as_deref());

    let default_label = if is_default { "Yes" } else { "No" };
    let active_label = if is_active { "Yes" } else { "No" };

    let folder_name_owned = ws
        .root_path
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or(ws_tilde_path.as_str())
        .to_string();

    let mut lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  Workspace: {}", folder_name_owned),
            section_style,
        )),
        Line::from(""),
    ];

    lines.push(detail_row_with_hint(
        area,
        "Active",
        active_label,
        Some(("[Enter]", "Select Workspace")),
        dim,
        val_style,
        key_style,
    ));
    lines.push(detail_row_with_hint(
        area,
        "Default",
        default_label,
        if is_default {
            None
        } else {
            Some(("[d]", "Set default"))
        },
        dim,
        val_style,
        key_style,
    ));
    lines.push(Line::from(vec![
        Span::styled(format!("    {:<14}", "Provider"), dim),
        Span::styled(ws.provider.kind.display_name().to_string(), val_style),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("  Paths", section_style)));
    lines.push(Line::from(""));
    lines.push(detail_row_with_hint(
        area,
        "Path",
        &ws_tilde_path,
        None,
        dim,
        val_style,
        key_style,
    ));
    lines.push(detail_row_with_hint(
        area,
        "Full path",
        &full_path,
        Some(("[f]", "Open Finder Folder")),
        dim,
        val_style,
        key_style,
    ));
    lines.push(detail_row_with_hint(
        area,
        "Config",
        &config_file,
        None,
        dim,
        val_style,
        key_style,
    ));
    lines.push(Line::from(vec![
        Span::styled(format!("    {:<14}", "Cache file"), dim),
        Span::styled(cache_file, val_style),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("  Sync", section_style)));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(format!("    {:<14}", "Sync mode"), dim),
        Span::styled(sync_mode, val_style),
    ]));
    lines.push(Line::from(vec![
        Span::styled(format!("    {:<14}", "Concurrency"), dim),
        Span::styled(concurrency, val_style),
    ]));
    lines.push(Line::from(vec![
        Span::styled(format!("    {:<14}", "Last synced"), dim),
        Span::styled(last_synced_relative, val_style),
    ]));
    if let Some(absolute) = last_synced_absolute {
        lines.push(Line::from(vec![
            Span::styled(format!("    {:<14}", ""), dim),
            Span::styled(absolute, val_style),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(section_line_with_hint(
        area,
        "Account",
        "[e]",
        "Edit organizations",
        section_style,
        dim,
        key_style,
    ));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(format!("    {:<14}", "Username"), dim),
        Span::styled(username, val_style),
    ]));
    let org_lines = wrap_comma_separated_values(&ws.orgs, field_value_width(area, 14));
    if let Some((first, rest)) = org_lines.split_first() {
        lines.push(Line::from(vec![
            Span::styled(format!("    {:<14}", "Organizations"), dim),
            Span::styled(first.as_str(), val_style),
        ]));
        for line in rest {
            lines.push(Line::from(vec![
                Span::styled(format!("    {:<14}", ""), dim),
                Span::styled(line.as_str(), val_style),
            ]));
        }
    }

    // Config content section (collapsible)
    lines.push(Line::from(""));
    if app.settings_config_expanded {
        lines.push(section_line_with_hint(
            area,
            "\u{25BC} Config",
            "[c]",
            "Collapse config file",
            section_style,
            dim,
            key_style,
        ));
        lines.push(Line::from(""));
        match ws.to_toml() {
            Ok(toml) => {
                for toml_line in toml.lines() {
                    lines.push(Line::from(Span::styled(format!("    {}", toml_line), dim)));
                }
            }
            Err(_) => {
                lines.push(Line::from(Span::styled(
                    "    (failed to serialize config)",
                    dim,
                )));
            }
        }
    } else {
        lines.push(section_line_with_hint(
            area,
            "\u{25B6} Config",
            "[c]",
            "Expand config file",
            section_style,
            dim,
            key_style,
        ));
    }

    let content = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray)),
        )
        .scroll((app.workspace_detail_scroll, 0));
    frame.render_widget(content, area);
}

fn sync_mode_name(mode: SyncMode) -> &'static str {
    match mode {
        SyncMode::Fetch => "fetch",
        SyncMode::Pull => "pull",
    }
}

fn detail_row_with_hint(
    area: Rect,
    label: &str,
    value: &str,
    hint: Option<(&str, &str)>,
    dim: Style,
    val_style: Style,
    key_style: Style,
) -> Line<'static> {
    let right_padding = 2usize;
    let label_text = format!("    {:<14}", label);
    let mut spans = vec![
        Span::styled(label_text.clone(), dim),
        Span::styled(value.to_string(), val_style),
    ];

    if let Some((hint_key, hint_label)) = hint {
        let content_width = area.width.saturating_sub(2) as usize;
        let left_width = label_text.chars().count() + value.chars().count();
        let hint_width = hint_key.chars().count() + 1 + hint_label.chars().count() + right_padding;
        let gap = content_width.saturating_sub(left_width + hint_width).max(1);

        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(hint_key.to_string(), key_style));
        spans.push(Span::styled(format!(" {}", hint_label), dim));
        spans.push(Span::raw(" ".repeat(right_padding)));
    }

    Line::from(spans)
}

fn section_line_with_hint(
    area: Rect,
    section: &str,
    hint_key: &str,
    hint_label: &str,
    section_style: Style,
    dim: Style,
    key_style: Style,
) -> Line<'static> {
    let right_padding = 2usize;
    let section_text = format!("  {}", section);
    let content_width = area.width.saturating_sub(2) as usize;
    let left_width = section_text.chars().count();
    let hint_width = hint_key.chars().count() + 1 + hint_label.chars().count() + right_padding;
    let gap = content_width.saturating_sub(left_width + hint_width).max(1);

    Line::from(vec![
        Span::styled(section_text, section_style),
        Span::raw(" ".repeat(gap)),
        Span::styled(hint_key.to_string(), key_style),
        Span::styled(format!(" {}", hint_label), dim),
        Span::raw(" ".repeat(right_padding)),
    ])
}

fn format_last_synced(raw: Option<&str>) -> (String, Option<String>) {
    let Some(raw) = raw else {
        return ("never".to_string(), None);
    };

    match DateTime::parse_from_rfc3339(raw) {
        Ok(dt) => {
            let absolute = dt.format("%Y-%m-%d %H:%M:%S").to_string();
            let duration = Utc::now().signed_duration_since(dt);
            let relative = if duration.num_days() > 30 {
                format!("about {}mo ago", duration.num_days() / 30)
            } else if duration.num_days() > 0 {
                format!("about {}d ago", duration.num_days())
            } else if duration.num_hours() > 0 {
                format!("about {}h ago", duration.num_hours())
            } else if duration.num_minutes() > 0 {
                format!("about {} min ago", duration.num_minutes())
            } else {
                "just now".to_string()
            };
            (relative, Some(absolute))
        }
        Err(_) => (raw.to_string(), None),
    }
}

fn field_value_width(area: Rect, label_width: usize) -> usize {
    let content_width = area.width.saturating_sub(2) as usize;
    let prefix_width = 4 + label_width;
    content_width.saturating_sub(prefix_width).max(16)
}

fn wrap_comma_separated_values(values: &[String], max_width: usize) -> Vec<String> {
    if values.is_empty() {
        return vec!["all".to_string()];
    }

    let mut lines = Vec::new();
    let mut current = String::new();

    for value in values {
        if current.is_empty() {
            current.push_str(value);
            continue;
        }

        if current.len() + 2 + value.len() <= max_width {
            current.push_str(", ");
            current.push_str(value);
        } else {
            lines.push(current);
            current = value.clone();
        }
    }

    if !current.is_empty() {
        lines.push(current);
    }

    lines
}

fn render_create_workspace_detail(frame: &mut Frame, area: Rect) {
    let dim = Style::default().fg(Color::DarkGray);
    let section_style = Style::default()
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);
    let key_style = Style::default()
        .fg(Color::Rgb(37, 99, 235))
        .add_modifier(Modifier::BOLD);

    let lines = vec![
        Line::from(""),
        section_line_with_hint(
            area,
            "New Workspace",
            "[n]",
            "Create New Workspace",
            section_style,
            dim,
            key_style,
        ),
        Line::from(""),
        Line::from(Span::styled(
            "    Press Enter to launch the Setup Wizard",
            dim,
        )),
        Line::from(Span::styled("    and configure a new workspace.", dim)),
        Line::from(""),
        Line::from(Span::styled("    The wizard will guide you through:", dim)),
        Line::from(Span::styled(
            "      \u{2022} Choosing a base directory",
            dim,
        )),
        Line::from(Span::styled(
            "      \u{2022} Connecting to a provider (GitHub)",
            dim,
        )),
        Line::from(Span::styled(
            "      \u{2022} Selecting organizations to sync",
            dim,
        )),
    ];

    let content = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(content, area);
}

fn render_bottom_actions(app: &App, frame: &mut Frame, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(1), // Actions
        Constraint::Length(1), // Navigation
    ])
    .split(area);

    let dim = Style::default().fg(Color::DarkGray);
    let key_style = Style::default()
        .fg(Color::Rgb(37, 99, 235))
        .add_modifier(Modifier::BOLD);

    // Line 1: blank (action hints are shown inline in the right panel) unless
    // an action failed, e.g. [e] could not authenticate (any key clears it),
    // or [e] is still authenticating.
    let actions = match (&app.error_message, &app.org_edit_auth) {
        (Some(message), _) => Paragraph::new(Line::from(Span::styled(
            format!(" Error: {}", message),
            Style::default().fg(Color::Red),
        ))),
        (None, Some(_)) => Paragraph::new(Line::from(Span::styled(
            " Authenticating...",
            Style::default().fg(Color::Yellow),
        ))),
        (None, None) => Paragraph::new(Line::from("")),
    };

    // Line 2: Navigation, left (quit, back) and right (arrows)
    let nav_cols =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(rows[1]);

    let left_spans = vec![
        Span::raw(" "),
        Span::styled("[q]", key_style),
        Span::styled(" Quit", dim),
        Span::raw("   "),
        Span::styled("[Esc]", key_style),
        Span::styled(" Back", dim),
    ];

    let right_spans = if app.workspace_pane == WorkspacePane::Right
        && app.workspace_index < app.workspaces.len()
        && app.settings_config_expanded
    {
        vec![
            Span::styled("[\u{2190}]", key_style),
            Span::raw(" "),
            Span::styled("[\u{2192}]", key_style),
            Span::styled(" Panel", dim),
            Span::raw("   "),
            Span::styled("[\u{2191}]", key_style),
            Span::raw(" "),
            Span::styled("[\u{2193}]", key_style),
            Span::styled(" Scroll", dim),
            Span::raw("   "),
            Span::styled("[c]", key_style),
            Span::styled(" Collapse", dim),
            Span::raw("  "),
        ]
    } else if app.workspace_pane == WorkspacePane::Left {
        vec![
            Span::styled("[\u{2190}]", key_style),
            Span::raw(" "),
            Span::styled("[\u{2192}]", key_style),
            Span::styled(" Panel", dim),
            Span::raw("   "),
            Span::styled("[\u{2191}]", key_style),
            Span::raw(" "),
            Span::styled("[\u{2193}]", key_style),
            Span::styled(" Move", dim),
            Span::raw("   "),
            Span::styled("[Enter]", key_style),
            Span::styled(" Select", dim),
            Span::raw("  "),
        ]
    } else {
        vec![
            Span::styled("[\u{2190}]", key_style),
            Span::raw(" "),
            Span::styled("[\u{2192}]", key_style),
            Span::styled(" Panel", dim),
            Span::raw("   "),
            Span::styled("[c]", key_style),
            Span::styled(" Expand", dim),
            Span::raw("   "),
            Span::styled("[Enter]", key_style),
            Span::styled(" Select", dim),
            Span::raw("  "),
        ]
    };

    frame.render_widget(actions, rows[0]);
    frame.render_widget(Paragraph::new(vec![Line::from(left_spans)]), nav_cols[0]);
    frame.render_widget(
        Paragraph::new(vec![Line::from(right_spans)]).right_aligned(),
        nav_cols[1],
    );
}

#[cfg(test)]
#[path = "workspaces_tests.rs"]
mod tests;
