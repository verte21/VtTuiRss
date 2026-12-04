use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::sync::mpsc::UnboundedSender;
use vt_rss_core::domain::{DefaultOpenMode, ReaderTheme};

use crate::app::{AddFeedField, AppState, ModalState, Pane};
use crate::browser::OpenTarget;
use crate::worker::WorkerCommand;

pub fn handle_key_event(
    app: &mut AppState,
    key: KeyEvent,
    cmd_tx: &UnboundedSender<WorkerCommand>,
) {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.should_quit = true;
        return;
    }

    if app.modal != ModalState::None {
        handle_modal_key(app, key, cmd_tx);
        return;
    }

    match key.code {
        KeyCode::Char('q') => {
            app.should_quit = true;
        }
        KeyCode::Esc => {
            if app.active_search.is_some() {
                app.active_search = None;
                let _ = app.reload_articles();
                app.status_message = "Cleared search".to_string();
            } else {
                let _ = cmd_tx.send(WorkerCommand::ClosePopup);
            }
        }
        KeyCode::Char('?') => {
            app.modal = ModalState::Help;
        }
        KeyCode::Char('a') => {
            app.modal = ModalState::AddFeed {
                url: String::new(),
                folder: "General".to_string(),
                active_field: AddFeedField::Url,
            };
        }
        KeyCode::Char('/') => {
            app.modal = ModalState::Search {
                query: app.active_search.clone().unwrap_or_default(),
            };
        }
        KeyCode::Char('e') => {
            app.export_toml_to_data_dir();
        }
        KeyCode::Char('T') => {
            let selected_idx = ReaderTheme::ALL
                .iter()
                .position(|t| *t == app.reader_theme)
                .unwrap_or(0);
            app.modal = ModalState::ThemePicker { selected_idx };
        }
        KeyCode::Char('M') => {
            let selected_idx = DefaultOpenMode::ALL
                .iter()
                .position(|m| *m == app.default_open_mode)
                .unwrap_or(0);
            app.modal = ModalState::OpenModePicker { selected_idx };
        }
        KeyCode::Char('t') => {
            app.open_selected_with_default_mode(cmd_tx, OpenTarget::NewBrowserTab);
        }
        KeyCode::Char('p') => {
            app.open_selected_with_default_mode(cmd_tx, OpenTarget::FloatingPopup);
        }
        KeyCode::Char('w') => {
            app.open_selected_with_default_mode(cmd_tx, OpenTarget::NewRexWindow);
        }
        KeyCode::Char('b') => {
            app.open_selected_live_in_browser(cmd_tx, OpenTarget::Split);
        }
        KeyCode::Char('B') => {
            app.open_selected_live_in_browser(cmd_tx, OpenTarget::NewBrowserTab);
        }
        KeyCode::Char('P') => {
            app.open_selected_live_in_browser(cmd_tx, OpenTarget::FloatingPopup);
        }
        KeyCode::Char('h') | KeyCode::Left => {
            app.active_pane = Pane::Feeds;
        }
        KeyCode::Char('l') | KeyCode::Right => {
            app.active_pane = Pane::Articles;
        }
        KeyCode::Tab => {
            app.active_pane = match app.active_pane {
                Pane::Feeds => Pane::Articles,
                Pane::Articles => Pane::Feeds,
            };
        }
        KeyCode::Char('j') | KeyCode::Down => move_down(app, 1),
        KeyCode::Char('k') | KeyCode::Up => move_up(app, 1),
        KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            move_down(app, 10);
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            move_up(app, 10);
        }
        KeyCode::PageDown => move_down(app, 12),
        KeyCode::PageUp => move_up(app, 12),
        KeyCode::Char('g') => jump_top(app),
        KeyCode::Char('G') => jump_bottom(app),
        KeyCode::Enter => match app.active_pane {
            Pane::Feeds => {
                app.active_search = None;
                let _ = app.reload_articles();
                app.active_pane = Pane::Articles;
            }
            Pane::Articles => {
                app.open_selected_with_default_mode(cmd_tx, OpenTarget::Split);
            }
        },
        KeyCode::Char('o') => {
            let target_url = app
                .selected_article()
                .map(|a| a.url.clone())
                .or_else(|| app.opened_article.as_ref().map(|a| a.url.clone()));
            if let Some(url) = target_url {
                match open::that(&url) {
                    Ok(()) => app.status_message = format!("Opened in OS browser: {url}"),
                    Err(err) => app.status_message = format!("Browser open failed: {err}"),
                }
            }
        }
        KeyCode::Char('m') => {
            if let Some(article) = app.selected_article().cloned() {
                let next_read = !article.is_read;
                let _ = app.repo.set_article_read(article.id, next_read);
                app.set_article_read_in_memory(article.id, article.feed_id, next_read);
                app.status_message = if next_read {
                    "Marked as read".to_string()
                } else {
                    "Marked as unread".to_string()
                };
            }
        }
        KeyCode::Char('A') => {
            if let Some(feed) = app.selected_feed().cloned() {
                let _ = app.repo.mark_feed_read(feed.id);
                let _ = app.reload_feeds_and_articles();
                app.status_message = format!("Marked '{}' as read", feed.title);
            } else {
                let _ = app.repo.mark_all_read();
                let _ = app.reload_feeds_and_articles();
                app.status_message = "Marked all articles as read".to_string();
            }
        }
        KeyCode::Char('s') => {
            if let Some(article) = app.selected_article().cloned() {
                if let Ok(starred) = app.repo.toggle_article_starred(article.id) {
                    app.toggle_article_starred_in_memory(article.id, starred);
                    app.status_message = if starred {
                        "Starred article".to_string()
                    } else {
                        "Removed star".to_string()
                    };
                }
            }
        }
        KeyCode::Char('d') => {
            if app.active_pane == Pane::Feeds
                && let Some(feed) = app.selected_feed().cloned()
            {
                app.modal = ModalState::ConfirmDelete {
                    feed_id: feed.id,
                    feed_title: feed.title,
                };
            }
        }
        KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.force_reload_article(cmd_tx);
        }
        KeyCode::Char('r') => {
            if let Some(feed) = app.selected_feed().cloned() {
                app.is_loading = true;
                app.status_message = format!("Refreshing '{}'…", feed.title);
                let _ = cmd_tx.send(WorkerCommand::RefreshFeed(feed));
            } else {
                let feeds = app.all_feeds();
                if !feeds.is_empty() {
                    app.is_loading = true;
                    app.status_message = format!("Refreshing {} feeds…", feeds.len());
                    let _ = cmd_tx.send(WorkerCommand::RefreshAll(feeds));
                }
            }
        }
        KeyCode::Char('R') => {
            let feeds = app.all_feeds();
            if !feeds.is_empty() {
                app.is_loading = true;
                app.status_message = format!("Refreshing all {} feeds…", feeds.len());
                let _ = cmd_tx.send(WorkerCommand::RefreshAll(feeds));
            }
        }
        _ => {}
    }
}

