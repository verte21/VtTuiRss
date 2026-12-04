mod app;
mod browser;
mod keymap;
mod reader_server;
mod ui;
mod worker;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use crossterm::cursor::Show;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;
use vt_rss_core::export::{
    export_feeds_opml, export_feeds_toml, parse_feeds_opml, parse_feeds_toml, write_text_file,
};
use vt_rss_core::storage::FeedRepository;
use vt_rss_core::{default_data_dir, default_db_path};

use crate::app::AppState;
use crate::keymap::handle_key_event;
use crate::reader_server::LocalReaderServer;
use crate::worker::spawn_worker;

#[derive(Parser)]
#[command(
    name = "vt-tui-rss",
    version,
    about = "Fast terminal RSS reader with built-in browser-like Reader Mode"
)]
struct Cli {
    #[arg(long)]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    Import {
        path: PathBuf,
    },
    Export {
        path: PathBuf,
        #[arg(long, value_enum, default_value = "toml")]
        format: ExportFormat,
    },
}

#[derive(Clone, ValueEnum)]
enum ExportFormat {
    Toml,
    Opml,
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, Clear(ClearType::All))?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, LeaveAlternateScreen, Show);
    }
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, LeaveAlternateScreen, Show);
        default_hook(info);
    }));
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let db_path = cli.db.unwrap_or_else(default_db_path);
    let data_dir = db_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir);

    if let Some(command) = cli.command {
        run_cli_command(command, &db_path)?;
        return Ok(());
    }

    let has_terminal_browser = browser::TerminalBrowser::detect().is_some();
    let (close_tx, close_rx) = mpsc::unbounded_channel();
    let reader_server = if has_terminal_browser {
        LocalReaderServer::start(close_tx).await.ok()
    } else {
        None
    };

    let repo = FeedRepository::open(&db_path)?;
    let mut app = AppState::new(repo, data_dir, has_terminal_browser)?;

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();
    spawn_worker(db_path, reader_server, cmd_rx, close_rx, event_tx);

    install_panic_hook();
    let _terminal_guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;

    let stop_input = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop_input);
    let (input_tx, mut input_rx) = mpsc::unbounded_channel();
    let input_thread = std::thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match event::poll(Duration::from_millis(120)) {
                Ok(true) => {
                    if let Ok(ev) = event::read()
                        && input_tx.send(ev).is_err()
                    {
                        break;
                    }
                }
                Ok(false) => {}
                Err(_) => break,
            }
        }
    });

    let run_result = run_event_loop(
        &mut terminal,
        &mut app,
        &cmd_tx,
        &mut input_rx,
        &mut event_rx,
    )
    .await;

    stop_input.store(true, Ordering::Relaxed);
    let _ = input_thread.join();

    run_result?;
    Ok(())
}

async fn run_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AppState,
    cmd_tx: &mpsc::UnboundedSender<worker::WorkerCommand>,
    input_rx: &mut mpsc::UnboundedReceiver<Event>,
    event_rx: &mut mpsc::UnboundedReceiver<worker::WorkerEvent>,
) -> io::Result<()> {
    let mut dirty = true;

    while !app.should_quit {
        if dirty {
            if app.needs_terminal_clear {
                execute!(terminal.backend_mut(), Clear(ClearType::All))?;
                terminal.autoresize()?;
                app.needs_terminal_clear = false;
            }
            terminal.draw(|frame| ui::render(frame, app))?;
            dirty = false;
        }

        tokio::select! {
            maybe_input = input_rx.recv() => {
                let Some(ev) = maybe_input else {
                    break;
                };
                match ev {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        handle_key_event(app, key, cmd_tx);
                        dirty = true;
                    }
                    Event::Resize(_, _) => {
                        app.needs_terminal_clear = true;
                        dirty = true;
                    }
                    _ => {}
                }
                while let Ok(queued) = input_rx.try_recv() {
                    match queued {
                        Event::Key(key) if key.kind == KeyEventKind::Press => {
                            handle_key_event(app, key, cmd_tx);
                        }
                        Event::Resize(_, _) => {
                            app.needs_terminal_clear = true;
                        }
                        _ => {}
                    }
                    if app.should_quit {
                        break;
                    }
                }
            }
            maybe_worker = event_rx.recv() => {
                let Some(worker_event) = maybe_worker else {
                    break;
                };
                app.handle_worker_event(worker_event);
                while let Ok(queued) = event_rx.try_recv() {
                    app.handle_worker_event(queued);
                }
                dirty = true;
            }
        }
    }
    Ok(())
}

fn run_cli_command(
    command: Commands,
    db_path: &PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    let repo = FeedRepository::open(db_path)?;
    match command {
        Commands::Import { path } => {
            let content = std::fs::read_to_string(&path)?;
            let is_opml = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("opml") || ext.eq_ignore_ascii_case("xml")
                });
            let feeds = if is_opml {
                parse_feeds_opml(&content)?
            } else {
                parse_feeds_toml(&content)?
            };
            let count = feeds.len();
            for feed in feeds {
                repo.upsert_feed(&feed)?;
            }
            println!("Imported {count} feeds into {}", db_path.display());
        }
        Commands::Export { path, format } => {
            let feeds = repo.list_feeds()?;
            let serialized = match format {
                ExportFormat::Toml => export_feeds_toml(&feeds)?,
                ExportFormat::Opml => export_feeds_opml(&feeds),
            };
            write_text_file(&path, &serialized)?;
            println!("Exported {} feeds to {}", feeds.len(), path.display());
        }
    }
    Ok(())
}
