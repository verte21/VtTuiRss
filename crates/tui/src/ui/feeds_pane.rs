use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Padding, Paragraph};

use crate::app::{AppState, FeedSidebarItem, Pane};
use crate::ui::palette::UiPalette;
use crate::ui::truncate_with_ellipsis;

pub fn render(frame: &mut Frame, app: &AppState, p: &UiPalette, area: Rect) {
    let is_focused = app.active_pane == Pane::Feeds;
    frame.render_widget(
        Block::default().style(Style::default().bg(p.sidebar_bg)),
        area,
    );

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(1)])
        .split(area);

    let feed_count = app
        .sidebar_items
        .iter()
        .filter(|i| matches!(i, FeedSidebarItem::Feed(_)))
        .count();

    let header_line = Line::from(vec![
        Span::styled(
            "  FEEDS",
            Style::default()
                .fg(if is_focused { p.accent } else { p.text_muted })
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("  {feed_count}"), Style::default().fg(p.text_dim)),
    ]);
    frame.render_widget(
        Paragraph::new(vec![Line::default(), header_line])
            .style(Style::default().bg(p.sidebar_bg)),
        sections[0],
    );

    let inner_width = area.width.saturating_sub(4) as usize;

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
                    "›",
                    p.text_muted,
                    &feed.title,
                    feed.unread_count,
                    inner_width,
                    is_selected,
                    p,
                ),
            }
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .padding(Padding::new(1, 1, 1, 0))
                .style(Style::default().bg(p.sidebar_bg)),
        )
        .highlight_style(
            Style::default()
                .bg(p.selection_bg)
                .fg(p.text)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("┃");

    let mut state = ListState::default();
    if !app.sidebar_items.is_empty() {
        state.select(Some(app.selected_sidebar_idx));
    }

    frame.render_stateful_widget(list, sections[1], &mut state);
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

    let badge_w = if count > 0 { count_str.len() + 2 } else { 0 };
    let max_label = width.saturating_sub(3 + badge_w).max(6);
    let trimmed_label = truncate_with_ellipsis(label, max_label);
    let label_len = trimmed_label.chars().count();
    let pad = width.saturating_sub(2 + label_len + badge_w).max(1);

    let mut spans = vec![
        Span::styled(format!(" {icon} "), Style::default().fg(icon_color)),
        Span::styled(
            trimmed_label,
            Style::default().fg(if is_selected { p.text } else { p.text_read }),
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
