use std::{
    collections::HashSet,
    fs,
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use regex::Regex;
use scraper::Selector;
use serde::{Deserialize, Deserializer, Serialize, de};
use url::Url;

use crate::http_url::parse_http_url;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_timezone")]
    pub timezone: Tz,
    pub sources: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub id: String,
    pub title: String,
    #[serde(deserialize_with = "deserialize_url")]
    pub url: Url,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: NonZeroU64,
    pub recent_days: Option<NonZeroU64>,
    pub wait_for: Option<Css>,
    #[serde(default)]
    pub selectors: Option<Selectors>,
    pub pagination: Option<Pagination>,
    pub detail: Option<Detail>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pagination {
    pub next: Css,
    #[serde(default = "one_page")]
    pub max_pages: NonZeroUsize,
    #[serde(default)]
    pub max_items: Option<NonZeroUsize>,
    #[serde(default = "default_delay_seconds")]
    pub delay_seconds: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detail {
    #[serde(default)]
    pub mode: Option<FetchMode>,
    pub content: Css,
    #[serde(default)]
    pub exclude: Vec<Css>,
    #[serde(default = "default_detail_limit")]
    pub max_per_run: NonZeroUsize,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Http,
    Browser,
    Rss,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FetchMode {
    #[default]
    Http,
    Browser,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selectors {
    pub item: Css,
    pub title: Css,
    pub link: Css,
    pub date: Option<Css>,
    pub date_pattern: Option<DatePattern>,
    pub summary: Option<Css>,
}

pub struct DatePattern(Regex);

impl DatePattern {
    pub fn extract<'a>(&self, value: &'a str) -> Option<&'a str> {
        self.0
            .captures(value)?
            .get(1)
            .map(|capture| capture.as_str())
    }
}

impl<'de> Deserialize<'de> for DatePattern {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let pattern = String::deserialize(deserializer)?;
        let regex = Regex::new(&pattern).map_err(de::Error::custom)?;
        if regex.captures_len() != 2 {
            return Err(de::Error::custom(
                "date_pattern must have exactly one capture group",
            ));
        }
        Ok(Self(regex))
    }
}

pub struct Css {
    pub text: String,
    pub parsed: Selector,
}

impl<'de> Deserialize<'de> for Css {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let parsed = Selector::parse(&text).map_err(|error| {
            de::Error::custom(format!("invalid CSS selector {text:?}: {error:?}"))
        })?;
        Ok(Self { text, parsed })
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let data = fs::read(path).with_context(|| format!("read config {}", path.display()))?;
        let config: Self = serde_yaml_ng::from_slice(&data)
            .with_context(|| format!("parse config {}", path.display()))?;
        ensure!(!config.sources.is_empty(), "configure at least one source");

        let mut ids = HashSet::new();
        for source in &config.sources {
            ensure!(
                !source.id.is_empty()
                    && source
                        .id
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
                "invalid source id {:?}; use lowercase ASCII letters, digits, and hyphens",
                source.id
            );
            ensure!(
                ids.insert(&source.id),
                "duplicate source id {:?}",
                source.id
            );
            ensure!(
                !source.title.trim().is_empty(),
                "source {} needs a title",
                source.id
            );
            if source.recent_days.is_some() {
                match source.mode {
                    Mode::Rss => {}
                    Mode::Http | Mode::Browser => {
                        let selectors = source.selectors.as_ref().with_context(|| {
                            format!(
                                "{} source {} needs selectors",
                                source.mode.name(),
                                source.id
                            )
                        })?;
                        ensure!(
                            selectors.date.is_some(),
                            "source {} needs a date selector for recent_days",
                            source.id
                        );
                    }
                }
            }
            match source.mode {
                Mode::Rss => {
                    ensure!(
                        source.selectors.is_none(),
                        "rss source {} must not define selectors",
                        source.id
                    );
                    ensure!(
                        source.pagination.is_none(),
                        "rss source {} must not define pagination",
                        source.id
                    );
                }
                Mode::Http | Mode::Browser => {
                    let selectors = source.selectors.as_ref().with_context(|| {
                        format!(
                            "{} source {} needs selectors",
                            source.mode.name(),
                            source.id
                        )
                    })?;
                    ensure!(
                        selectors.date_pattern.is_none() || selectors.date.is_some(),
                        "source {} needs a date selector for date_pattern",
                        source.id
                    );
                }
            }
        }
        Ok(config)
    }
}

impl Source {
    pub(crate) fn recent_cutoff(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.recent_days
            .and_then(|days| now.checked_sub_signed(Duration::days(days.get() as i64)))
    }
}

fn deserialize_url<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Url, D::Error> {
    let value = String::deserialize(deserializer)?;
    parse_http_url(&value).map_err(de::Error::custom)
}

fn default_timeout() -> NonZeroU64 {
    NonZeroU64::new(30).unwrap()
}

fn default_timezone() -> Tz {
    chrono_tz::Asia::Shanghai
}

fn one_page() -> NonZeroUsize {
    NonZeroUsize::MIN
}

fn default_delay_seconds() -> u64 {
    1
}

impl Mode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Browser => "browser",
            Self::Rss => "rss",
        }
    }
}

fn default_detail_limit() -> NonZeroUsize {
    NonZeroUsize::new(10).unwrap()
}
