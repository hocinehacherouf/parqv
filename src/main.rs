mod app;
mod parquet_handler;
mod ui;

use std::io;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::runtime::Builder;

use crate::app::App;
use crate::parquet_handler::ParquetHandler;

#[derive(Parser, Debug)]
#[command(name = "parqv", about = "Terminal UI for browsing Parquet files")]
struct Args {
    /// Path to a single Parquet file
    file: PathBuf,
}

/// Restores the terminal on Drop, including when the loop panics.
struct TerminalGuard;
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

fn main() -> Result<()> {
    let args = Args::parse();

    let runtime = Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("failed to build tokio runtime")?;

    // Open the file BEFORE entering raw mode so any error prints normally.
    let handler = runtime
        .block_on(ParquetHandler::open(&args.file))
        .with_context(|| format!("failed to open {}", args.file.display()))?;

    let preview = runtime
        .block_on(handler.run_sql("SELECT * FROM t LIMIT 1000"))
        .context("failed to load Data tab preview")?;

    let app = App::new(handler, preview);

    enable_raw_mode().context("failed to enable raw mode")?;
    execute!(io::stdout(), EnterAlternateScreen).context("failed to enter alternate screen")?;
    let _guard = TerminalGuard;

    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))
        .context("failed to construct ratatui Terminal")?;

    app.run(&mut terminal, &runtime)?;
    Ok(())
}
