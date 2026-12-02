use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use vt_rss_core::domain::ReaderTheme;

use crate::app::{AddFeedField, AppState, ModalState};

pub fn render_modal(frame: &mut Frame, app: &AppState, area: Rect) {
    match &app.modal {
        ModalState::AddFeed {
            url,
            folder,
            active_field,
        } => {
            let popup = centered_rect(64, 11, area);
            frame.render_widget(Clear, popup);

            let url_style = if *active_field == AddFeedField::Url {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().fg(Color::Gray)
            };
            let folder_style = if *active_field == AddFeedField::Folder {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().fg(Color::Gray)
            };

            let lines = vec![
                Line::from(Span::styled(
                    "Paste an RSS/Atom feed URL or any blog homepage (auto-discovered):",
                    Style::default().fg(Color::DarkGray),
                )),
                Line::default(),
                Line::from(vec![
                    Span::styled("  URL:    ", url_style.add_modifier(Modifier::BOLD)),
                    Span::styled(
                        format!("{url}{}", if *active_field == AddFeedField::Url { "▎" } else { "" }),
                        Style::default().fg(Color::White),
                    ),
                ]),
                Line::default(),
                Line::from(vec![
                    Span::styled("  Folder: ", folder_style.add_modifier(Modifier::BOLD)),
                    Span::styled(
                        format!(
                            "{folder}{}",
                            if *active_field == AddFeedField::Folder { "▎" } else { "" }
                        ),
                        Style::default().fg(Color::White),
                    ),
                ]),
                Line::default(),
                Line::from(Span::styled(
                    "  Tab: switch field   Enter: discover & add   Esc: cancel",
                    Style::default().fg(Color::DarkGray),
                )),
            ];

            frame.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .title(" Add Feed ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Cyan)),
                ),
                popup,
            );
        }

        ModalState::LinkJump { input } => {
            let popup = centered_rect(72, 16, area);
            frame.render_widget(Clear, popup);

            let mut lines = vec![
                Line::from(vec![
                    Span::styled("  Link #: ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("{input}▎"), Style::default().fg(Color::White)),
                    Span::styled("   (Enter: open in Reader Mode, Esc: cancel)", Style::default().fg(Color::DarkGray)),
                ]),
                Line::default(),
            ];

            if let Some(doc) = &app.active_document {
                for link in doc.links.iter().take(10) {
                    lines.push(Line::from(vec![
                        Span::styled(format!("  [{}] ", link.index), Style::default().fg(Color::Yellow)),
                        Span::raw(link.label.clone()),
                        Span::styled(format!(" ({})", link.url), Style::default().fg(Color::DarkGray)),
                    ]));
                }
            }

            frame.render_widget(
                Paragraph::new(lines)
                    .block(
                        Block::default()
                            .title(" Follow Link in Terminal Reader ")
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(Color::Cyan)),
                    )
                    .wrap(Wrap { trim: true }),
                popup,
            );
        }

        ModalState::Search { query } => {
            let popup = centered_rect(60, 6, area);
            frame.render_widget(Clear, popup);

            let lines = vec![
                Line::from(vec![
                    Span::styled("  Query: ", Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("{query}▎"), Style::default().fg(Color::White)),
                ]),
                Line::default(),
                Line::from(Span::styled(
                    "  Enter: search (empty clears)   Esc: cancel",
                    Style::default().fg(Color::DarkGray),
                )),
            ];

            frame.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .title(" Full-Text Search (SQLite FTS5) ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Magenta)),
                ),
                popup,
            );
        }

        ModalState::ConfirmDelete { feed_title, .. } => {
            let popup = centered_rect(56, 7, area);
            frame.render_widget(Clear, popup);

            let lines = vec![
                Line::from(format!("  Delete feed '{feed_title}' and its cached articles?")),
                Line::default(),
                Line::from(Span::styled(
                    "  y / Enter: confirm   n / Esc: cancel",
                    Style::default().fg(Color::Yellow),
                )),
            ];

            frame.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .title(" Confirm Delete ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Red)),
                ),
                popup,
            );
        }

        ModalState::ThemePicker { selected_idx } => {
            let popup = centered_rect(68, 13, area);
            frame.render_widget(Clear, popup);

            let mut lines = vec![
                Line::from(Span::styled(
                    "  Choose Reader Mode theme (j/k + Enter, or press 1-6):",
                    Style::default().fg(Color::DarkGray),
                )),
                Line::default(),
            ];

            for (idx, theme) in ReaderTheme::ALL.iter().enumerate() {
                let is_selected = idx == *selected_idx;
                let is_active = *theme == app.reader_theme;
                let marker = if is_selected { "▸" } else { " " };
                let check = if is_active { " ✓" } else { "" };
                let swatch = theme_swatch_color(*theme);
                let row_style = if is_selected {
                    Style::default()
                        .bg(Color::Rgb(42, 54, 72))
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::White)
                };

                lines.push(Line::from(vec![
                    Span::styled(format!(" {marker} {} ", idx + 1), Style::default().fg(Color::Yellow)),
                    Span::styled("██ ", Style::default().fg(swatch)),
                    Span::styled(format!("{:<18}", theme.label()), row_style),
                    Span::styled(
                        format!("{}{check}", theme.description()),
                        Style::default().fg(if is_selected { Color::Cyan } else { Color::DarkGray }),
                    ),
                ]));
            }

            lines.push(Line::default());
            lines.push(Line::from(Span::styled(
                "  Saved automatically & reloads open Reader tab in-place   Esc: cancel",
                Style::default().fg(Color::DarkGray),
            )));

            frame.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .title(" Reader Theme ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Cyan)),
                ),
                popup,
            );
        }

        ModalState::Help => {
            let popup = centered_rect(72, 24, area);
            frame.render_widget(Clear, popup);

            let lines = vec![
                help_row("h / l / Tab", "Switch active pane (Feeds | Articles)"),
                help_row("j / k / Ctrl+d / Ctrl+u", "Move selection or scroll TUI Reader"),
                help_row("g / G", "Jump to top / bottom"),
                help_row("Enter", "Reader Mode in side-by-side split (reuses tab)"),
                help_row("t", "Reader Mode in a new browser tab"),
                help_row("p", "Reader Mode in a floating Rex popup window"),
                help_row("w", "Reader Mode in a new Rex window (tab)"),
                help_row("b / B / P", "Live webpage in split / new tab / floating popup"),
                help_row("T", "Pick Reader theme (Midnight, Catppuccin, Gruvbox, Sepia...)"),
                help_row("z", "Toggle built-in Full-Screen TUI Reader Mode"),
                help_row("f / H / L", "Follow link / Back / Forward inside TUI Reader"),
                help_row("o", "Open current URL in default OS browser"),
                help_row("a / d", "Add feed (auto-discovery) / delete selected feed"),
                help_row("r / R", "Refresh selected feed / refresh all feeds"),
                help_row("m / A / s", "Toggle read / mark feed read / star article"),
                help_row("/ / e", "Full-text search (FTS5) / export feeds.toml"),
                help_row("q / Esc", "Exit modal/TUI Reader or quit"),
            ];

            frame.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .title(" VtTuiRss Keybindings ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::Cyan)),
                ),
                popup,
            );
        }

        ModalState::None => {}
    }
}

fn theme_swatch_color(theme: ReaderTheme) -> Color {
    match theme {
        ReaderTheme::Midnight => Color::Rgb(103, 232, 249),
        ReaderTheme::Catppuccin => Color::Rgb(137, 180, 250),
        ReaderTheme::Gruvbox => Color::Rgb(250, 189, 47),
        ReaderTheme::TokyoNight => Color::Rgb(122, 162, 247),
        ReaderTheme::Sepia => Color::Rgb(244, 236, 216),
        ReaderTheme::Light => Color::Rgb(255, 255, 255),
    }
}

fn help_row(keys: &'static str, desc: &'static str) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("  {keys:<24}"),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(desc),
    ])
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width.saturating_sub(4));
    let h = height.min(area.height.saturating_sub(2));

    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(area.height.saturating_sub(h) / 2),
            Constraint::Length(h),
            Constraint::Min(0),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(area.width.saturating_sub(w) / 2),
            Constraint::Length(w),
            Constraint::Min(0),
        ])
        .split(vertical[1])[1]
}
