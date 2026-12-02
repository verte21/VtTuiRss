use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState};

use crate::app::{AppState, Pane};

pub fn render(frame: &mut Frame, app: &AppState, area: Rect) {
    let is_focused = app.active_pane == Pane::Articles;
    let border_style = if is_focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let items: Vec<ListItem> = app
        .articles
        .iter()
        .map(|article| {
            let unread_dot = if article.is_read {
                Span::raw("  ")
            } else {
                Span::styled("● ", Style::default().fg(Color::Cyan))
            };
            let star = if article.is_starred {
                Span::styled("★ ", Style::default().fg(Color::Yellow))
            } else {
                Span::raw("")
            };
            let title_style = if article.is_read {
                Style::default().fg(Color::Gray)
            } else {
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD)
            };
            let age = article
                .published_at
                .map(format_relative_age)
                .unwrap_or_else(|| "   ".to_string());
            let host = extract_host(&article.url);
            let meta = match host {
                Some(domain) => format!("{age} · {} · {domain}", article.feed_title),
                None => format!("{age} · {}", article.feed_title),
            };

            ListItem::new(vec![
                Line::from(vec![unread_dot, star, Span::styled(&article.title, title_style)]),
                Line::from(vec![
                    Span::raw("  "),
                    Span::styled(meta, Style::default().fg(Color::DarkGray)),
                ]),
            ])
        })
        .collect();

    let title = format!(" Articles ({}) ", app.articles.len());
    let list = List::new(items)
        .block(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(border_style),
        )
        .highlight_style(Style::default().bg(Color::Rgb(42, 54, 72)))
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
