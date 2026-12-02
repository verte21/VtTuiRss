use std::sync::OnceLock;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::SyntaxSet;
use vt_rss_core::domain::{InlineSpan, ReaderBlock, ReaderDocument};

use crate::app::{AppState, Pane};

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();

pub fn render(frame: &mut Frame, app: &AppState, area: Rect, fullscreen: bool) {
    let is_focused = app.active_pane == Pane::Reader || fullscreen;
    let border_style = if is_focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let block_title = app
        .active_document
        .as_ref()
        .map(|doc| {
            if fullscreen {
                format!(" {} ", doc.url)
            } else {
                " Reader Preview ".to_string()
            }
        })
        .unwrap_or_else(|| " Reader Preview ".to_string());

    let outer = Block::default()
        .title(block_title)
        .borders(Borders::ALL)
        .border_style(border_style);
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    let Some(doc) = app.active_document.as_ref() else {
        let placeholder = if app.is_loading {
            "Fetching article in Reader Mode..."
        } else {
            "Select an article:\n  Enter → Reader Mode in terminal-browser\n  b     → Live webpage in terminal-browser\n  z     → Full-Screen TUI Reader\n  a     → Add RSS/Atom feed"
        };
        frame.render_widget(
            Paragraph::new(placeholder)
                .style(Style::default().fg(Color::DarkGray))
                .wrap(Wrap { trim: false }),
            inner,
        );
        return;
    };

    let content_area = if fullscreen && inner.width > 92 {
        let margin = (inner.width - 88) / 2;
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(margin),
                Constraint::Length(88),
                Constraint::Min(0),
            ])
            .split(inner)[1]
    } else {
        inner
    };

    let rule_width = (content_area.width as usize).clamp(20, 72);
    let lines = build_document_lines(doc, rule_width);
    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((app.reader_scroll, 0));

    frame.render_widget(paragraph, content_area);
}

fn build_document_lines(doc: &ReaderDocument, rule_width: usize) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();

    lines.push(Line::from(Span::styled(
        doc.title.clone(),
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    )));

    let mut meta_parts = Vec::new();
    if let Some(site) = &doc.site_name {
        meta_parts.push(site.clone());
    }
    if let Some(byline) = &doc.byline {
        meta_parts.push(byline.clone());
    }
    if !meta_parts.is_empty() {
        lines.push(Line::from(Span::styled(
            meta_parts.join(" · "),
            Style::default().fg(Color::DarkGray),
        )));
    }
    lines.push(Line::from(Span::styled(
        "─".repeat(rule_width),
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::default());

    for block in &doc.blocks {
        match block {
            ReaderBlock::Heading { level, text } => {
                let color = match level {
                    1 => Color::LightCyan,
                    2 => Color::Cyan,
                    _ => Color::LightBlue,
                };
                let prefix = "#".repeat((*level as usize).min(4));
                lines.push(Line::from(Span::styled(
                    format!("{prefix} {text}"),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::default());
            }
            ReaderBlock::Paragraph(spans) => {
                lines.push(Line::from(render_inline_spans(spans)));
                lines.push(Line::default());
            }
            ReaderBlock::Blockquote(text) => {
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(Color::Cyan)),
                    Span::styled(
                        text.clone(),
                        Style::default()
                            .fg(Color::Gray)
                            .add_modifier(Modifier::ITALIC),
                    ),
                ]));
                lines.push(Line::default());
            }
            ReaderBlock::ListItem { ordered, spans } => {
                let bullet = match ordered {
                    Some(n) => format!("  {n}. "),
                    None => "  • ".to_string(),
                };
                let mut rendered = vec![Span::styled(bullet, Style::default().fg(Color::Cyan))];
                rendered.extend(render_inline_spans(spans));
                lines.push(Line::from(rendered));
            }
            ReaderBlock::CodeBlock { language, code } => {
                lines.extend(render_code_block(language.as_deref(), code));
                lines.push(Line::default());
            }
            ReaderBlock::Image { alt, url } => {
                let label = if alt.is_empty() { url } else { alt };
                lines.push(Line::from(Span::styled(
                    format!("[Image: {label} — press Enter to view in terminal-browser]"),
                    Style::default().fg(Color::Magenta),
                )));
                lines.push(Line::default());
            }
            ReaderBlock::HorizontalRule => {
                lines.push(Line::from(Span::styled(
                    "─".repeat(rule_width),
                    Style::default().fg(Color::DarkGray),
                )));
                lines.push(Line::default());
            }
        }
    }

    if !doc.links.is_empty() {
        lines.push(Line::from(Span::styled(
            "─".repeat(rule_width),
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(Span::styled(
            "Links (press 'f' + number to open in TUI Reader):",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )));
        for link in &doc.links {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  [{}] ", link.index),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(link.label.clone(), Style::default().fg(Color::White)),
                Span::styled(
                    format!(" — {}", link.url),
                    Style::default().fg(Color::DarkGray),
                ),
            ]));
        }
    }

    lines
}

fn render_inline_spans(spans: &[InlineSpan]) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    for span in spans {
        match span {
            InlineSpan::Plain(text) => out.push(Span::raw(text.clone())),
            InlineSpan::Strong(text) => out.push(Span::styled(
                text.clone(),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            )),
            InlineSpan::Emphasis(text) => out.push(Span::styled(
                text.clone(),
                Style::default().add_modifier(Modifier::ITALIC),
            )),
            InlineSpan::InlineCode(text) => out.push(Span::styled(
                format!("`{text}`"),
                Style::default()
                    .fg(Color::LightGreen)
                    .bg(Color::Rgb(34, 38, 46)),
            )),
            InlineSpan::Link { text, index } => {
                out.push(Span::styled(
                    text.clone(),
                    Style::default()
                        .fg(Color::LightCyan)
                        .add_modifier(Modifier::UNDERLINED),
                ));
                out.push(Span::styled(
                    format!("[{index}]"),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ));
            }
        }
    }
    out
}

fn render_code_block(language: Option<&str>, code: &str) -> Vec<Line<'static>> {
    let syntax_set = SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines);
    let theme_set = THEME_SET.get_or_init(ThemeSet::load_defaults);
    let theme: &Theme = theme_set
        .themes
        .get("base16-ocean.dark")
        .or_else(|| theme_set.themes.values().next())
        .expect("default syntect themes available");

    let syntax = language
        .and_then(|lang| syntax_set.find_syntax_by_token(lang))
        .unwrap_or_else(|| syntax_set.find_syntax_plain_text());

    let mut highlighter = HighlightLines::new(syntax, theme);
    let bg = Color::Rgb(28, 32, 40);
    let mut lines = Vec::new();

    if let Some(lang) = language {
        lines.push(Line::from(Span::styled(
            format!("  [{lang}]"),
            Style::default().fg(Color::DarkGray).bg(bg),
        )));
    }

    for raw_line in code.lines() {
        let mut spans = vec![Span::styled("  ", Style::default().bg(bg))];
        if let Ok(ranges) = highlighter.highlight_line(raw_line, syntax_set) {
            for (style, fragment) in ranges {
                let fg = Color::Rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                spans.push(Span::styled(
                    fragment.to_string(),
                    Style::default().fg(fg).bg(bg),
                ));
            }
        } else {
            spans.push(Span::styled(
                raw_line.to_string(),
                Style::default().fg(Color::Gray).bg(bg),
            ));
        }
        lines.push(Line::from(spans));
    }

    lines
}
