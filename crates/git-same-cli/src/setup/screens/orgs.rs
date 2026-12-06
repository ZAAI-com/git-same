//! Step 3: Organization selection screen with summary and proportional bars.

use crate::setup::state::SetupState;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

pub fn render(state: &SetupState, frame: &mut Frame, area: Rect) {
    let mut lines: Vec<Line> = Vec::new();

    // Title
    let selected_count = state.orgs.iter().filter(|o| o.selected).count();
    let total_repos: usize = state.orgs.iter().map(|o| o.repo_count).sum();
    let selected_repos: usize = state
        .orgs
        .iter()
        .filter(|o| o.selected)
        .map(|o| o.repo_count)
        .sum();

    let title = if state.is_org_edit() {
        format!("  Select organizations to sync into {}", state.base_path)
    } else {
        "  Select organizations to sync".to_string()
    };
    lines.push(Line::from(Span::styled(
        title,
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));

    if !state.orgs.is_empty() {
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {} of {} selected", selected_count, state.orgs.len()),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled("  \u{00b7}  ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{} repos", selected_repos),
                Style::default().fg(Color::Rgb(21, 128, 61)),
            ),
            Span::styled(
                format!(" of {} total", total_repos),
                Style::default().fg(Color::DarkGray),
            ),
        ]));
    }
    if state.is_saving() {
        let spinner_char = crate::tui::widgets::spinner::frame(state.tick_count);
        lines.push(Line::from(Span::styled(
            format!("  {} Saving organizations...", spinner_char),
            Style::default().fg(Color::Yellow),
        )));
        lines.push(Line::from(Span::styled(
            format!("  {}", super::SAVE_WAIT_NOTE),
            Style::default().fg(Color::DarkGray),
        )));
    } else if let Some(ref err) = state.error_message {
        lines.push(Line::from(Span::styled(
            format!("  Error: {}", err),
            Style::default().fg(Color::Red),
        )));
    }
    lines.push(Line::raw(""));

    // Content
    if state.org_loading {
        let spinner_char = crate::tui::widgets::spinner::frame(state.tick_count);
        lines.push(Line::from(Span::styled(
            format!("  {} Discovering organizations...", spinner_char),
            Style::default().fg(Color::Yellow),
        )));
    } else if let Some(ref err) = state.org_error {
        lines.push(Line::from(Span::styled(
            "  \u{2717} Failed to discover organizations",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            format!("  {}", err),
            Style::default().fg(Color::White),
        )));
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            "  Press Enter to retry",
            Style::default().fg(Color::Yellow),
        )));
    } else if state.orgs.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No organizations found. Press Enter to continue.",
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(Span::styled(
            "  Your personal repos will still be synced.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let max_repos = state.orgs.iter().map(|o| o.repo_count).max().unwrap_or(1);
        let bar_width = 16;

        for (i, org) in state.orgs.iter().enumerate() {
            let is_selected = i == state.org_index;
            let marker = if is_selected { " \u{25b8}" } else { "  " };
            let checkbox = if org.selected { "[x]" } else { "[ ]" };

            let green = Color::Rgb(21, 128, 61);

            let (marker_style, name_style, count_style) = if is_selected {
                (
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                    Style::default().fg(Color::DarkGray),
                )
            } else if org.selected {
                (
                    Style::default().fg(green),
                    Style::default().fg(Color::White),
                    Style::default().fg(Color::DarkGray),
                )
            } else {
                (
                    Style::default().fg(Color::White),
                    Style::default().fg(Color::White),
                    Style::default().fg(Color::DarkGray),
                )
            };

            // Proportional bar
            let filled = (org.repo_count * bar_width)
                .checked_div(max_repos)
                .unwrap_or(0)
                .max(if org.repo_count > 0 { 1 } else { 0 });
            let empty = bar_width - filled;

            let bar_color = if org.selected { green } else { Color::DarkGray };

            let mut spans = vec![
                Span::styled(format!("{} {} ", marker, checkbox), marker_style),
                Span::styled(format!("{:<20}", org.name), name_style),
                Span::styled(format!("{:>4} repos  ", org.repo_count), count_style),
                Span::styled("\u{2588}".repeat(filled), Style::default().fg(bar_color)),
                Span::styled(
                    "\u{2591}".repeat(empty),
                    Style::default().fg(Color::DarkGray),
                ),
            ];

            // Percentage
            if let Some(pct) = (org.repo_count * 100).checked_div(total_repos) {
                spans.push(Span::styled(
                    format!(" {:>3}%", pct),
                    Style::default().fg(Color::DarkGray),
                ));
            }

            lines.push(Line::from(spans));
        }
    }

    let widget = Paragraph::new(lines);
    frame.render_widget(widget, area);
}

#[cfg(test)]
#[path = "orgs_tests.rs"]
mod tests;
