use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, ListState, Padding};

use crate::app::{AppState, Pane};
use crate::ui::palette::UiPalette;
use crate::ui::truncate_with_ellipsis;

pub fn render(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    let is_focused = app.active_pane == Pane::Articles;
    let border_color = if is_focused {
        p.border_focused
    } else {
        p.border
    };
    let title_color = if is_focused { p.accent } else { p.text_muted };
    let inner_width = area.width.saturating_sub(6) as usize;

    let items: Vec<ListItem> = app
        .articles
        .iter()
        .enumerate()
        .map(|(idx, article)| {
            let is_selected = idx == app.selected_article_idx;
            let unread_dot = if article.is_read {
                Span::styled("  ", Style::default())
            } else {
                Span::styled("● ", Style::default().fg(p.accent))
            };
            let star = if article.is_starred {
                Span::styled("★ ", Style::default().fg(p.warn))
            } else {
                Span::raw("")
            };

            let title_style = if article.is_read && !is_selected {
                Style::default().fg(p.text_muted)
            } else {
                Style::default()
                    .fg(p.text)
                    .add_modifier(Modifier::BOLD)
            };

            let age = article
                .published_at
                .map(format_relative_age)
                .unwrap_or_else(|| "   ".to_string());

            let prefix_len = 2 + if article.is_starred { 2 } else { 0 };
            let max_title = inner_width
                .saturating_sub(prefix_len + age.len() + 2)
                .max(12);
            let display_title = truncate_with_ellipsis(&article.title, max_title);
            let pad = inner_width
                .saturating_sub(prefix_len + display_title.chars().count() + age.len())
                .max(1);

            let host = extract_host(&article.url);
            let meta = match host {
                Some(domain) => format!("  {}  ·  {domain}", article.feed_title),
                None => format!("  {}", article.feed_title),
            };
            let display_meta = truncate_with_ellipsis(&meta, inner_width);

            ListItem::new(vec![
                Line::from(vec![
                    unread_dot,
                    star,
                    Span::styled(display_title, title_style),
                    Span::raw(" ".repeat(pad)),
                    Span::styled(age, Style::default().fg(p.text_dim)),
                ]),
                Line::from(Span::styled(display_meta, Style::default().fg(p.text_dim))),
                Line::default(),
            ])
        })
        .collect();

    let header = match &app.active_search {
        Some(q) => format!(" Search \"{q}\" · {} ", app.articles.len()),
        None => format!(" Articles · {} ", app.articles.len()),
    };

    let list = List::new(items)
        .block(
            Block::default()
                .title(Span::styled(
                    header,
                    Style::default()
                        .fg(title_color)
                        .add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(border_color))
                .padding(Padding::new(1, 1, 1, 0))
                .style(Style::default().bg(p.bg)),
        )
        .highlight_style(Style::default().bg(p.selection_bg))
        .highlight_symbol("▎");

    let mut state = ListState::default();
    if !app.articles.is_empty() {
        state.select(Some(app.selected_article_idx));
    }

    frame.render_stateful_widget(list, area, &mut state);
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
