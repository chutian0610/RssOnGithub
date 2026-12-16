use std::{cmp::Reverse, collections::BTreeMap, fs, path::Path};

use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use html_escape::encode_text;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{config::Config, file::write_file, state::State};

pub const SITE_MODEL_SCHEMA_VERSION: u64 = 1;

#[derive(Deserialize, Serialize)]
pub struct SiteModel {
    pub schema_version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection_run_id: Option<String>,
    pub generated_at: DateTime<Utc>,
    pub sources: Vec<SiteModelSource>,
    pub entries: Vec<SiteModelEntry>,
    pub latest: Vec<EntryRef>,
    pub archive: Vec<ArchiveYear>,
}

#[derive(Deserialize, Serialize)]
pub struct SiteModelSource {
    pub id: String,
    pub title: String,
    pub url: String,
    pub content_enabled: bool,
}

#[derive(Deserialize, Serialize)]
pub struct SiteModelEntry {
    pub source_id: String,
    pub entry_id: String,
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<DateTime<Utc>>,
    pub first_seen_at: DateTime<Utc>,
    pub archive_date: NaiveDate,
    pub date_basis: DateBasis,
    pub content_status: ContentStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_html: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DateBasis {
    Published,
    FirstSeen,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentStatus {
    Html,
    Pending,
    Disabled,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct EntryRef {
    pub source_id: String,
    pub entry_id: String,
}

#[derive(Deserialize, Serialize)]
pub struct ArchiveYear {
    pub year: i32,
    pub months: Vec<ArchiveMonth>,
}

#[derive(Deserialize, Serialize)]
pub struct ArchiveMonth {
    pub month: u32,
    pub days: Vec<ArchiveDay>,
}

#[derive(Deserialize, Serialize)]
pub struct ArchiveDay {
    pub date: NaiveDate,
    pub count: usize,
    pub entry_refs: Vec<EntryRef>,
}

impl SiteModel {
    pub fn build(
        config: &Config,
        state: &State,
        collection_run_id: Option<String>,
        generated_at: DateTime<Utc>,
    ) -> Self {
        let sources = config
            .sources
            .iter()
            .map(|source| SiteModelSource {
                id: source.id.clone(),
                title: source.title.clone(),
                url: source.url.to_string(),
                content_enabled: source.mode == crate::config::Mode::Rss || source.detail.is_some(),
            })
            .collect::<Vec<_>>();

        let mut entries = Vec::new();
        for source in &sources {
            let Some(records) = state.records(&source.id) else {
                continue;
            };
            for (url, record) in records {
                let effective_date = record.date();
                entries.push(SiteModelEntry {
                    source_id: source.id.clone(),
                    entry_id: entry_id(&source.id, url),
                    title: record.title.clone(),
                    url: url.clone(),
                    published_at: record.published,
                    first_seen_at: record.first_seen(),
                    archive_date: effective_date.with_timezone(&config.timezone).date_naive(),
                    date_basis: if record.published.is_some() {
                        DateBasis::Published
                    } else {
                        DateBasis::FirstSeen
                    },
                    content_status: if source.content_enabled {
                        if record.content.is_some() {
                            ContentStatus::Html
                        } else {
                            ContentStatus::Pending
                        }
                    } else {
                        ContentStatus::Disabled
                    },
                    summary_html: record
                        .summary
                        .as_deref()
                        .map(crate::extract::xml_text)
                        .map(|text| html_paragraph(&text)),
                    content_html: record.content.clone(),
                });
            }
        }

        let source_titles = sources
            .iter()
            .map(|source| (source.id.as_str(), source.title.as_str()))
            .collect::<BTreeMap<_, _>>();
        entries.sort_by(|left, right| {
            let left_date = left.published_at.unwrap_or(left.first_seen_at);
            let right_date = right.published_at.unwrap_or(right.first_seen_at);
            (
                Reverse(left_date),
                source_titles
                    .get(left.source_id.as_str())
                    .copied()
                    .unwrap_or_default(),
                left.url.as_str(),
            )
                .cmp(&(
                    Reverse(right_date),
                    source_titles
                        .get(right.source_id.as_str())
                        .copied()
                        .unwrap_or_default(),
                    right.url.as_str(),
                ))
        });

        let latest = entries
            .iter()
            .take(10)
            .map(|entry| entry.reference())
            .collect::<Vec<_>>();

        let mut days = BTreeMap::<NaiveDate, Vec<&SiteModelEntry>>::new();
        for entry in &entries {
            days.entry(entry.archive_date).or_default().push(entry);
        }
        let mut archive = days
            .into_iter()
            .map(|(date, day_entries)| {
                let entry_refs = day_entries
                    .iter()
                    .map(|entry| entry.reference())
                    .collect::<Vec<_>>();
                ArchiveDay {
                    date,
                    count: entry_refs.len(),
                    entry_refs,
                }
            })
            .collect::<Vec<_>>();
        archive.reverse();

        let archive = archive.into_iter().fold(
            BTreeMap::<i32, BTreeMap<u32, Vec<ArchiveDay>>>::new(),
            |mut years, day| {
                years
                    .entry(day.date.year())
                    .or_default()
                    .entry(day.date.month())
                    .or_default()
                    .push(day);
                years
            },
        );
        let archive = archive
            .into_iter()
            .rev()
            .map(|(year, months)| ArchiveYear {
                year,
                months: months
                    .into_iter()
                    .rev()
                    .map(|(month, days)| ArchiveMonth { month, days })
                    .collect(),
            })
            .collect::<Vec<_>>();

        Self {
            schema_version: SITE_MODEL_SCHEMA_VERSION,
            collection_run_id,
            generated_at,
            sources,
            entries,
            latest,
            archive,
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let data = fs::read(path).with_context(|| format!("read site model {}", path.display()))?;
        let model: Self = serde_json::from_slice(&data)
            .with_context(|| format!("parse site model {}", path.display()))?;
        model.validate()?;
        Ok(model)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_file(path, &serde_json::to_vec_pretty(self)?, 0o600)
            .with_context(|| format!("save site model {}", path.display()))
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema_version != SITE_MODEL_SCHEMA_VERSION {
            bail!(
                "unsupported site model schema_version {}; expected {}",
                self.schema_version,
                SITE_MODEL_SCHEMA_VERSION
            );
        }
        let source_ids = self
            .sources
            .iter()
            .map(|source| source.id.as_str())
            .collect::<Vec<_>>();
        for source in &self.sources {
            ensure!(
                !source.id.is_empty()
                    && source
                        .id
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
                "invalid source id {:?}; use lowercase ASCII letters, digits, and hyphens",
                source.id
            );
        }
        if source_ids.len()
            != source_ids
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
        {
            bail!("site model contains duplicate source IDs");
        }
        let mut entry_keys = std::collections::HashSet::new();
        for entry in &self.entries {
            if !source_ids.contains(&entry.source_id.as_str()) {
                bail!(
                    "entry {} references unknown source {}",
                    entry.entry_id,
                    entry.source_id
                );
            }
            if !entry_keys.insert((entry.source_id.as_str(), entry.entry_id.as_str())) {
                bail!(
                    "duplicate entry reference {}/{}",
                    entry.source_id,
                    entry.entry_id
                );
            }
        }
        for reference in self.latest.iter().chain(
            self.archive
                .iter()
                .flat_map(|year| year.months.iter().flat_map(|month| month.days.iter()))
                .flat_map(|day| day.entry_refs.iter()),
        ) {
            if !entry_keys.contains(&(reference.source_id.as_str(), reference.entry_id.as_str())) {
                bail!(
                    "entry reference {}/{} does not match an entry",
                    reference.source_id,
                    reference.entry_id
                );
            }
        }
        Ok(())
    }

    pub fn entry(&self, reference: &EntryRef) -> Option<&SiteModelEntry> {
        self.entries.iter().find(|entry| {
            entry.source_id == reference.source_id && entry.entry_id == reference.entry_id
        })
    }

    pub fn source(&self, source_id: &str) -> Option<&SiteModelSource> {
        self.sources.iter().find(|source| source.id == source_id)
    }
}

impl SiteModelEntry {
    pub fn reference(&self) -> EntryRef {
        EntryRef {
            source_id: self.source_id.clone(),
            entry_id: self.entry_id.clone(),
        }
    }
}

pub fn entry_id(source_id: &str, url: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(source_id.as_bytes());
    digest.update(b"\n");
    digest.update(url.as_bytes());
    format!("{:x}", digest.finalize())
}

fn html_paragraph(text: &str) -> String {
    format!("<p>{}</p>", encode_text(text))
}
