use std::path::PathBuf;

use chrono::Utc;
use tokio::sync::mpsc::UnboundedSender;
use vt_rss_core::domain::{
    Article, ArticleFilter, CoreResult, DefaultOpenMode, Feed, InlineSpan, ReaderBlock,
    ReaderDocument, ReaderTheme,
};
use vt_rss_core::export::{export_feeds_toml, write_text_file};
use vt_rss_core::history::NavigationHistory;
use vt_rss_core::reader::document_from_fallback_html;
use vt_rss_core::storage::FeedRepository;

use crate::agents::DetectedAgent;
use crate::browser::OpenTarget;
use crate::worker::{WorkerCommand, WorkerEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Feeds,
    Articles,
    Reader,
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
    LinkJump {
        input: String,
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
    AgentPicker {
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
    pub reader_scroll: u16,
    pub reader_fullscreen: bool,
    pub history: NavigationHistory,
    pub has_terminal_browser: bool,
    pub reader_theme: ReaderTheme,
    pub default_open_mode: DefaultOpenMode,
    pub detected_agents: Vec<DetectedAgent>,
    pub preferred_agent_id: Option<String>,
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
        detected_agents: Vec<DetectedAgent>,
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

        let preferred_agent_id = repo
            .get_setting("preferred_agent")?
            .filter(|id| detected_agents.iter().any(|a| a.id == id));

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
            reader_scroll: 0,
            reader_fullscreen: false,
            history: NavigationHistory::new(),
            has_terminal_browser,
            reader_theme,
            default_open_mode,
            detected_agents,
            preferred_agent_id,
            latest_reader_request_id: 0,
            needs_terminal_clear: false,
            modal: ModalState::None,
            status_message: "Ready".to_string(),
            is_loading: false,
            should_quit: false,
        };
        app.reload_feeds_and_articles()?;
        app.preview_selected_article();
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

    pub fn preview_selected_article(&mut self) {
        self.reader_scroll = 0;
        let Some(article) = self.selected_article().cloned() else {
            self.active_document = None;
            return;
        };

        if let Ok(Some(cached)) = self.repo.load_reader_cache(&article.url) {
            self.active_document = Some(cached);
            return;
        }

        if let Some(html) = article.content_html.filter(|h| !h.trim().is_empty()) {
            self.active_document = Some(document_from_fallback_html(
                &article.url,
                &article.title,
                article.author,
                Some(article.feed_title),
                &html,
            ));
            return;
        }

        let summary_text = article
            .summary
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Press Enter to open Reader Mode in terminal-browser, 'b' for live page, or 'z' for full-screen TUI Reader.".to_string());

        self.active_document = Some(ReaderDocument {
            url: article.url,
            title: article.title,
            byline: article.author,
            site_name: Some(article.feed_title),
            clean_html: None,
            requires_live_browser: false,
            blocks: vec![ReaderBlock::Paragraph(vec![InlineSpan::Plain(summary_text)])],
            links: Vec::new(),
            fetched_at: Utc::now(),
        });
    }

    pub fn active_agent(&self) -> Option<&DetectedAgent> {
        if let Some(pref) = &self.preferred_agent_id
            && let Some(agent) = self.detected_agents.iter().find(|a| a.id == pref)
        {
            return Some(agent);
        }
        self.detected_agents.first()
    }

    pub fn set_preferred_agent(
        &mut self,
        agent: DetectedAgent,
        cmd_tx: &UnboundedSender<WorkerCommand>,
    ) {
        self.preferred_agent_id = Some(agent.id.to_string());
        let _ = self.repo.set_setting("preferred_agent", agent.id);
        self.status_message = format!("Default agent set to {}", agent.name);
        let _ = cmd_tx.send(WorkerCommand::SetActiveAgent(agent));

        if self.has_terminal_browser
            && let Some(doc) = self.active_document.clone()
            && doc.clean_html.is_some()
        {
            let _ = cmd_tx.send(WorkerCommand::ApplyThemeToActiveDocument {
                document: Box::new(doc),
                theme: self.reader_theme,
            });
        }
    }

    pub fn attach_agent_to_opened_page(&mut self, cmd_tx: &UnboundedSender<WorkerCommand>) {
        let Some(agent) = self.active_agent().cloned() else {
            self.status_message =
                "No CLI agents detected (install agy, opencode, claude, codex, or gemini)"
                    .to_string();
            return;
        };

        let target = if self.reader_fullscreen {
            self.active_document
                .as_ref()
                .map(|doc| (doc.title.clone(), doc.url.clone()))
        } else {
            self.opened_article
                .as_ref()
                .map(|article| (article.title.clone(), article.url.clone()))
        };

        let Some((title, url)) = target else {
            self.status_message =
                "Open an article first (Enter/b/z), then press 'c' to attach AI".to_string();
            return;
        };

        self.is_loading = true;
        self.status_message = format!("Launching {} for '{title}'…", agent.name);
        let _ = cmd_tx.send(WorkerCommand::AttachAgentToUrl { agent, title, url });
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
                if self.has_terminal_browser {
                    self.open_selected_article(cmd_tx, false, Some(target));
                } else {
                    self.open_selected_article(cmd_tx, true, None);
                }
            }
            DefaultOpenMode::FullPage => {
                self.open_selected_live_in_browser(cmd_tx, target);
            }
            DefaultOpenMode::TextOnly => {
                self.open_selected_article(cmd_tx, true, None);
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
        self.status_message = format!("Reader theme set to {}", theme.label());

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

    pub fn force_reload_article(&mut self, cmd_tx: &UnboundedSender<WorkerCommand>) {
        let Some(article) = self
            .opened_article
            .clone()
            .or_else(|| self.selected_article().cloned())
        else {
            return;
        };

        self.opened_article = Some(article.clone());
        self.reader_scroll = 0;
        self.latest_reader_request_id = self.latest_reader_request_id.wrapping_add(1);
        let request_id = self.latest_reader_request_id;
        self.is_loading = true;
        self.status_message = format!("Force reloading (bypass cache): {}", article.title);

        let browser_target = if self.has_terminal_browser && !self.reader_fullscreen {
            Some(OpenTarget::Split)
        } else {
            None
        };
        let fallback_html = article
            .content_html
            .or_else(|| article.summary.map(|s| format!("<p>{s}</p>")));

        let _ = cmd_tx.send(WorkerCommand::FetchReader {
            request_id,
            url: article.url,
            fallback_title: article.title,
            fallback_byline: article.author,
            fallback_site: Some(article.feed_title),
            fallback_html,
            bypass_cache: true,
            browser_target,
            theme: self.reader_theme,
        });
    }

    pub fn open_selected_article(
        &mut self,
        cmd_tx: &UnboundedSender<WorkerCommand>,
        fullscreen: bool,
        browser_target: Option<OpenTarget>,
    ) {
        let Some(article) = self.selected_article().cloned() else {
            return;
        };

        self.opened_article = Some(article.clone());

        if !article.is_read {
            let _ = self.repo.set_article_read(article.id, true);
            let _ = self.reload_feeds_and_articles();
        }

        self.reader_scroll = 0;
        if self.reader_fullscreen != fullscreen {
            self.reader_fullscreen = fullscreen;
            self.needs_terminal_clear = true;
        }
        if fullscreen {
            self.active_pane = Pane::Reader;
        }
        self.history.reset(article.url.clone());
        self.latest_reader_request_id = self.latest_reader_request_id.wrapping_add(1);
        let request_id = self.latest_reader_request_id;
        self.is_loading = true;
        self.status_message = match browser_target {
            Some(target) => format!("Opening Reader ({}): {}", target.label(), article.title),
            None => format!("Loading article: {}", article.title),
        };

        let fallback_html = article
            .content_html
            .or_else(|| article.summary.map(|s| format!("<p>{s}</p>")));

        let _ = cmd_tx.send(WorkerCommand::FetchReader {
            request_id,
            url: article.url,
            fallback_title: article.title,
            fallback_byline: article.author,
            fallback_site: Some(article.feed_title),
            fallback_html,
            bypass_cache: false,
            browser_target,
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
            let _ = self.reload_feeds_and_articles();
        }

        if self.has_terminal_browser {
            self.is_loading = true;
            self.status_message = format!("Opening live ({}): {}", target.label(), article.url);
            let _ = cmd_tx.send(WorkerCommand::OpenLiveInTerminalBrowser {
                url: article.url,
                title: article.title,
                target,
            });
        } else {
            match open::that(&article.url) {
                Ok(()) => self.status_message = format!("Opened in OS browser: {}", article.url),
                Err(err) => self.status_message = format!("Browser open failed: {err}"),
            }
        }
    }

    pub fn navigate_to_url(&mut self, url: String, cmd_tx: &UnboundedSender<WorkerCommand>) {
        self.history.push(url.clone());
        self.reader_scroll = 0;
        self.latest_reader_request_id = self.latest_reader_request_id.wrapping_add(1);
        self.is_loading = true;
        self.status_message = format!("Following link: {url}");
        let _ = cmd_tx.send(WorkerCommand::FetchReader {
            request_id: self.latest_reader_request_id,
            url,
            fallback_title: "Web Page".to_string(),
            fallback_byline: None,
            fallback_site: None,
            fallback_html: None,
            bypass_cache: false,
            browser_target: None,
            theme: self.reader_theme,
        });
    }

    pub fn navigate_back(&mut self, cmd_tx: &UnboundedSender<WorkerCommand>) {
        if let Some(url) = self.history.go_back().map(ToString::to_string) {
            self.reader_scroll = 0;
            self.latest_reader_request_id = self.latest_reader_request_id.wrapping_add(1);
            self.is_loading = true;
            self.status_message = format!("Back: {url}");
            let _ = cmd_tx.send(WorkerCommand::FetchReader {
                request_id: self.latest_reader_request_id,
                url,
                fallback_title: "Web Page".to_string(),
                fallback_byline: None,
                fallback_site: None,
                fallback_html: None,
                bypass_cache: false,
                browser_target: None,
                theme: self.reader_theme,
            });
        } else {
            self.status_message = "At start of navigation history".to_string();
        }
    }

    pub fn navigate_forward(&mut self, cmd_tx: &UnboundedSender<WorkerCommand>) {
        if let Some(url) = self.history.go_forward().map(ToString::to_string) {
            self.reader_scroll = 0;
            self.latest_reader_request_id = self.latest_reader_request_id.wrapping_add(1);
            self.is_loading = true;
            self.status_message = format!("Forward: {url}");
            let _ = cmd_tx.send(WorkerCommand::FetchReader {
                request_id: self.latest_reader_request_id,
                url,
                fallback_title: "Web Page".to_string(),
                fallback_byline: None,
                fallback_site: None,
                fallback_html: None,
                bypass_cache: false,
                browser_target: None,
                theme: self.reader_theme,
            });
        } else {
            self.status_message = "At end of navigation history".to_string();
        }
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
                self.preview_selected_article();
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
                let doc = *document;
                if !self.has_terminal_browser || self.reader_fullscreen {
                    self.status_message = format!("{} ({} links)", doc.title, doc.links.len());
                }
                self.active_document = Some(doc);
            }
            WorkerEvent::Error(message) => {
                self.is_loading = false;
                self.status_message = format!("Error: {message}");
            }
        }
    }
}
