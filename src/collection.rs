use std::{cmp::Reverse, collections::HashSet};

use anyhow::{Context, Result};
use chrono::{Duration, Utc};
use chrono_tz::Tz;
use serde::Serialize;

use crate::{config::Source, extract::Article, fetch::Fetcher, state::State};

#[derive(Default, Serialize)]
pub struct CollectionStats {
    pub pages_fetched: usize,
    pub pagination_failed: bool,
    pub date_failures: usize,
    pub details_fetched: usize,
    pub details_pending: usize,
    pub details_failed: usize,
}

#[derive(Default)]
pub struct Collection {
    pub articles: Vec<Article>,
    pub stats: CollectionStats,
    pub errors: Vec<String>,
}

pub async fn collect_source(
    fetcher: &mut Fetcher,
    source: &Source,
    timezone: Tz,
    state: &State,
) -> Result<Collection> {
    let mut collected = Collection::default();
    let max_pages = source
        .pagination
        .as_ref()
        .map_or(1, |rule| rule.max_pages.get());
    let mut url = source.url.clone();
    url.set_fragment(None);
    let mut visited_pages = HashSet::new();
    let mut seen_articles = HashSet::new();

    let pagination = source.pagination.as_ref();
    let max_items = pagination
        .and_then(|rule| rule.max_items)
        .map(|limit| limit.get());
    let recent_days = pagination.and_then(|rule| rule.recent_days);
    let recent_cutoff = recent_days
        .and_then(|days| Utc::now().checked_sub_signed(Duration::days(days.get() as i64)));

    for page in 1..=max_pages {
        visited_pages.insert(url.clone());
        let listing_result = if source.mode == crate::config::Mode::Rss {
            fetcher.feed(&url, source, timezone).await
        } else {
            fetcher.listing(&url, source, timezone).await
        };
        let listing = match listing_result {
            Ok(listing) => listing,
            Err(error) if page == 1 => return Err(error).context("fetch first list page"),
            Err(error) => {
                collected.pagination_error(format!("list page {page} ({url}): {error:#}"));
                break;
            }
        };
        collected.stats.pages_fetched += 1;
        let mut reached_recent_boundary = false;
        let mut reached_item_limit = false;
        for entry in listing.articles {
            let is_old = recent_cutoff.is_some_and(|cutoff| {
                !entry.date_failed
                    && entry
                        .article
                        .published
                        .is_some_and(|published| published < cutoff)
            });
            if is_old {
                reached_recent_boundary = true;
                break;
            }
            if seen_articles.insert(entry.article.url.clone()) {
                collected.stats.date_failures += usize::from(entry.date_failed);
                collected.articles.push(entry.article);
            }

            reached_item_limit = recent_cutoff.is_none()
                && max_items.is_some_and(|limit| collected.articles.len() >= limit);
            if reached_item_limit {
                break;
            }
        }

        if page == max_pages || reached_item_limit || reached_recent_boundary {
            break;
        }
        let delay_seconds = pagination.map_or(0, |rule| rule.delay_seconds);
        if delay_seconds != 0 {
            tokio::time::sleep(std::time::Duration::from_secs(delay_seconds)).await;
        }
        match listing.next {
            Ok(Some(next)) if !visited_pages.contains(&next) => url = next,
            Ok(Some(next)) => {
                collected.pagination_error(format!("pagination revisits {next}"));
                break;
            }
            Ok(None) => break,
            Err(error) => {
                collected.pagination_error(format!("list page {page} ({url}): {error:#}"));
                break;
            }
        }
    }

    if collected.stats.date_failures != 0 {
        collected.errors.push(format!(
            "publication date could not be read for {} article(s)",
            collected.stats.date_failures
        ));
    }
    fill_details(fetcher, source, state, &mut collected).await;
    Ok(collected)
}

impl Collection {
    fn pagination_error(&mut self, message: String) {
        self.stats.pagination_failed = true;
        self.errors.push(message);
    }
}

async fn fill_details(
    fetcher: &mut Fetcher,
    source: &Source,
    state: &State,
    collected: &mut Collection,
) {
    let Some(detail) = &source.detail else {
        return;
    };
    let require_fetched_content = source.mode == crate::config::Mode::Rss;
    let mut missing = collected
        .articles
        .iter_mut()
        .filter(|article| {
            !state.has_fetchable_content(&source.id, &article.url, require_fetched_content)
        })
        .collect::<Vec<_>>();
    missing.sort_by_key(|article| {
        Reverse(
            article
                .published
                .or_else(|| state.published_date(&source.id, &article.url)),
        )
    });
    let limit = detail.max_per_run.get();
    collected.stats.details_pending = missing.len().saturating_sub(limit);

    for article in missing.into_iter().take(limit) {
        match fetcher.content(&article.url, source, detail).await {
            Ok(content) => {
                article.content = Some(content);
                article.content_fetched = true;
                collected.stats.details_fetched += 1;
            }
            Err(error) => {
                collected.stats.details_failed += 1;
                collected
                    .errors
                    .push(format!("article detail {}: {error:#}", article.url));
            }
        }
    }
}
