mod collection;
mod config;
mod extract;
mod fetch;
mod file;
mod http_url;
mod report;
mod site;
mod site_model;
mod state;

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::{
    config::Config,
    fetch::Fetcher,
    report::{CollectReport, OutputReport, RenderReport, RunReport, SourceReport},
    site_model::SiteModel,
    state::State,
};

#[derive(Parser)]
#[command(version, about = "Turn article lists into RSS and reading pages")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch configured sources and generate the site.
    Run(RunArgs),
    /// Fetch configured sources and save the rendering contract.
    Collect(CollectArgs),
    /// Generate RSS and reading pages from a rendering contract.
    Render(RenderArgs),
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

#[derive(Args)]
struct CollectArgs {
    #[arg(long, default_value = "sources.yml")]
    config: PathBuf,
    #[arg(long, default_value = "state.json")]
    state: PathBuf,
    #[arg(long, default_value = "site-model.json")]
    site_model: PathBuf,
    /// GitHub Actions run identifier stored in the rendering contract.
    #[arg(long)]
    collection_run_id: Option<String>,
    /// Path to the Chrome or Chromium executable for browser sources.
    #[arg(long)]
    chrome_path: Option<PathBuf>,
    /// Write diagnostics for this run to a JSON file.
    #[arg(long)]
    report: Option<PathBuf>,
}

#[derive(Args)]
struct RenderArgs {
    #[arg(long, default_value = "site-model.json")]
    site_model: PathBuf,
    #[arg(long, default_value = "public")]
    out: PathBuf,
    #[arg(long, default_value = "plain")]
    renderer: Renderer,
    #[arg(long, default_value = "renderer/rich")]
    rich_renderer_root: PathBuf,
    /// Write diagnostics for this run to a JSON file.
    #[arg(long)]
    report: Option<PathBuf>,
}

#[derive(Clone, Copy, Eq, PartialEq, ValueEnum)]
enum Renderer {
    Plain,
    Rich,
}

impl Renderer {
    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Rich => "rich",
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let Cli { command } = Cli::parse();
    match command {
        Command::Run(args) => run(args).await,
        Command::Collect(args) => collect_command(args).await,
        Command::Render(args) => render_command(args).await,
    }
}

async fn run(args: RunArgs) -> Result<()> {
    if let Some(report) = &args.report {
        validate_run_report_path(report, &args.config, &args.state, Some(&args.out), None)?;
    }

    let start = Instant::now();
    let mut report = RunReport::new();
    let outcome = run_collection_and_site(&args, &mut report).await;
    let saved = args.report.as_deref().map(|path| {
        let path = resolved_path(path)?;
        report.save(&path, start.elapsed(), &outcome)
    });
    finish_outcome(saved, outcome)
}

async fn collect_command(args: CollectArgs) -> Result<()> {
    if let Some(report) = &args.report {
        validate_run_report_path(
            report,
            &args.config,
            &args.state,
            None,
            Some(&args.site_model),
        )?;
    }
    if args
        .collection_run_id
        .as_deref()
        .is_some_and(|run_id| run_id.trim().is_empty())
    {
        bail!("--collection-run-id must not be empty");
    }

    let start = Instant::now();
    let mut report = CollectReport::new();
    let outcome = perform_collect(&args, &mut report).await;
    let saved = args.report.as_deref().map(|path| {
        let path = resolved_path(path)?;
        report.save(&path, start.elapsed(), &outcome)
    });
    finish_outcome(saved, outcome)
}

async fn render_command(args: RenderArgs) -> Result<()> {
    if let Some(report) = &args.report {
        let report = resolved_path(report)?;
        ensure!(
            report != resolved_path(&args.site_model)?,
            "--report must use a different file from --site-model"
        );
        ensure!(
            !report.starts_with(resolved_path(&args.out)?),
            "--report must be outside the site output directory"
        );
    }

    let start = Instant::now();
    let model = SiteModel::load(&args.site_model)?;
    let report = RenderReport::new(
        args.renderer.name(),
        model.schema_version,
        model.entries.len(),
    );
    let outcome = match args.renderer {
        Renderer::Plain => site::render_plain(&model, &args.out),
        Renderer::Rich => site::render_rich(&model, &args.out, &args.rich_renderer_root),
    };
    if let Ok(site) = &outcome {
        eprintln!(
            "Generated {} RSS feeds, {} entry pages, and {} date indexes with the {} renderer",
            site.feeds,
            site.entry_pages,
            site.date_indexes,
            args.renderer.name()
        );
    }
    let report_outcome = match &outcome {
        Ok(_) => Ok(()),
        Err(error) => Err(anyhow::anyhow!("{error:#}")),
    };
    let report_result = if let Some(path) = &args.report {
        report.save(
            &resolved_path(path)?,
            start.elapsed(),
            outcome.as_ref().ok().copied(),
            &report_outcome,
        )
    } else {
        Ok(())
    };
    if outcome.is_ok() {
        report_result?;
        Ok(())
    } else {
        if let Err(report_error) = report_result {
            eprintln!("{report_error:#}");
        }
        outcome.map(|_| ())
    }
}

