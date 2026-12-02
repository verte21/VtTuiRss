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

pub fn render(frame: &mut Frame, app: &mut AppState) {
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

fn render_body(frame: &mut Frame, app: &mut AppState, area: Rect) {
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
        "j/k:scroll  f:follow-link  H/L:back/fwd  o:browser  z/Esc:exit  ?:help"
    } else {
        "h/l:pane  j/k:move  Enter:reader  a:add  r/R:refresh  /:search  s:star  m:read  ?:help  q:quit"
    };

    let split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(20), Constraint::Length(hints.len() as u16 + 2)])
        .split(area);

    frame.render_widget(
        Paragraph::new(format!(" {}", app.status_message))
            .style(Style::default().fg(Color::White).bg(Color::Rgb(24, 26, 32))),
        split[0],
    );
    frame.render_widget(
        Paragraph::new(format!("{hints} "))
            .style(Style::default().fg(Color::DarkGray).bg(Color::Rgb(24, 26, 32))),
        split[1],
    );
}
