mod app;
mod keymap;
mod ui;
mod worker;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui_image::picker::Picker;
use tokio::sync::mpsc;
use vt_rss_core::export::{
    export_feeds_opml, export_feeds_toml, parse_feeds_opml, parse_feeds_toml, write_text_file,
};
use vt_rss_core::storage::FeedRepository;
use vt_rss_core::{default_data_dir, default_db_path};

use crate::app::AppState;
use crate::keymap::handle_key_event;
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

    let picker = Picker::from_query_stdio().ok();
    let repo = FeedRepository::open(&db_path)?;
    let mut app = AppState::new(repo, data_dir, picker)?;

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();
    spawn_worker(db_path, cmd_rx, event_tx);

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let run_result = run_event_loop(&mut terminal, &mut app, &cmd_tx, &mut event_rx).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    run_result?;
    Ok(())
}

async fn run_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AppState,
    cmd_tx: &mpsc::UnboundedSender<worker::WorkerCommand>,
    event_rx: &mut mpsc::UnboundedReceiver<worker::WorkerEvent>,
) -> io::Result<()> {
    while !app.should_quit {
        while let Ok(worker_event) = event_rx.try_recv() {
            app.handle_worker_event(worker_event, cmd_tx);
        }

        terminal.draw(|frame| ui::render(frame, app))?;

        if event::poll(Duration::from_millis(40))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            handle_key_event(app, key, cmd_tx);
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