fn validate_run_report_path(
    report: &Path,
    config: &Path,
    state: &Path,
    out: Option<&Path>,
    site_model: Option<&Path>,
) -> Result<()> {
    let report = resolved_path(report)?;
    ensure!(
        report != resolved_path(config)? && report != resolved_path(state)?,
        "--report must use a different file from --config and --state"
    );
    if let Some(out) = out {
        ensure!(
            !report.starts_with(resolved_path(out)?),
            "--report must be outside the site output directory"
        );
    }
    if let Some(site_model) = site_model {
        ensure!(
            report != resolved_path(site_model)?,
            "--report must use a different file from --site-model"
        );
    }
    Ok(())
}

fn finish_outcome<T>(saved: Option<Result<()>>, outcome: Result<T>) -> Result<T> {
    if outcome.is_ok() {
        if let Some(saved) = saved {
            saved?;
        }
    } else if let Some(Err(report_error)) = saved {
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

async fn perform_collect(args: &CollectArgs, report: &mut CollectReport) -> Result<()> {
    let config = Config::load(&args.config)?;
    let mut state = State::load(&args.state)?;
    let mut fetcher = Fetcher::new(args.chrome_path.clone())?;
    collect_configured_sources(&config, &mut state, &mut fetcher, &mut report.sources).await;
    ensure!(
        report.has_non_failed_source(),
        "all configured sources failed"
    );

    state.save(&args.state)?;
    let model = SiteModel::build(&config, &state, args.collection_run_id.clone(), Utc::now());
    model.save(&args.site_model)?;
    report.model_saved = true;
    eprintln!(
        "Saved {} entries to {} and the rendering contract to {}",
        model.entries.len(),
        args.state.display(),
        args.site_model.display()
    );
    Ok(())
}

async fn run_collection_and_site(args: &RunArgs, report: &mut RunReport) -> Result<()> {
    let config = Config::load(&args.config)?;
    let mut state = State::load(&args.state)?;
    let mut fetcher = Fetcher::new(args.chrome_path.clone())?;
    collect_configured_sources(&config, &mut state, &mut fetcher, &mut report.sources).await;
    if !report.has_non_failed_source() {
        bail!("all configured sources failed");
    }

    let start = Instant::now();
    let site = site::render(&config, &state, &args.out).context("generate RSS and daily pages")?;
    let saved = state.save(&args.state);
    let elapsed_ms = start.elapsed().as_millis();
    report.output = Some(OutputReport {
        feeds: site.feeds,
        daily_pages: site.daily_pages,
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

async fn collect_configured_sources(
    config: &Config,
    state: &mut State,
    fetcher: &mut Fetcher,
    reports: &mut Vec<SourceReport>,
) {
    for source in &config.sources {
        let start = Instant::now();
        let now = Utc::now();
        let retention_cutoff = source.recent_cutoff(now);
        let result = collection::collect_source(fetcher, source, config.timezone, now, state).await;
        let expired_articles = retention_cutoff
            .map(|cutoff| state.retain_since(&source.id, cutoff))
            .unwrap_or_default();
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
                SourceReport::collected(
                    source,
                    elapsed,
                    count,
                    added,
                    collected.stats,
                    error,
                    expired_articles,
                )
            }
            Err(error) => {
                let message = format!("{error:#}");
                eprintln!("{}: fetch failed after {elapsed} ms: {message}", source.id);
                SourceReport::failure(
                    source,
                    elapsed,
                    state.article_count(&source.id),
                    expired_articles,
                    message,
                )
            }
        };
        reports.push(source_report);
    }
    fetcher.close().await;
}
