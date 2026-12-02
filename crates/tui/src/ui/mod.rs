mod articles_pane;
mod feeds_pane;
mod modals;
mod reader_pane;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{AppState, ModalState};

pub fn render(frame: &mut Frame, app: &AppState) {
    let area = frame.area();
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(area);

    render_top_bar(frame, app, vertical[0]);
    render_body(frame, app, vertical[1]);
    render_status_bar(frame, app, vertical[2]);

    if app.modal != ModalState::None {
        modals::render_modal(frame, app, area);
    }
}

fn render_top_bar(frame: &mut Frame, app: &AppState, area: Rect) {
    let (depth_pos, depth_total) = app.history.depth();
    let history_badge = if depth_total > 1 {
        format!("  [History {depth_pos}/{depth_total}]")
    } else {
        String::new()
    };

    let loading_badge = if app.is_loading { "  [Loading...]" } else { "" };
    let search_badge = app
        .active_search
        .as_deref()
        .map(|q| format!("  [Search: {q}]"))
        .unwrap_or_default();

    let mode_badge = if app.reader_fullscreen {
        "  [READER MODE]"
    } else {
        ""
    };

    let line = Line::from(vec![
        Span::styled(
            " VtTuiRss ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(mode_badge, Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        Span::styled(history_badge, Style::default().fg(Color::Green)),
        Span::styled(search_badge, Style::default().fg(Color::Magenta)),
        Span::styled(loading_badge, Style::default().fg(Color::LightBlue)),
    ]);

    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(Color::Rgb(24, 26, 32))),
        area,
    );
}

fn render_body(frame: &mut Frame, app: &AppState, area: Rect) {
    if app.reader_fullscreen {
        reader_pane::render(frame, app, area, true);
        return;
    }

    if area.width >= 120 {
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(20),
                Constraint::Percentage(30),
                Constraint::Percentage(50),
            ])
            .split(area);
        feeds_pane::render(frame, app, panes[0]);
        articles_pane::render(frame, app, panes[1]);
        reader_pane::render(frame, app, panes[2], false);
    } else {
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(30), Constraint::Percentage(70)])
            .split(area);
        feeds_pane::render(frame, app, panes[0]);
        articles_pane::render(frame, app, panes[1]);
    }
}

fn render_status_bar(frame: &mut Frame, app: &AppState, area: Rect) {
    let hints = if app.reader_fullscreen {
        if area.width >= 100 {
            "j/k:scroll  f:link  H/L:back/fwd  b:live-browser  o:os-browser  Esc:exit  ?:help"
        } else {
            "j/k:scroll f:link H/L:hist Esc:exit ?:help"
        }
    } else if app.has_terminal_browser {
        if area.width >= 110 {
            "Enter:reader-browser  b:live-browser  z:tui-reader  a:add  r:refresh  /:search  ?:help  q:quit"
        } else {
            "Enter:reader b:live z:tui a:add /:find ?:help q:quit"
        }
    } else if area.width >= 100 {
        "h/l:pane  j/k:move  Enter:reader  a:add  r:refresh  /:search  ?:help  q:quit"
    } else {
        "Enter:read a:add /:find ?:help q:quit"
    };

    let hints_width = (hints.len() as u16 + 2).min(area.width);
    let status_width = area.width.saturating_sub(hints_width);

    let split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(status_width), Constraint::Length(hints_width)])
        .split(area);

    let max_status_chars = status_width.saturating_sub(3) as usize;
    let truncated_status = truncate_with_ellipsis(&app.status_message, max_status_chars);

    frame.render_widget(
        Paragraph::new(format!(" {truncated_status}"))
            .style(Style::default().fg(Color::White).bg(Color::Rgb(24, 26, 32))),
        split[0],
    );
    frame.render_widget(
        Paragraph::new(format!(" {hints} "))
            .style(Style::default().fg(Color::DarkGray).bg(Color::Rgb(24, 26, 32))),
        split[1],
    );
}

fn truncate_with_ellipsis(input: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let chars: Vec<char> = input.chars().collect();
    if chars.len() <= max_chars {
        input.to_string()
    } else if max_chars == 1 {
        "…".to_string()
    } else {
        let prefix: String = chars[..max_chars - 1].iter().collect();
        format!("{prefix}…")
    }
}
