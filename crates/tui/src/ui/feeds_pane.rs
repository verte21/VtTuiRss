use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState};

use crate::app::{AppState, FeedSidebarItem, Pane};

pub fn render(frame: &mut Frame, app: &AppState, area: Rect) {
    let is_focused = app.active_pane == Pane::Feeds;
    let border_style = if is_focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let items: Vec<ListItem> = app
        .sidebar_items
        .iter()
        .map(|entry| match entry {
            FeedSidebarItem::All { unread } => ListItem::new(Line::from(vec![
                Span::styled(" All Articles", Style::default().add_modifier(Modifier::BOLD)),
                unread_badge(*unread),
            ])),
            FeedSidebarItem::Unread { unread } => ListItem::new(Line::from(vec![
                Span::styled(" Unread", Style::default().fg(Color::LightCyan)),
                unread_badge(*unread),
            ])),
            FeedSidebarItem::Starred { count } => ListItem::new(Line::from(vec![
                Span::styled(" ★ Starred", Style::default().fg(Color::Yellow)),
                if *count > 0 {
                    Span::styled(format!(" ({count})"), Style::default().fg(Color::DarkGray))
                } else {
                    Span::raw("")
                },
            ])),
            FeedSidebarItem::Feed(feed) => ListItem::new(Line::from(vec![
                Span::styled(
                    format!(" [{}] ", feed.folder),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::raw(&feed.title),
                unread_badge(feed.unread_count),
            ])),
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .title(" Feeds ")
                .borders(Borders::ALL)
                .border_style(border_style),
        )
        .highlight_style(
            Style::default()
                .bg(Color::Rgb(42, 54, 72))
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▸");

    let mut state = ListState::default();
    if !app.sidebar_items.is_empty() {
        state.select(Some(app.selected_sidebar_idx));
    }

    frame.render_stateful_widget(list, area, &mut state);
}

fn unread_badge(count: usize) -> Span<'static> {
    if count > 0 {
        Span::styled(
            format!(" ({count})"),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::raw("")
    }
}
