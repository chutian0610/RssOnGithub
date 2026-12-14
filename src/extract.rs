use ammonia::{Builder, UrlRelative};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use scraper::{ElementRef, Html};
use url::Url;

use crate::config::{Detail, Selectors, Source};

pub struct Article {
    pub title: String,
    pub url: String,
    pub published: Option<DateTime<Utc>>,
    pub summary: Option<String>,
    pub content: Option<String>,
}

pub struct ListedArticle {
    pub article: Article,
    pub date_failed: bool,
}

pub struct Listing {
    pub articles: Vec<ListedArticle>,
    pub next: Result<Option<Url>>,
}

pub fn listing(html: &str, base: &Url, source: &Source, timezone: Tz) -> Listing {
    let document = Html::parse_document(html);
    let selectors = &source.selectors;
    let now = Utc::now();
    let mut articles = Vec::new();

    for item in document.select(&selectors.item.parsed) {
        let title = item
            .select(&selectors.title.parsed)
            .next()
            .map(element_text);
        let url = item
            .select(&selectors.link.parsed)
            .next()
            .and_then(|element| element.attr("href"))
            .and_then(|href| article_url(base, href));
        let (Some(title), Some(url)) = (title.filter(|title| !title.is_empty()), url) else {
            continue;
        };
        let date = publication_date(item, selectors, timezone);
        let date_failed = date.is_err();
        let published = date.unwrap_or_default();
        if published.is_some_and(|date| date > now) {
            continue;
        }
        let summary = selectors
            .summary
            .as_ref()
            .and_then(|selector| item.select(&selector.parsed).next())
            .map(element_text)
            .filter(|text| !text.is_empty());
        articles.push(ListedArticle {
            article: Article {
                title,
                url: url.into(),
                published,
                summary,
                content: None,
            },
            date_failed,
        });
    }

    let next = source
        .pagination
        .as_ref()
        .and_then(|pagination| document.select(&pagination.next.parsed).next())
        .and_then(|element| element.attr("href"))
        .map(|href| {
            article_url(base, href).with_context(|| format!("invalid next page link {href:?}"))
        })
        .transpose();
    Listing { articles, next }
}

pub fn content(html: &str, base: Url, detail: &Detail) -> Result<String> {
    let mut document = Html::parse_document(html);
    let body = document
        .select(&detail.content.parsed)
        .next()
        .with_context(|| format!("no content matched {}", detail.content.text))?;
    let body_id = body.id();
    let excluded: Vec<_> = detail
        .exclude
        .iter()
        .flat_map(|selector| body.select(&selector.parsed))
        .map(|element| element.id())
        .collect();
    for id in excluded {
        if let Some(mut node) = document.tree.get_mut(id) {
            node.detach();
        }
    }
    let body = document
        .tree
        .get(body_id)
        .and_then(ElementRef::wrap)
        .context("article body is missing")?;
    let content = Builder::default()
        .url_relative(UrlRelative::RewriteWithBase(base))
        .clean(&xml_text(&body.inner_html()))
        .to_string();
    ensure!(!content.trim().is_empty(), "article content is empty");
    Ok(content)
}

fn article_url(base: &Url, href: &str) -> Option<Url> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let mut url = base.join(href).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

fn publication_date(
    item: ElementRef<'_>,
    selectors: &Selectors,
    timezone: Tz,
) -> Result<Option<DateTime<Utc>>> {
    let Some(selector) = &selectors.date else {
        return Ok(None);
    };
    let element = item
        .select(&selector.parsed)
        .next()
        .context("date element is missing")?;
    let value = element
        .attr("datetime")
        .map(str::to_owned)
        .unwrap_or_else(|| element_text(element));
    let value = value.trim();
    let value = match &selectors.date_pattern {
        Some(pattern) => pattern
            .extract(value)
            .context("date pattern did not match")?,
        None => value,
    };
    parse_date(value.trim(), timezone).map(Some)
}

fn element_text(element: ElementRef<'_>) -> String {
    let text = element
        .text()
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    xml_text(&text)
}

pub fn xml_text(text: &str) -> String {
    text.chars().filter(|c| matches!(
        c, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}'
    )).collect()
}

fn parse_date(value: &str, timezone: Tz) -> Result<DateTime<Utc>> {
    if let Ok(date) =
        DateTime::parse_from_rfc3339(value).or_else(|_| DateTime::parse_from_rfc2822(value))
    {
        return Ok(date.to_utc());
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .with_context(|| format!("unsupported publication date {value:?}"))?;
    timezone
        .from_local_datetime(&date.and_time(chrono::NaiveTime::MIN))
        .single()
        .map(|day| day.to_utc())
        .with_context(|| format!("ambiguous or invalid midnight for {value:?} in {timezone}"))
}
