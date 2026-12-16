use std::{path::Path, time::Duration};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{
    collection::CollectionStats,
    config::{Mode, Source},
    file::write_file,
};

#[derive(Serialize)]
pub struct RunReport {
    schema_version: u8,
    started_at: DateTime<Utc>,
    elapsed_ms: u128,
    status: RunStatus,
    pub sources: Vec<SourceReport>,
    pub output: Option<OutputReport>,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum RunStatus {
    Success,
    PartialSuccess,
    Failed,
}

#[derive(Serialize)]
pub struct SourceReport {
    id: String,
    mode: Mode,
    elapsed_ms: u128,
    status: SourceStatus,
    articles: usize,
    new_articles: usize,
    retained_articles: usize,
    expired_articles: usize,
    #[serde(flatten)]
    stats: CollectionStats,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SourceStatus {
    Success,
    PartialSuccess,
    Failed,
}

#[derive(Serialize)]
pub struct OutputReport {
    pub feeds: usize,
    pub daily_pages: usize,
    pub elapsed_ms: u128,
    pub state_saved: bool,
}

#[derive(Serialize)]
pub struct CollectReport {
    schema_version: u8,
    started_at: DateTime<Utc>,
    elapsed_ms: u128,
    status: RunStatus,
    pub sources: Vec<SourceReport>,
    pub model_saved: bool,
    error: Option<String>,
}

impl CollectReport {
    pub fn new() -> Self {
        Self {
            schema_version: 1,
            started_at: Utc::now(),
            elapsed_ms: 0,
            status: RunStatus::Failed,
            sources: Vec::new(),
            model_saved: false,
            error: None,
        }
    }

    pub fn has_non_failed_source(&self) -> bool {
        self.source_statuses()
            .any(|status| status != SourceStatus::Failed)
    }

    pub fn save(mut self, path: &Path, elapsed: Duration, outcome: &Result<()>) -> Result<()> {
        self.elapsed_ms = elapsed.as_millis();
        self.status = report_status(&self.sources, outcome, &mut self.error);
        write_file(path, &serde_json::to_vec_pretty(&self)?, 0o600)
            .with_context(|| format!("save collection report {}", path.display()))
    }

    fn source_statuses(&self) -> impl Iterator<Item = SourceStatus> {
        self.sources.iter().map(|source| source.status)
    }
}

#[derive(Serialize)]
pub struct RenderReport {
    schema_version: u8,
    started_at: DateTime<Utc>,
    elapsed_ms: u128,
    status: RunStatus,
    pub renderer: &'static str,
    pub schema_version_input: u64,
    pub entries: usize,
    pub entry_pages: usize,
    pub date_indexes: usize,
    pub feeds: usize,
    pub state_saved: bool,
    error: Option<String>,
}

impl RenderReport {
    pub fn new(renderer: &'static str, schema_version_input: u64, entries: usize) -> Self {
        Self {
            schema_version: 1,
            started_at: Utc::now(),
            elapsed_ms: 0,
            status: RunStatus::Failed,
            renderer,
            schema_version_input,
            entries,
            entry_pages: 0,
            date_indexes: 0,
            feeds: 0,
            state_saved: false,
            error: None,
        }
    }

    pub fn save(
        mut self,
        path: &Path,
        elapsed: Duration,
        output: Option<crate::site::RenderedSite>,
        outcome: &Result<()>,
    ) -> Result<()> {
        self.elapsed_ms = elapsed.as_millis();
        self.status = report_status(&[], outcome, &mut self.error);
        if let Some(site) = output {
            self.entry_pages = site.entry_pages;
            self.date_indexes = site.date_indexes;
            self.feeds = site.feeds;
        }
        write_file(path, &serde_json::to_vec_pretty(&self)?, 0o600)
            .with_context(|| format!("save render report {}", path.display()))
    }
}

impl RunReport {
    pub fn new() -> Self {
        Self {
            schema_version: 1,
            started_at: Utc::now(),
            elapsed_ms: 0,
            status: RunStatus::Failed,
            sources: Vec::new(),
            output: None,
            error: None,
        }
    }

    pub fn has_non_failed_source(&self) -> bool {
        self.source_statuses()
            .any(|status| status != SourceStatus::Failed)
    }

    pub fn save(mut self, path: &Path, elapsed: Duration, outcome: &Result<()>) -> Result<()> {
        self.elapsed_ms = elapsed.as_millis();
        self.status = report_status(&self.sources, outcome, &mut self.error);
        write_file(path, &serde_json::to_vec_pretty(&self)?, 0o600)
            .with_context(|| format!("save run report {}", path.display()))
    }

    fn source_statuses(&self) -> impl Iterator<Item = SourceStatus> {
        self.sources.iter().map(|source| source.status)
    }
}

fn report_status(
    sources: &[SourceReport],
    outcome: &Result<()>,
    error: &mut Option<String>,
) -> RunStatus {
    match outcome {
        Err(value) => {
            *error = Some(format!("{value:#}"));
            RunStatus::Failed
        }
        Ok(())
            if sources
                .iter()
                .any(|source| source.status != SourceStatus::Success) =>
        {
            RunStatus::PartialSuccess
        }
        Ok(()) => RunStatus::Success,
    }
}

impl SourceReport {
    pub fn collected(
        source: &Source,
        elapsed_ms: u128,
        articles: usize,
        new_articles: usize,
        stats: CollectionStats,
        error: Option<String>,
        expired_articles: usize,
    ) -> Self {
        Self {
            id: source.id.clone(),
            mode: source.mode,
            elapsed_ms,
            status: if error.is_some() {
                SourceStatus::PartialSuccess
            } else {
                SourceStatus::Success
            },
            articles,
            new_articles,
            retained_articles: 0,
            expired_articles,
            stats,
            error,
        }
    }

    pub fn failure(
        source: &Source,
        elapsed_ms: u128,
        retained_articles: usize,
        expired_articles: usize,
        error: String,
    ) -> Self {
        Self {
            id: source.id.clone(),
            mode: source.mode,
            elapsed_ms,
            status: SourceStatus::Failed,
            articles: 0,
            new_articles: 0,
            retained_articles,
            expired_articles,
            stats: CollectionStats::default(),
            error: Some(error),
        }
    }
}