fn move_down(app: &mut AppState, step: usize) {
    match app.active_pane {
        Pane::Feeds => {
            if !app.sidebar_items.is_empty() {
                app.selected_sidebar_idx =
                    (app.selected_sidebar_idx + step).min(app.sidebar_items.len() - 1);
                app.active_search = None;
                let _ = app.reload_articles();
            }
        }
        Pane::Articles => {
            if !app.articles.is_empty() {
                app.selected_article_idx =
                    (app.selected_article_idx + step).min(app.articles.len() - 1);
            }
        }
    }
}

fn move_up(app: &mut AppState, step: usize) {
    match app.active_pane {
        Pane::Feeds => {
            if !app.sidebar_items.is_empty() {
                app.selected_sidebar_idx = app.selected_sidebar_idx.saturating_sub(step);
                app.active_search = None;
                let _ = app.reload_articles();
            }
        }
        Pane::Articles => {
            if !app.articles.is_empty() {
                app.selected_article_idx = app.selected_article_idx.saturating_sub(step);
            }
        }
    }
}

fn jump_top(app: &mut AppState) {
    match app.active_pane {
        Pane::Feeds => {
            app.selected_sidebar_idx = 0;
            app.active_search = None;
            let _ = app.reload_articles();
        }
        Pane::Articles => {
            app.selected_article_idx = 0;
        }
    }
}

fn jump_bottom(app: &mut AppState) {
    match app.active_pane {
        Pane::Feeds => {
            if !app.sidebar_items.is_empty() {
                app.selected_sidebar_idx = app.sidebar_items.len() - 1;
                app.active_search = None;
                let _ = app.reload_articles();
            }
        }
        Pane::Articles => {
            if !app.articles.is_empty() {
                app.selected_article_idx = app.articles.len() - 1;
            }
        }
    }
}

