use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs,
    io::ErrorKind,
    path::Path,
};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{extract::Article, file::write_file};

#[derive(Default, Deserialize, Serialize)]
pub struct State {
    sources: BTreeMap<String, BTreeMap<String, Record>>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Record {
    pub(crate) title: String,
    pub(crate) published: Option<DateTime<Utc>>,
    first_seen: DateTime<Utc>,
    pub(crate) summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) content: Option<String>,
    #[serde(default)]
    pub(crate) content_fetched: bool,
}

impl Record {
    pub(crate) fn date(&self) -> DateTime<Utc> {
        self.published.unwrap_or(self.first_seen)
    }

    pub(crate) fn first_seen(&self) -> DateTime<Utc> {
        self.first_seen
    }
}

impl State {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(data) => serde_json::from_slice(&data)
                .with_context(|| format!("parse state {}", path.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("read state {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_file(path, &serde_json::to_vec_pretty(self)?, 0o600)
            .with_context(|| format!("save state {}", path.display()))
    }

    pub fn article_count(&self, source: &str) -> usize {
        self.sources.get(source).map_or(0, BTreeMap::len)
    }

    pub fn records(&self, source: &str) -> Option<&BTreeMap<String, Record>> {
        self.sources.get(source)
    }

    pub(crate) fn has_fetchable_content(
        &self,
        source: &str,
        url: &str,
        require_fetched_content: bool,
    ) -> bool {
        let Some(record) = self.records(source).and_then(|records| records.get(url)) else {
            return false;
        };
        if !require_fetched_content {
            return record.content.is_some();
        }
        record.content.is_some() && record.content_fetched
    }

    pub fn published_date(&self, source: &str, url: &str) -> Option<DateTime<Utc>> {
        self.records(source)?.get(url)?.published
    }

    pub fn merge(&mut self, source: &str, articles: Vec<Article>, now: DateTime<Utc>) -> usize {
        let records = self.sources.entry(source.to_owned()).or_default();
        let mut added = 0;

        for article in articles {
            match records.entry(article.url) {
                Entry::Occupied(mut entry) => {
                    let record = entry.get_mut();
                    record.title = article.title;
                    record.published = article.published.or(record.published);
                    record.summary = article.summary.or(record.summary.take());
                    let content_fetched = article.content_fetched;
                    record.content = article.content.or(record.content.take());
                    record.content_fetched = record.content_fetched || content_fetched;
                }
                Entry::Vacant(entry) => {
                    entry.insert(Record {
                        title: article.title,
                        published: article.published,
                        first_seen: now,
                        summary: article.summary,
                        content: article.content,
                        content_fetched: article.content_fetched,
                    });
                    added += 1;
                }
            }
        }

        added
    }

    pub(crate) fn retain_since(&mut self, source: &str, cutoff: DateTime<Utc>) -> usize {
        let Some(records) = self.sources.get_mut(source) else {
            return 0;
        };
        let before = records.len();
        records.retain(|_, record| record.date() >= cutoff);
        let removed = before - records.len();
        if records.is_empty() {
            self.sources.remove(source);
        }
        removed
    }
}
