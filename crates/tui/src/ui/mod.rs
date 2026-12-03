mod articles_pane;
mod feeds_pane;
mod modals;
mod palette;
mod reader_pane;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use crate::app::{AppState, ModalState, Pane};
use crate::ui::palette::UiPalette;

pub fn render(frame: &mut Frame, app: &AppState) {
    let area = frame.area();
    let palette = UiPalette::from_theme(app.reader_theme);

    frame.render_widget(Block::default().style(Style::default().bg(palette.bg)), area);

    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    render_top_bar(frame, app, &palette, vertical[0]);
    render_body(frame, app, &palette, vertical[1]);
    render_status_line(frame, app, &palette, vertical[2]);
    render_keycap_bar(frame, app, &palette, vertical[3]);

    if app.modal != ModalState::None {
        modals::render_modal(frame, app, &palette, area);
    }
}

fn render_top_bar(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    let mut left_spans = vec![
        Span::styled(
            " ◈ VtTuiRss ",
            Style::default()
                .fg(p.accent_fg)
                .bg(p.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];

    if app.reader_fullscreen {
        left_spans.push(pill(" READER ", p.accent_fg, p.warn));
        left_spans.push(Span::raw(" "));
    }

    let (depth_pos, depth_total) = app.history.depth();
    if depth_total > 1 {
        left_spans.push(pill(
            &format!(" History {depth_pos}/{depth_total} "),
            p.accent_fg,
            p.success,
        ));
        left_spans.push(Span::raw(" "));
    }

    if let Some(query) = &app.active_search {
        left_spans.push(pill(&format!(" ⌕ {query} "), p.accent_fg, p.secondary));
        left_spans.push(Span::raw(" "));
    }

    if app.is_loading {
        left_spans.push(Span::styled(
            " ⟳ syncing… ",
            Style::default().fg(p.accent).add_modifier(Modifier::BOLD),
        ));
    }

    let mut right_spans: Vec<Span<'static>> = Vec::new();
    right_spans.push(Span::styled(
        format!(" ▸ {} ", app.default_open_mode.label()),
        Style::default().fg(p.accent).bg(p.surface_alt),
    ));
    right_spans.push(Span::raw(" "));
    if let Some(agent) = app.active_agent() {
        right_spans.push(Span::styled(
            format!(" ✦ {} ", agent.id),
            Style::default().fg(p.secondary).bg(p.surface_alt),
        ));
        right_spans.push(Span::raw(" "));
    }
    if area.width >= 72 {
        right_spans.push(Span::styled(
            format!(" ◐ {} ", app.reader_theme.label()),
            Style::default().fg(p.text_muted).bg(p.surface_alt),
        ));
        right_spans.push(Span::raw(" "));
    }

    let right_width = right_spans
        .iter()
        .map(|s| s.content.chars().count())
        .sum::<usize>() as u16;

    let split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(14),
            Constraint::Length(right_width.min(area.width)),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(Line::from(left_spans)).style(Style::default().bg(p.surface)),
        split[0],
    );
    frame.render_widget(
        Paragraph::new(Line::from(right_spans)).style(Style::default().bg(p.surface)),
        split[1],
    );
}

fn render_body(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    if app.reader_fullscreen {
        reader_pane::render(frame, app, p, area, true);
        return;
    }

    let hide_sidebar = area.width < 66 && app.active_pane == Pane::Articles;
    if hide_sidebar {
        articles_pane::render(frame, app, p, area);
        return;
    }

    let sidebar_width = if area.width >= 130 {
        28
    } else if area.width >= 90 {
        24
    } else {
        20
    };

    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(sidebar_width),
            Constraint::Length(1),
            Constraint::Min(20),
        ])
        .split(area);

    feeds_pane::render(frame, app, p, panes[0]);
    render_vertical_hairline(frame, p, panes[1], app.active_pane == Pane::Feeds);
    articles_pane::render(frame, app, p, panes[2]);
}

fn render_vertical_hairline(frame: &mut Frame, p: &UiPalette, area: Rect, highlight: bool) {
    let color = if highlight { p.accent } else { p.border };
    let lines: Vec<Line> = (0..area.height)
        .map(|_| Line::from(Span::styled("│", Style::default().fg(color))))
        .collect();
    frame.render_widget(
        Paragraph::new(lines).style(Style::default().bg(p.bg)),
        area,
    );
}

fn render_status_line(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    let is_error = app.status_message.starts_with("Error:");
    let dot_color = if is_error {
        p.danger
    } else if app.is_loading {
        p.warn
    } else {
        p.success
    };

    let max_chars = area.width.saturating_sub(5) as usize;
    let msg = truncate_with_ellipsis(&app.status_message, max_chars);

    let line = Line::from(vec![
        Span::styled(" ● ", Style::default().fg(dot_color)),
        Span::styled(
            msg,
            Style::default().fg(if is_error { p.danger } else { p.text_muted }),
        ),
    ]);

    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(p.bg)),
        area,
    );
}

fn render_keycap_bar(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    let items: Vec<(&str, &str)> = if app.reader_fullscreen {
        vec![
            ("j/k", "scroll"),
            ("f", "link"),
            ("H/L", "history"),
            ("c", "AI"),
            ("b", "live"),
            ("T", "theme"),
            ("Esc", "back"),
        ]
    } else if area.width >= 105 {
        vec![
            ("Enter", "open"),
            ("t", "tab"),
            ("p", "popup"),
            ("M", "mode"),
            ("c", "ask AI"),
            ("T", "theme"),
            ("a", "add"),
            ("/", "search"),
            ("?", "help"),
            ("q", "quit"),
        ]
    } else {
        vec![
            ("Enter", "open"),
            ("p", "popup"),
            ("c", "AI"),
            ("M", "mode"),
            ("T", "theme"),
            ("?", "help"),
        ]
    };

    let mut spans: Vec<Span<'static>> = vec![Span::raw(" ")];
    for (key, label) in items {
        spans.push(Span::styled(
            format!(" {key} "),
            Style::default()
                .fg(p.text)
                .bg(p.surface_alt)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!(" {label}  "),
            Style::default().fg(p.text_muted),
        ));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(p.surface)),
        area,
    );
}

fn pill(text: &str, fg: ratatui::style::Color, bg: ratatui::style::Color) -> Span<'static> {
    Span::styled(
        text.to_string(),
        Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD),
    )
}

pub fn truncate_with_ellipsis(input: &str, max_chars: usize) -> String {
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
