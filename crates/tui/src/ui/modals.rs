use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap};
use vt_rss_core::domain::{DefaultOpenMode, ReaderTheme};

use crate::app::{AddFeedField, AppState, ModalState};
use crate::ui::palette::UiPalette;

pub fn render_modal(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    match &app.modal {
        ModalState::AddFeed {
            url,
            folder,
            active_field,
        } => {
            let popup = centered_rect(68, 13, area);
            frame.render_widget(Clear, popup);

            let url_active = *active_field == AddFeedField::Url;
            let folder_active = *active_field == AddFeedField::Folder;

            let lines = vec![
                Line::from(Span::styled(
                    "Paste an RSS/Atom URL or any blog homepage (auto-discovered):",
                    Style::default().fg(p.text_muted),
                )),
                Line::default(),
                Line::from(vec![
                    Span::styled(
                        "URL     ",
                        Style::default()
                            .fg(if url_active { p.accent } else { p.text_muted })
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" {url}{} ", if url_active { "▎" } else { "" }),
                        Style::default()
                            .fg(p.text)
                            .bg(if url_active { p.surface_alt } else { p.surface }),
                    ),
                ]),
                Line::default(),
                Line::from(vec![
                    Span::styled(
                        "Folder  ",
                        Style::default()
                            .fg(if folder_active { p.accent } else { p.text_muted })
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" {folder}{} ", if folder_active { "▎" } else { "" }),
                        Style::default()
                            .fg(p.text)
                            .bg(if folder_active { p.surface_alt } else { p.surface }),
                    ),
                ]),
                Line::default(),
                Line::from(Span::styled(
                    "Tab switch field  ·  Enter discover & add  ·  Esc cancel",
                    Style::default().fg(p.text_dim),
                )),
            ];

            frame.render_widget(
                Paragraph::new(lines).block(modal_block(" + Add Feed ", p.accent, p)),
                popup,
            );
        }

        ModalState::LinkJump { input } => {
            let popup = centered_rect(74, 17, area);
            frame.render_widget(Clear, popup);

            let mut lines = vec![
                Line::from(vec![
                    Span::styled(
                        "Link #  ",
                        Style::default().fg(p.warn).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" {input}▎ "),
                        Style::default().fg(p.text).bg(p.surface_alt),
                    ),
                    Span::styled(
                        "   Enter open  ·  Esc cancel",
                        Style::default().fg(p.text_dim),
                    ),
                ]),
                Line::default(),
            ];

            if let Some(doc) = &app.active_document {
                for link in doc.links.iter().take(10) {
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("[{}] ", link.index),
                            Style::default().fg(p.warn).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(link.label.clone(), Style::default().fg(p.text)),
                        Span::styled(format!(" ({})", link.url), Style::default().fg(p.text_dim)),
                    ]));
                }
            }

            frame.render_widget(
                Paragraph::new(lines)
                    .block(modal_block(" Follow Link ", p.accent, p))
                    .wrap(Wrap { trim: true }),
                popup,
            );
        }

        ModalState::Search { query } => {
            let popup = centered_rect(64, 8, area);
            frame.render_widget(Clear, popup);

            let lines = vec![
                Line::from(vec![
                    Span::styled(
                        "⌕ Query  ",
                        Style::default()
                            .fg(p.secondary)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" {query}▎ "),
                        Style::default().fg(p.text).bg(p.surface_alt),
                    ),
                ]),
                Line::default(),
                Line::from(Span::styled(
                    "Enter search (empty clears)  ·  Esc cancel",
                    Style::default().fg(p.text_dim),
                )),
            ];

            frame.render_widget(
                Paragraph::new(lines).block(modal_block(" Full-Text Search ", p.secondary, p)),
                popup,
            );
        }

        ModalState::ConfirmDelete { feed_title, .. } => {
            let popup = centered_rect(58, 9, area);
            frame.render_widget(Clear, popup);

            let lines = vec![
                Line::from(Span::styled(
                    format!("Delete feed \"{feed_title}\" and all its cached articles?"),
                    Style::default().fg(p.text),
                )),
                Line::default(),
                Line::from(Span::styled(
                    "y / Enter confirm  ·  n / Esc cancel",
                    Style::default().fg(p.warn),
                )),
            ];

            frame.render_widget(
                Paragraph::new(lines).block(modal_block(" Confirm Delete ", p.danger, p)),
                popup,
            );
        }

        ModalState::ThemePicker { selected_idx } => {
            let popup = centered_rect(72, 15, area);
            frame.render_widget(Clear, popup);

            let mut lines = vec![
                Line::from(Span::styled(
                    "Select a theme (j/k + Enter, or press 1-6) — syncs TUI + Reader Mode:",
                    Style::default().fg(p.text_muted),
                )),
                Line::default(),
            ];

            for (idx, theme) in ReaderTheme::ALL.iter().enumerate() {
                let is_selected = idx == *selected_idx;
                let is_active = *theme == app.reader_theme;
                let marker = if is_selected { "▎" } else { " " };
                let check = if is_active { " ✓" } else { "" };
                let swatch = theme_swatch_color(*theme);
                let bg = if is_selected {
                    p.selection_bg
                } else {
                    p.surface
                };

                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{marker} {} ", idx + 1),
                        Style::default().fg(p.warn).bg(bg).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("██ ", Style::default().fg(swatch).bg(bg)),
                    Span::styled(
                        format!("{:<18}", theme.label()),
                        Style::default()
                            .fg(p.text)
                            .bg(bg)
                            .add_modifier(if is_selected {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                    Span::styled(
                        format!("{}{check}", theme.description()),
                        Style::default()
                            .fg(if is_selected { p.accent } else { p.text_dim })
                            .bg(bg),
                    ),
                ]));
            }

            lines.push(Line::default());
            lines.push(Line::from(Span::styled(
                "Persisted automatically & reloads open Reader tab  ·  Esc cancel",
                Style::default().fg(p.text_dim),
            )));

            frame.render_widget(
                Paragraph::new(lines).block(modal_block(" ◐ Theme Picker ", p.accent, p)),
                popup,
            );
        }

        ModalState::AgentPicker { selected_idx } => {
            let height = (app.detected_agents.len() as u16 + 8).clamp(10, 18);
            let popup = centered_rect(72, height, area);
            frame.render_widget(Clear, popup);

            let mut lines = vec![
                Line::from(Span::styled(
                    "Detected CLI agents on this machine (j/k + Enter, or press 1-9):",
                    Style::default().fg(p.text_muted),
                )),
                Line::default(),
            ];

            for (idx, agent) in app.detected_agents.iter().enumerate() {
                let is_selected = idx == *selected_idx;
                let is_default = app.preferred_agent_id.as_deref() == Some(agent.id);
                let marker = if is_selected { "▎" } else { " " };
                let check = if is_default { " ✓" } else { "" };
                let bg = if is_selected {
                    p.selection_bg
                } else {
                    p.surface
                };

                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{marker} {} ", idx + 1),
                        Style::default().fg(p.warn).bg(bg).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("✦ ", Style::default().fg(p.secondary).bg(bg)),
                    Span::styled(
                        format!("{:<20}", agent.name),
                        Style::default()
                            .fg(p.text)
                            .bg(bg)
                            .add_modifier(if is_selected {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                    Span::styled(
                        format!("{}{check}", agent.description),
                        Style::default()
                            .fg(if is_selected { p.accent } else { p.text_dim })
                            .bg(bg),
                    ),
                ]));
            }

            lines.push(Line::default());
            lines.push(Line::from(Span::styled(
                "Opens agent with article URL in a floating Rex window  ·  'c' reuses default  ·  Esc cancel",
                Style::default().fg(p.text_dim),
            )));

            frame.render_widget(
                Paragraph::new(lines).block(modal_block(" ✦ Attach AI Agent ", p.secondary, p)),
                popup,
            );
        }

        ModalState::OpenModePicker { selected_idx } => {
            let popup = centered_rect(76, 12, area);
            frame.render_widget(Clear, popup);

            let mut lines = vec![
                Line::from(Span::styled(
                    "Default opening mode for Enter / t / p / w (j/k + Enter, or press 1-3):",
                    Style::default().fg(p.text_muted),
                )),
                Line::default(),
            ];

            for (idx, mode) in DefaultOpenMode::ALL.iter().enumerate() {
                let is_selected = idx == *selected_idx;
                let is_active = *mode == app.default_open_mode;
                let marker = if is_selected { "▎" } else { " " };
                let check = if is_active { " ✓" } else { "" };
                let bg = if is_selected {
                    p.selection_bg
                } else {
                    p.surface
                };

                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{marker} {} ", idx + 1),
                        Style::default().fg(p.warn).bg(bg).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{:<14}", mode.label()),
                        Style::default()
                            .fg(p.text)
                            .bg(bg)
                            .add_modifier(if is_selected {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                    Span::styled(
                        format!("{}{check}", mode.description()),
                        Style::default()
                            .fg(if is_selected { p.accent } else { p.text_dim })
                            .bg(bg),
                    ),
                ]));
            }

            lines.push(Line::default());
            lines.push(Line::from(Span::styled(
                "Persisted to SQLite  ·  Override anytime with b (live) or z (TUI text)  ·  Esc cancel",
                Style::default().fg(p.text_dim),
            )));

            frame.render_widget(
                Paragraph::new(lines).block(modal_block(" ▸ Default Open Mode ", p.accent, p)),
                popup,
            );
        }

        ModalState::Help => {
            let popup = centered_rect(76, 26, area);
            frame.render_widget(Clear, popup);

            let lines = vec![
                help_row("h / l / Tab", "Switch active pane (Feeds | Articles)", p),
                help_row("j / k / Ctrl+d / Ctrl+u", "Move selection or scroll TUI Reader", p),
                help_row("g / G", "Jump to top / bottom", p),
                help_row("Enter / t / p / w", "Open (default mode) in split / tab / popup / window", p),
                help_row("M", "Set default open mode (Reader / Full Page / Text Only)", p),
                help_row("b / B / P", "Override: Live webpage in split / new tab / popup", p),
                help_row("z", "Override: Built-in Full-Screen TUI text reader", p),
                help_row("c / C", "Attach AI agent to opened page / pick default agent", p),
                help_row("T", "Theme Picker (syncs TUI + Reader Mode)", p),
                help_row("f / H / L", "Follow link / Back / Forward in TUI Reader", p),
                help_row("o", "Open current URL in default OS browser", p),
                help_row("a / d", "Add feed (auto-discovery) / delete selected feed", p),
                help_row("r / R / Ctrl+r", "Refresh feed / refresh all / force-reload article", p),
                help_row("m / A / s", "Toggle read / mark feed read / star article", p),
                help_row("/ / e", "Full-text search (FTS5) / export feeds.toml", p),
                help_row("q / Esc", "Exit modal / popup / TUI Reader or quit", p),
            ];

            frame.render_widget(
                Paragraph::new(lines).block(modal_block(" ◈ Keybindings ", p.accent, p)),
                popup,
            );
        }

        ModalState::None => {}
    }
}

fn modal_block<'a>(title: &'a str, accent: Color, p: &UiPalette) -> Block<'a> {
    Block::default()
        .title(Span::styled(
            title,
            Style::default().fg(accent).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(accent))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(p.surface).fg(p.text))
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

fn help_row(keys: &'static str, desc: &'static str, p: &UiPalette) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("{keys:<24}"),
            Style::default().fg(p.warn).add_modifier(Modifier::BOLD),
        ),
        Span::styled(desc, Style::default().fg(p.text)),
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
