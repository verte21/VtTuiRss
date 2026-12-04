use std::path::PathBuf;

use tokio::sync::mpsc::UnboundedSender;
use vt_rss_core::domain::{
    Article, ArticleFilter, CoreResult, DefaultOpenMode, Feed, ReaderDocument, ReaderTheme,
};
use vt_rss_core::export::{export_feeds_toml, write_text_file};
use vt_rss_core::storage::FeedRepository;

use crate::browser::OpenTarget;
use crate::worker::{WorkerCommand, WorkerEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Feeds,
    Articles,
}

#[derive(Debug, Clone)]
pub enum FeedSidebarItem {
    All { unread: usize },
    Unread { unread: usize },
    Starred { count: usize },
    Feed(Feed),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddFeedField {
    Url,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModalState {
    None,
    AddFeed {
        url: String,
        folder: String,
        active_field: AddFeedField,
    },
    Search {
        query: String,
    },
    ConfirmDelete {
        feed_id: i64,
        feed_title: String,
    },
    ThemePicker {
        selected_idx: usize,
    },
    OpenModePicker {
        selected_idx: usize,
    },
    Help,
}

pub struct AppState {
    pub repo: FeedRepository,
    pub data_dir: PathBuf,
    pub active_pane: Pane,
    pub sidebar_items: Vec<FeedSidebarItem>,
    pub selected_sidebar_idx: usize,
    pub articles: Vec<Article>,
    pub selected_article_idx: usize,
    pub active_search: Option<String>,
    pub active_document: Option<ReaderDocument>,
    pub opened_article: Option<Article>,
    pub has_terminal_browser: bool,
    pub reader_theme: ReaderTheme,
    pub default_open_mode: DefaultOpenMode,
    pub latest_reader_request_id: u64,
    pub needs_terminal_clear: bool,
    pub modal: ModalState,
    pub status_message: String,
    pub is_loading: bool,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(
        repo: FeedRepository,
        data_dir: PathBuf,
        has_terminal_browser: bool,
    ) -> CoreResult<Self> {
        let reader_theme = repo
            .get_setting("reader_theme")?
            .as_deref()
            .map(ReaderTheme::from_id)
            .unwrap_or_default();

        let default_open_mode = repo
            .get_setting("default_open_mode")?
            .as_deref()
            .map(DefaultOpenMode::from_id)
            .unwrap_or_default();

        let mut app = Self {
            repo,
            data_dir,
            active_pane: Pane::Feeds,
            sidebar_items: Vec::new(),
            selected_sidebar_idx: 0,
            articles: Vec::new(),
            selected_article_idx: 0,
            active_search: None,
            active_document: None,
            opened_article: None,
            has_terminal_browser,
            reader_theme,
            default_open_mode,
            latest_reader_request_id: 0,
            needs_terminal_clear: false,
            modal: ModalState::None,
            status_message: "Ready".to_string(),
            is_loading: false,
            should_quit: false,
        };
        app.reload_feeds_and_articles()?;
        Ok(app)
    }

    pub fn reload_feeds_and_articles(&mut self) -> CoreResult<()> {
        let feeds = self.repo.list_feeds()?;
        let total_unread = self.repo.total_unread_count()?;
        let total_starred = self.repo.total_starred_count()?;

        let mut items = Vec::with_capacity(feeds.len() + 3);
        items.push(FeedSidebarItem::All {
            unread: total_unread,
        });
        items.push(FeedSidebarItem::Unread {
            unread: total_unread,
        });
        items.push(FeedSidebarItem::Starred {
            count: total_starred,
        });
        for feed in feeds {
            items.push(FeedSidebarItem::Feed(feed));
        }

        self.sidebar_items = items;
        if self.selected_sidebar_idx >= self.sidebar_items.len() {
            self.selected_sidebar_idx = self.sidebar_items.len().saturating_sub(1);
        }
        self.reload_articles()?;
        Ok(())
    }

    pub fn reload_articles(&mut self) -> CoreResult<()> {
        let filter = self.current_filter();
        self.articles = self.repo.list_articles(&filter, 300)?;
        if self.selected_article_idx >= self.articles.len() {
            self.selected_article_idx = self.articles.len().saturating_sub(1);
        }
        Ok(())
    }

    pub fn current_filter(&self) -> ArticleFilter {
        if let Some(query) = &self.active_search {
            return ArticleFilter::Search(query.clone());
        }
        match self.sidebar_items.get(self.selected_sidebar_idx) {
            Some(FeedSidebarItem::All { .. }) | None => ArticleFilter::All,
            Some(FeedSidebarItem::Unread { .. }) => ArticleFilter::Unread,
            Some(FeedSidebarItem::Starred { .. }) => ArticleFilter::Starred,
            Some(FeedSidebarItem::Feed(feed)) => ArticleFilter::Feed(feed.id),
        }
    }

    pub fn selected_article(&self) -> Option<&Article> {
        self.articles.get(self.selected_article_idx)
    }

    pub fn selected_feed(&self) -> Option<&Feed> {
        match self.sidebar_items.get(self.selected_sidebar_idx) {
            Some(FeedSidebarItem::Feed(feed)) => Some(feed),
            _ => None,
        }
    }

    pub fn all_feeds(&self) -> Vec<Feed> {
        self.sidebar_items
            .iter()
            .filter_map(|item| match item {
                FeedSidebarItem::Feed(feed) => Some(feed.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn set_default_open_mode(&mut self, mode: DefaultOpenMode) {
        self.default_open_mode = mode;
        let _ = self.repo.set_setting("default_open_mode", mode.id());
        self.status_message = format!("Default open mode set to {}", mode.label());
    }

    pub fn open_selected_with_default_mode(
        &mut self,
        cmd_tx: &UnboundedSender<WorkerCommand>,
        target: OpenTarget,
    ) {
        match self.default_open_mode {
            DefaultOpenMode::ReaderMode => {
                self.open_selected_smart_reader(cmd_tx, target, false);
            }
            DefaultOpenMode::FullPage => {
                self.open_selected_live_in_browser(cmd_tx, target);
            }
        }
    }

    pub fn set_reader_theme(
        &mut self,
        theme: ReaderTheme,
        cmd_tx: &UnboundedSender<WorkerCommand>,
    ) {
        self.reader_theme = theme;
        let _ = self.repo.set_setting("reader_theme", theme.id());
        self.status_message = format!("Theme set to {}", theme.label());

        if self.has_terminal_browser
            && let Some(doc) = self.active_document.clone()
            && doc.clean_html.is_some()
        {
            let _ = cmd_tx.send(WorkerCommand::ApplyThemeToActiveDocument {
                document: Box::new(doc),
                theme,
            });
        }
    }

    pub fn set_article_read_in_memory(&mut self, article_id: i64, feed_id: i64, is_read: bool) {
        let mut changed = false;
        if let Some(article) = self.articles.iter_mut().find(|a| a.id == article_id)
            && article.is_read != is_read
        {
            article.is_read = is_read;
            changed = true;
        }
        if !changed {
            return;
        }

        let delta: isize = if is_read { -1 } else { 1 };
        for item in &mut self.sidebar_items {
            match item {
                FeedSidebarItem::All { unread } | FeedSidebarItem::Unread { unread } => {
                    *unread = (*unread as isize + delta).max(0) as usize;
                }
                FeedSidebarItem::Feed(feed) if feed.id == feed_id => {
                    feed.unread_count = (feed.unread_count as isize + delta).max(0) as usize;
                }
                _ => {}
            }
        }
    }

    pub fn toggle_article_starred_in_memory(&mut self, article_id: i64, is_starred: bool) {
        if let Some(article) = self.articles.iter_mut().find(|a| a.id == article_id) {
            article.is_starred = is_starred;
        }
        let delta: isize = if is_starred { 1 } else { -1 };
        for item in &mut self.sidebar_items {
            if let FeedSidebarItem::Starred { count } = item {
                *count = (*count as isize + delta).max(0) as usize;
            }
        }
    }

    pub fn force_reload_article(&mut self, cmd_tx: &UnboundedSender<WorkerCommand>) {
        let Some(article) = self
            .opened_article
            .clone()
            .or_else(|| self.selected_article().cloned())
        else {
            return;
        };
        self.opened_article = Some(article.clone());
        self.latest_reader_request_id = self.latest_reader_request_id.wrapping_add(1);
        self.is_loading = true;
        self.status_message = format!("Force reloading: {}", article.title);
        let _ = cmd_tx.send(WorkerCommand::OpenSmartReader {
            request_id: self.latest_reader_request_id,
            url: article.url,
            title: article.title,
            bypass_cache: true,
            target: OpenTarget::Split,
            theme: self.reader_theme,
        });
    }

    pub fn open_selected_smart_reader(
        &mut self,
        cmd_tx: &UnboundedSender<WorkerCommand>,
        target: OpenTarget,
        bypass_cache: bool,
    ) {
        let Some(article) = self.selected_article().cloned() else {
            return;
        };

        self.opened_article = Some(article.clone());

        if !article.is_read {
            let _ = self.repo.set_article_read(article.id, true);
            self.set_article_read_in_memory(article.id, article.feed_id, true);
        }

        self.latest_reader_request_id = self.latest_reader_request_id.wrapping_add(1);
        let request_id = self.latest_reader_request_id;
        self.is_loading = true;
        self.status_message = format!("Opening ({}): {}", target.label(), article.title);

        let _ = cmd_tx.send(WorkerCommand::OpenSmartReader {
            request_id,
            url: article.url,
            title: article.title,
            bypass_cache,
            target,
            theme: self.reader_theme,
        });
    }

    pub fn open_selected_live_in_browser(
        &mut self,
        cmd_tx: &UnboundedSender<WorkerCommand>,
        target: OpenTarget,
    ) {
        let Some(article) = self.selected_article().cloned() else {
            return;
        };

        self.opened_article = Some(article.clone());

        if !article.is_read {
            let _ = self.repo.set_article_read(article.id, true);
            self.set_article_read_in_memory(article.id, article.feed_id, true);
        }

        self.is_loading = true;
        self.status_message = format!("Opening live ({}): {}", target.label(), article.url);
        let _ = cmd_tx.send(WorkerCommand::OpenLiveInTerminalBrowser {
            url: article.url,
            title: article.title,
            target,
        });
    }

    pub fn export_toml_to_data_dir(&mut self) {
        let feeds = self.all_feeds();
        let target = self.data_dir.join("feeds.toml");
        match export_feeds_toml(&feeds).and_then(|toml| write_text_file(&target, &toml)) {
            Ok(()) => {
                self.status_message =
                    format!("Exported {} feeds to {}", feeds.len(), target.display());
            }
            Err(err) => {
                self.status_message = format!("Export failed: {err}");
            }
        }
    }

    pub fn handle_worker_event(&mut self, event: WorkerEvent) {
        match event {
            WorkerEvent::FeedAdded { title, inserted } => {
                self.is_loading = false;
                let _ = self.reload_feeds_and_articles();
                self.status_message = format!("Added '{title}' ({inserted} articles)");
            }
            WorkerEvent::FeedRefreshed { title, inserted } => {
                self.is_loading = false;
                let _ = self.reload_feeds_and_articles();
                self.status_message = format!("Refreshed '{title}' (+{inserted} new)");
            }
            WorkerEvent::AllRefreshed {
                total_inserted,
                failed,
            } => {
                self.is_loading = false;
                let _ = self.reload_feeds_and_articles();
                if failed > 0 {
                    self.status_message =
                        format!("Refreshed all (+{total_inserted} new, {failed} failed)");
                } else {
                    self.status_message = format!("Refreshed all feeds (+{total_inserted} new)");
                }
            }
            WorkerEvent::BrowserOpened { label } => {
                self.is_loading = false;
                self.status_message = label;
            }
            WorkerEvent::ReaderLoaded {
                request_id,
                document,
            } => {
                if request_id != self.latest_reader_request_id {
                    return;
                }
                self.is_loading = false;
                self.active_document = Some(*document);
            }
            WorkerEvent::Error(message) => {
                self.is_loading = false;
                self.status_message = format!("Error: {message}");
            }
        }
    }
}
