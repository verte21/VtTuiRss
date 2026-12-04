use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Padding, Paragraph};

use crate::app::{AppState, FeedSidebarItem, Pane};
use crate::ui::palette::UiPalette;
use crate::ui::truncate_with_ellipsis;

pub fn render(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    let is_focused = app.active_pane == Pane::Articles;
    frame.render_widget(Block::default().style(Style::default().bg(p.bg)), area);

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(area);

    let view_name = match &app.active_search {
        Some(q) => format!("Search “{q}”"),
        None => match app.sidebar_items.get(app.selected_sidebar_idx) {
            Some(FeedSidebarItem::All { .. }) | None => "All Articles".to_string(),
            Some(FeedSidebarItem::Unread { .. }) => "Unread".to_string(),
            Some(FeedSidebarItem::Starred { .. }) => "Starred".to_string(),
            Some(FeedSidebarItem::Feed(feed)) => feed.title.clone(),
        },
    };

    let header_rule_len = area.width.saturating_sub(4) as usize;
    let header_lines = vec![
        Line::default(),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                view_name,
                Style::default()
                    .fg(if is_focused { p.text } else { p.text_read })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled(
                format!(" {} ", app.articles.len()),
                Style::default()
                    .fg(if is_focused { p.accent_fg } else { p.text_muted })
                    .bg(if is_focused { p.accent } else { p.surface_alt })
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                "─".repeat(header_rule_len),
                Style::default().fg(p.divider),
            ),
        ]),
    ];

    frame.render_widget(
        Paragraph::new(header_lines).style(Style::default().bg(p.bg)),
        sections[0],
    );

    let content_width = area.width.saturating_sub(5) as usize;
    let divider_line = "─".repeat(content_width.saturating_sub(1));

    if app.articles.is_empty() {
        let empty_msg = if app.active_search.is_some() {
            "  No matching articles — press Esc to clear search."
        } else if matches!(
            app.sidebar_items.get(app.selected_sidebar_idx),
            Some(FeedSidebarItem::Starred { .. })
        ) {
            "  No starred articles yet — press 's' on any article to star it."
        } else {
            "  No articles yet — press 'a' to add a feed or 'r' to refresh."
        };
        frame.render_widget(
            Paragraph::new(vec![
                Line::default(),
                Line::from(Span::styled(empty_msg, Style::default().fg(p.text_muted))),
            ])
            .style(Style::default().bg(p.bg)),
            sections[1],
        );
        return;
    }

    let items: Vec<ListItem> = app
        .articles
        .iter()
        .enumerate()
        .map(|(idx, article)| {
            let is_selected = idx == app.selected_article_idx;
            let row_bg = if is_selected { p.selection_bg } else { p.bg };

            let left_bar = if is_selected {
                Span::styled("┃ ", Style::default().fg(p.accent).bg(row_bg))
            } else if !article.is_read {
                Span::styled("● ", Style::default().fg(p.accent).bg(row_bg))
            } else {
                Span::styled("  ", Style::default().bg(row_bg))
            };

            let star = if article.is_starred {
                Span::styled("★ ", Style::default().fg(p.warn).bg(row_bg))
            } else {
                Span::styled("", Style::default().bg(row_bg))
            };

            let title_fg = if is_selected || !article.is_read {
                p.text
            } else {
                p.text_read
            };
            let title_style = if is_selected || !article.is_read {
                Style::default()
                    .fg(title_fg)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(title_fg).bg(row_bg)
            };

            let prefix_len = 2 + if article.is_starred { 2 } else { 0 };
            let max_title = content_width.saturating_sub(prefix_len + 1).max(14);
            let display_title = truncate_with_ellipsis(&article.title, max_title);
            let title_pad = content_width
                .saturating_sub(prefix_len + display_title.chars().count())
                .max(0);

            let domain = extract_host(&article.url);
            let age = article.published_at.map(format_relative_age);

            let mut meta_spans: Vec<Span<'static>> = vec![if is_selected {
                Span::styled("┃ ", Style::default().fg(p.accent).bg(row_bg))
            } else {
                Span::styled("  ", Style::default().bg(row_bg))
            }];

            let mut used_meta = 2usize;
            if let Some(host) = domain {
                let chip = format!(" {host} ");
                used_meta += chip.chars().count();
                meta_spans.push(Span::styled(
                    chip,
                    Style::default()
                        .fg(if is_selected { p.accent } else { p.secondary })
                        .bg(if is_selected { p.surface } else { p.surface_alt }),
                ));
                meta_spans.push(Span::styled(" ", Style::default().bg(row_bg)));
                used_meta += 1;
            }

            let tail = match age {
                Some(a) => format!("{} · {a}", article.feed_title),
                None => article.feed_title.clone(),
            };
            let max_tail = content_width.saturating_sub(used_meta + 1);
            let trimmed_tail = truncate_with_ellipsis(&tail, max_tail);
            used_meta += trimmed_tail.chars().count();
            meta_spans.push(Span::styled(
                trimmed_tail,
                Style::default().fg(p.text_muted).bg(row_bg),
            ));

            let meta_pad = content_width.saturating_sub(used_meta);
            if meta_pad > 0 {
                meta_spans.push(Span::styled(" ".repeat(meta_pad), Style::default().bg(row_bg)));
            }

            ListItem::new(vec![
                Line::from(vec![
                    left_bar,
                    star,
                    Span::styled(display_title, title_style),
                    Span::styled(" ".repeat(title_pad), Style::default().bg(row_bg)),
                ]),
                Line::from(meta_spans),
                Line::from(Span::styled(
                    format!(" {divider_line}"),
                    Style::default().fg(p.divider).bg(p.bg),
                )),
            ])
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .padding(Padding::new(1, 1, 0, 0))
                .style(Style::default().bg(p.bg)),
        );

    let mut state = ListState::default();
    if !app.articles.is_empty() {
        state.select(Some(app.selected_article_idx));
    }

    frame.render_stateful_widget(list, sections[1], &mut state);
}

fn format_relative_age(dt: DateTime<Utc>) -> String {
    let secs = Utc::now().signed_duration_since(dt).num_seconds().max(0);
    if secs < 3600 {
        format!("{}m", (secs / 60).max(1))
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

fn extract_host(url: &str) -> Option<&str> {
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = without_scheme.split('/').next()?;
    let trimmed = host.strip_prefix("www.").unwrap_or(host);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}
