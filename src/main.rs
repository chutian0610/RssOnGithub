mod collection;
mod config;
mod extract;
mod fetch;
mod file;
mod http_url;
mod report;
mod site;
mod state;

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use clap::{Args, Parser, Subcommand};

use crate::{
    config::Config,
    fetch::Fetcher,
    report::{OutputReport, RunReport, SourceReport},
    state::State,
};

#[derive(Parser)]
#[command(version, about = "Turn article lists into RSS and daily pages")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch configured sources and generate the site.
    Run(RunArgs),
}

#[derive(Args)]
struct RunArgs {
    #[arg(long, default_value = "sources.yml")]
    config: PathBuf,
    #[arg(long, default_value = "state.json")]
    state: PathBuf,
    #[arg(long, default_value = "public")]
    out: PathBuf,
    /// Path to the Chrome or Chromium executable for browser sources.
    #[arg(long)]
    chrome_path: Option<PathBuf>,
    /// Write diagnostics for this run to a JSON file.
    #[arg(long)]
    report: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let Cli { command } = Cli::parse();
    match command {
        Command::Run(args) => run(args).await,
    }
}

async fn run(args: RunArgs) -> Result<()> {
    if let Some(report) = &args.report {
        let report = resolved_path(report)?;
        ensure!(
            report != resolved_path(&args.config)? && report != resolved_path(&args.state)?,
            "--report must use a different file from --config and --state"
        );
        ensure!(
            !report.starts_with(resolved_path(&args.out)?),
            "--report must be outside the site output directory"
        );
    }

    let start = Instant::now();
    let mut report = RunReport::new();
    let outcome = collect(&args, &mut report).await;
    if let Some(path) = &args.report
        && let Err(report_error) = report.save(path, start.elapsed(), &outcome)
    {
        if outcome.is_ok() {
            return Err(report_error);
        }
        eprintln!("{report_error:#}");
    }
    outcome
}

fn resolved_path(path: &Path) -> Result<PathBuf> {
    if let Ok(canonical) = path.canonicalize() {
        return Ok(canonical);
    }
    if let Some(name) = path.file_name() {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        return Ok(resolved_path(parent)?.join(name));
    }
    Ok(std::path::absolute(path)?)
}

async fn collect(args: &RunArgs, report: &mut RunReport) -> Result<()> {
    let config = Config::load(&args.config)?;
    let mut state = State::load(&args.state)?;
    let mut fetcher = Fetcher::new(args.chrome_path.clone())?;

    for source in &config.sources {
        let start = Instant::now();
        let result =
            collection::collect_source(&mut fetcher, source, config.timezone, &state).await;
        let elapsed = start.elapsed().as_millis();
        let source_report = match result {
            Ok(collected) => {
                let count = collected.articles.len();
                let added = state.merge(&source.id, collected.articles, Utc::now());
                eprintln!("{}: {count} articles, {added} new, {elapsed} ms", source.id);
                let error = (!collected.errors.is_empty()).then(|| collected.errors.join("\n"));
                if let Some(error) = &error {
                    eprintln!("{}: partial success: {error}", source.id);
                }
                SourceReport::collected(source, elapsed, count, added, collected.stats, error)
            }
            Err(error) => {
                let message = format!("{error:#}");
                eprintln!("{}: fetch failed after {elapsed} ms: {message}", source.id);
                SourceReport::failure(source, elapsed, state.article_count(&source.id), message)
            }
        };
        report.sources.push(source_report);
    }

    fetcher.close().await;
    if !report.has_non_failed_source() {
        bail!("all configured sources failed");
    }

    let start = Instant::now();
    let site = site::render(&config, &state, &args.out).context("generate RSS and daily pages")?;
    let saved = state.save(&args.state);
    let elapsed_ms = start.elapsed().as_millis();
    report.output = Some(OutputReport {
        site,
        elapsed_ms,
        state_saved: saved.is_ok(),
    });
    saved?;
    eprintln!(
        "Generated output in {elapsed_ms} ms at {}",
        args.out.display()
    );
    Ok(())
}
