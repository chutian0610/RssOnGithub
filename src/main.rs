mod config;
mod fetch;
mod output;

use std::{path::PathBuf, time::Instant};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use clap::{Parser, Subcommand};

use crate::{config::Config, fetch::Fetcher, output::State};

#[derive(Parser)]
#[command(version, about = "Turn article lists into RSS and daily pages")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch configured sources and generate the site.
    Run {
        #[arg(long, default_value = "sources.yml")]
        config: PathBuf,
        #[arg(long, default_value = "state.json")]
        state: PathBuf,
        #[arg(long, default_value = "public")]
        out: PathBuf,
        /// Path to the Chrome or Chromium executable for browser sources.
        #[arg(long)]
        chrome_path: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let Cli { command } = Cli::parse();
    match command {
        Command::Run {
            config,
            state,
            out,
            chrome_path,
        } => run(config, state, out, chrome_path).await,
    }
}

async fn run(
    config_path: PathBuf,
    state_path: PathBuf,
    out: PathBuf,
    chrome_path: Option<PathBuf>,
) -> Result<()> {
    let config = Config::load(&config_path)?;
    let mut state = State::load(&state_path)?;
    let mut fetcher = Fetcher::new(chrome_path)?;
    let mut succeeded = 0;

    for source in &config.sources {
        let start = Instant::now();
        let result = fetcher.fetch(source, config.timezone).await;
        let elapsed = start.elapsed().as_millis();
        match result {
            Ok(articles) => {
                let count = articles.len();
                let added = state.merge(&source.id, articles, Utc::now());
                succeeded += 1;
                eprintln!("{}: {count} articles, {added} new, {elapsed} ms", source.id);
            }
            Err(error) => {
                eprintln!("{}: fetch failed after {elapsed} ms: {error:#}", source.id);
            }
        }
    }

    fetcher.close().await;
    if succeeded == 0 {
        bail!("all configured sources failed");
    }

    let start = Instant::now();
    output::render(&config, &state, &out).context("generate RSS and daily pages")?;
    state.save(&state_path)?;
    eprintln!(
        "Generated output in {} ms at {}",
        start.elapsed().as_millis(),
        out.display()
    );
    Ok(())
}
