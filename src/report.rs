use std::{path::Path, time::Duration};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{
    collection::CollectionStats,
    config::{Mode, Source},
    file::write_file,
    site::GeneratedSite,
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
    #[serde(flatten)]
    pub site: GeneratedSite,
    pub elapsed_ms: u128,
    pub state_saved: bool,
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
        self.status = match outcome {
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                RunStatus::Failed
            }
            Ok(())
                if self
                    .source_statuses()
                    .any(|status| status != SourceStatus::Success) =>
            {
                RunStatus::PartialSuccess
            }
            Ok(()) => RunStatus::Success,
        };
        write_file(path, &serde_json::to_vec_pretty(&self)?, 0o600)
            .with_context(|| format!("save run report {}", path.display()))
    }

    fn source_statuses(&self) -> impl Iterator<Item = SourceStatus> {
        self.sources.iter().map(|source| source.status)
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
            stats,
            error,
        }
    }

    pub fn failure(
        source: &Source,
        elapsed_ms: u128,
        retained_articles: usize,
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
            stats: CollectionStats::default(),
            error: Some(error),
        }
    }
}
