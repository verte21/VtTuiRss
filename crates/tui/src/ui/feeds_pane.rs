use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, ListState, Padding};

use crate::app::{AppState, FeedSidebarItem, Pane};
use crate::ui::palette::UiPalette;
use crate::ui::truncate_with_ellipsis;

pub fn render(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    let is_focused = app.active_pane == Pane::Feeds;
    let border_color = if is_focused {
        p.border_focused
    } else {
        p.border
    };
    let title_color = if is_focused { p.accent } else { p.text_muted };

    let inner_width = area.width.saturating_sub(6) as usize;

    let items: Vec<ListItem> = app
        .sidebar_items
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let is_selected = idx == app.selected_sidebar_idx;
            match entry {
                FeedSidebarItem::All { unread } => format_sidebar_row(
                    "◉",
                    p.accent,
                    "All Articles",
                    *unread,
                    inner_width,
                    is_selected,
                    p,
                ),
                FeedSidebarItem::Unread { unread } => format_sidebar_row(
                    "◎",
                    p.success,
                    "Unread",
                    *unread,
                    inner_width,
                    is_selected,
                    p,
                ),
                FeedSidebarItem::Starred { count } => format_sidebar_row(
                    "★",
                    p.warn,
                    "Starred",
                    *count,
                    inner_width,
                    is_selected,
                    p,
                ),
                FeedSidebarItem::Feed(feed) => format_sidebar_row(
                    "▸",
                    p.text_dim,
                    &feed.title,
                    feed.unread_count,
                    inner_width,
                    is_selected,
                    p,
                ),
            }
        })
        .collect();

    let feed_count = app
        .sidebar_items
        .iter()
        .filter(|i| matches!(i, FeedSidebarItem::Feed(_)))
        .count();

    let list = List::new(items)
        .block(
            Block::default()
                .title(Span::styled(
                    format!(" Feeds · {feed_count} "),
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
        .highlight_style(
            Style::default()
                .bg(p.selection_bg)
                .fg(p.text)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▎");

    let mut state = ListState::default();
    if !app.sidebar_items.is_empty() {
        state.select(Some(app.selected_sidebar_idx));
    }

    frame.render_stateful_widget(list, area, &mut state);
}

fn format_sidebar_row(
    icon: &str,
    icon_color: ratatui::style::Color,
    label: &str,
    count: usize,
    width: usize,
    is_selected: bool,
    p: &UiPalette,
) -> ListItem<'static> {
    let count_str = if count > 0 {
        format!("{count}")
    } else {
        String::new()
    };

    let reserved = 3 + count_str.len() + if count > 0 { 2 } else { 0 };
    let max_label = width.saturating_sub(reserved).max(6);
    let trimmed_label = truncate_with_ellipsis(label, max_label);
    let label_len = trimmed_label.chars().count();
    let pad = width
        .saturating_sub(2 + label_len + count_str.len() + if count > 0 { 1 } else { 0 })
        .max(1);

    let mut spans = vec![
        Span::styled(format!("{icon} "), Style::default().fg(icon_color)),
        Span::styled(
            trimmed_label,
            Style::default().fg(if is_selected { p.text } else { p.text_muted }),
        ),
        Span::raw(" ".repeat(pad)),
    ];

    if count > 0 {
        spans.push(Span::styled(
            format!(" {count_str} "),
            Style::default()
                .fg(if is_selected { p.accent_fg } else { p.accent })
                .bg(if is_selected { p.accent } else { p.surface_alt })
                .add_modifier(Modifier::BOLD),
        ));
    }

    ListItem::new(Line::from(spans))
}
