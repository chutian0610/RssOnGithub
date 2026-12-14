use std::{collections::HashSet, fs, num::NonZeroUsize, path::Path};

use anyhow::{Context, Result, ensure};
use chrono_tz::Tz;
use regex::Regex;
use scraper::Selector;
use serde::{Deserialize, Deserializer, Serialize, de};
use url::Url;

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
    pub timeout_seconds: u64,
    pub wait_for: Option<Css>,
    pub selectors: Selectors,
    pub pagination: Option<Pagination>,
    pub detail: Option<Detail>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pagination {
    pub next: Css,
    #[serde(default = "one_page")]
    pub max_pages: NonZeroUsize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detail {
    pub content: Css,
    #[serde(default)]
    pub exclude: Vec<Css>,
    #[serde(default = "default_detail_limit")]
    pub max_per_run: NonZeroUsize,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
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
            ensure!(
                source.timeout_seconds > 0,
                "source {} needs a positive timeout",
                source.id
            );
            ensure!(
                source.selectors.date_pattern.is_none() || source.selectors.date.is_some(),
                "source {} needs a date selector for date_pattern",
                source.id
            );
        }
        Ok(config)
    }
}

fn deserialize_url<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Url, D::Error> {
    let value = String::deserialize(deserializer)?;
    let url = Url::parse(&value).map_err(de::Error::custom)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(de::Error::custom(
            "URL must use HTTP(S) without user credentials",
        ));
    }
    Ok(url)
}

fn default_timeout() -> u64 {
    30
}

fn default_timezone() -> Tz {
    chrono_tz::Asia::Shanghai
}

fn one_page() -> NonZeroUsize {
    NonZeroUsize::MIN
}

fn default_detail_limit() -> NonZeroUsize {
    NonZeroUsize::new(10).unwrap()
}