fn handle_modal_key(
    app: &mut AppState,
    key: KeyEvent,
    cmd_tx: &UnboundedSender<WorkerCommand>,
) {
    let modal = app.modal.clone();
    match modal {
        ModalState::Help => match key.code {
            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter => {
                app.modal = ModalState::None;
            }
            _ => {}
        },
        ModalState::AddFeed {
            mut url,
            mut folder,
            mut active_field,
        } => match key.code {
            KeyCode::Esc => {
                app.modal = ModalState::None;
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Down | KeyCode::Up => {
                active_field = match active_field {
                    AddFeedField::Url => AddFeedField::Folder,
                    AddFeedField::Folder => AddFeedField::Url,
                };
                app.modal = ModalState::AddFeed {
                    url,
                    folder,
                    active_field,
                };
            }
            KeyCode::Enter => {
                let trimmed = url.trim().to_string();
                if !trimmed.is_empty() {
                    app.is_loading = true;
                    app.status_message = format!("Discovering feed at {trimmed}…");
                    let _ = cmd_tx.send(WorkerCommand::AddFeed {
                        url: trimmed,
                        folder: folder.trim().to_string(),
                    });
                }
                app.modal = ModalState::None;
            }
            KeyCode::Backspace => {
                match active_field {
                    AddFeedField::Url => {
                        url.pop();
                    }
                    AddFeedField::Folder => {
                        folder.pop();
                    }
                }
                app.modal = ModalState::AddFeed {
                    url,
                    folder,
                    active_field,
                };
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                match active_field {
                    AddFeedField::Url => url.clear(),
                    AddFeedField::Folder => folder.clear(),
                }
                app.modal = ModalState::AddFeed {
                    url,
                    folder,
                    active_field,
                };
            }
            KeyCode::Char(ch) => {
                match active_field {
                    AddFeedField::Url => url.push(ch),
                    AddFeedField::Folder => folder.push(ch),
                }
                app.modal = ModalState::AddFeed {
                    url,
                    folder,
                    active_field,
                };
            }
            _ => {}
        },
        ModalState::Search { mut query } => match key.code {
            KeyCode::Esc => {
                app.modal = ModalState::None;
            }
            KeyCode::Enter => {
                let trimmed = query.trim().to_string();
                app.active_search = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.clone())
                };
                app.modal = ModalState::None;
                app.active_pane = Pane::Articles;
                let _ = app.reload_articles();
                app.status_message = match &app.active_search {
                    Some(q) => format!("Search: '{q}' ({} results)", app.articles.len()),
                    None => "Cleared search".to_string(),
                };
            }
            KeyCode::Backspace => {
                query.pop();
                app.modal = ModalState::Search { query };
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                query.clear();
                app.modal = ModalState::Search { query };
            }
            KeyCode::Char(ch) => {
                query.push(ch);
                app.modal = ModalState::Search { query };
            }
            _ => {}
        },
        ModalState::ConfirmDelete {
            feed_id,
            feed_title,
        } => match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                let _ = app.repo.delete_feed(feed_id);
                let _ = app.reload_feeds_and_articles();
                app.status_message = format!("Deleted feed '{feed_title}'");
                app.modal = ModalState::None;
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                app.modal = ModalState::None;
            }
            _ => {}
        },
        ModalState::ThemePicker { mut selected_idx } => match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                app.modal = ModalState::None;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                selected_idx = (selected_idx + 1).min(ReaderTheme::ALL.len() - 1);
                app.modal = ModalState::ThemePicker { selected_idx };
            }
            KeyCode::Char('k') | KeyCode::Up => {
                selected_idx = selected_idx.saturating_sub(1);
                app.modal = ModalState::ThemePicker { selected_idx };
            }
            KeyCode::Enter => {
                let theme = ReaderTheme::ALL[selected_idx];
                app.modal = ModalState::None;
                app.set_reader_theme(theme, cmd_tx);
            }
            KeyCode::Char(ch @ '1'..='6') => {
                let idx = (ch as usize) - ('1' as usize);
                if let Some(&theme) = ReaderTheme::ALL.get(idx) {
                    app.modal = ModalState::None;
                    app.set_reader_theme(theme, cmd_tx);
                }
            }
            _ => {}
        },
        ModalState::OpenModePicker { mut selected_idx } => match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                app.modal = ModalState::None;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                selected_idx = (selected_idx + 1).min(DefaultOpenMode::ALL.len() - 1);
                app.modal = ModalState::OpenModePicker { selected_idx };
            }
            KeyCode::Char('k') | KeyCode::Up => {
                selected_idx = selected_idx.saturating_sub(1);
                app.modal = ModalState::OpenModePicker { selected_idx };
            }
            KeyCode::Enter => {
                let mode = DefaultOpenMode::ALL[selected_idx];
                app.modal = ModalState::None;
                app.set_default_open_mode(mode);
            }
            KeyCode::Char(ch @ '1'..='2') => {
                let idx = (ch as usize) - ('1' as usize);
                if let Some(&mode) = DefaultOpenMode::ALL.get(idx) {
                    app.modal = ModalState::None;
                    app.set_default_open_mode(mode);
                }
            }
            _ => {}
        },
        ModalState::None => {}
    }
}
