use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use chromiumoxide::{Browser, BrowserConfig, Page};
use chrono_tz::Tz;
use futures_util::StreamExt;
use serde_json::json;
use tokio::{task::JoinHandle, time};
use url::Url;

use crate::{
    config::{Detail, FetchMode, Mode, Source},
    extract::{self, Listing},
};
use rss::Channel;

pub struct Fetcher {
    http: reqwest::Client,
    browser: Option<BrowserSession>,
    chrome_path: Option<PathBuf>,
}

const BROWSER_LAUNCH_ATTEMPTS: usize = 3;
const BROWSER_LAUNCH_RETRY_DELAY: Duration = Duration::from_millis(500);

struct BrowserSession {
    browser: Browser,
    handler: JoinHandle<()>,
}

impl Fetcher {
    pub fn new(chrome_path: Option<PathBuf>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("RssOnGithub/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            browser: None,
            chrome_path,
        })
    }

    pub async fn listing(&mut self, url: &Url, source: &Source, timezone: Tz) -> Result<Listing> {
        let selectors = source
            .selectors
            .as_ref()
            .context("HTML source is missing selectors")?;
        let ready = || {
            let wait_for = json!(source.wait_for.as_ref().map(|css| &css.text));
            let item = json!(selectors.item.text);
            let title = json!(selectors.title.text);
            let link = json!(selectors.link.text);
            format!(
                "(!{wait_for} || !!document.querySelector({wait_for}))
                 && Array.from(document.querySelectorAll({item})).some(
                     entry => entry.querySelector({title})?.textContent.trim()
                         && entry.querySelector({link})?.getAttribute('href')?.trim()
                 )"
            )
        };
        let (html, base) = self.html(url, source, ready).await?;
        let listing = extract::listing(&html, &base, source, timezone);
        ensure!(
            !listing.articles.is_empty(),
            "no valid articles matched the selectors"
        );
        Ok(listing)
    }

    pub async fn feed(&mut self, url: &Url, source: &Source, timezone: Tz) -> Result<Listing> {
        let timeout = Duration::from_secs(source.timeout_seconds.get());
        let response = self
            .http
            .get(url.clone())
            .timeout(timeout)
            .send()
            .await?
            .error_for_status()?;
        let base = response.url().clone();
        let now = chrono::Utc::now();
        let body = response.bytes().await?;
        let articles = if Self::is_atom_feed(&body) {
            Self::atom_articles(&body, &base, now)?
        } else {
            Self::rss_articles(&body, &base, timezone, now)?
        };

        Ok(Listing {
            articles,
            next: Ok(None),
        })
    }

    pub async fn content(&mut self, url: &str, source: &Source, detail: &Detail) -> Result<String> {
        let url = Url::parse(url)?;
        let ready = || {
            format!(
                "!!document.querySelector({})?.innerHTML.trim()",
                json!(detail.content.text)
            )
        };
        let fetch_mode = detail.mode.unwrap_or(match source.mode {
            Mode::Browser => FetchMode::Browser,
            _ => FetchMode::Http,
        });
        let (html, base) = self
            .html_with_mode(
                &url,
                Duration::from_secs(source.timeout_seconds.get()),
                fetch_mode,
                ready,
            )
            .await?;
        extract::content(&html, base, detail)
    }

    async fn html(
        &mut self,
        url: &Url,
        source: &Source,
        ready: impl FnOnce() -> String,
    ) -> Result<(String, Url)> {
        let timeout = Duration::from_secs(source.timeout_seconds.get());
        let fetch_mode = match source.mode {
            Mode::Http => FetchMode::Http,
            Mode::Browser => FetchMode::Browser,
            Mode::Rss => bail!("RSS sources do not fetch HTML listings"),
        };
        self.html_with_mode(url, timeout, fetch_mode, ready).await
    }

    async fn html_with_mode(
        &mut self,
        url: &Url,
        timeout: Duration,
        fetch_mode: FetchMode,
        ready: impl FnOnce() -> String,
    ) -> Result<(String, Url)> {
        match fetch_mode {
            FetchMode::Http => {
                let response = self
                    .http
                    .get(url.clone())
                    .timeout(timeout)
                    .send()
                    .await?
                    .error_for_status()?;
                let base = response.url().clone();
                Ok((response.text().await?, base))
            }
            FetchMode::Browser => self.fetch_browser(url, timeout, &ready()).await,
        }
    }

    async fn fetch_browser(
        &mut self,
        url: &Url,
        timeout: Duration,
        ready: &str,
    ) -> Result<(String, Url)> {
        if self.browser.is_none() {
            self.browser =
                Some(Fetcher::launch_browser(self.chrome_path.as_deref(), timeout).await?);
        }

        let deadline = time::Instant::now() + timeout;
        let session = self.browser.as_ref().context("browser has not started")?;
        let page = time::timeout_at(deadline, session.browser.new_page("about:blank"))
            .await
            .context("timed out opening Chromium tab")??;
        let result = time::timeout_at(deadline, rendered_html(&page, url, ready)).await;
        let _ = time::timeout(Duration::from_secs(3), page.close()).await;
        result.with_context(|| format!("timed out waiting for content at {url}"))?
    }

    async fn launch_browser(
        chrome_path: Option<&Path>,
        timeout: Duration,
    ) -> Result<BrowserSession> {
        let mut last_error = None;
        for attempt in 1..=BROWSER_LAUNCH_ATTEMPTS {
            let mut config = BrowserConfig::builder()
                .launch_timeout(timeout)
                .arg("--disable-dev-shm-usage");
            if let Some(path) = chrome_path {
                config = config.chrome_executable(path);
            }
            let config = config.build().map_err(anyhow::Error::msg)?;

            match Browser::launch(config).await {
                Ok((browser, mut handler)) => {
                    let handler = tokio::spawn(async move {
                        while handler.next().await.is_some_and(|event| event.is_ok()) {}
                    });
                    return Ok(BrowserSession { browser, handler });
                }
                Err(error) => {
                    last_error = Some(error);
                    if attempt < BROWSER_LAUNCH_ATTEMPTS {
                        time::sleep(BROWSER_LAUNCH_RETRY_DELAY).await;
                    }
                }
            }
        }

        bail!(
            "launch Chromium after {BROWSER_LAUNCH_ATTEMPTS} attempts: {}",
            last_error.expect("at least one browser launch attempt")
        );
    }

    fn atom_articles(
        body: &[u8],
        base: &Url,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<crate::extract::ListedArticle>> {
        let feed = atom_syndication::Feed::read_from(body)?;
        let mut articles = Vec::new();
        for entry in feed.entries() {
            let title = entry.title().value.as_str().trim();
            if title.is_empty() {
                continue;
            }
            let link = entry
                .links()
                .iter()
                .find(|link| link.rel() == "alternate")
                .or_else(|| entry.links().first())
                .map(|link| link.href().trim())
                .and_then(|link| base.join(link).ok())
                .and_then(crate::http_url::normalize_http_url);
            let Some(url) = link else {
                continue;
            };
            let published = entry
                .published()
                .copied()
                .unwrap_or_else(|| *entry.updated());
            if published > now {
                continue;
            }
            let summary = entry
                .summary()
                .map(|summary| summary.value.as_str())
                .map(extract::html_text);
            let feed_content = entry
                .content()
                .filter(|content| {
                    content.content_type().is_none_or(|content_type| {
                        matches!(content_type, "text" | "html" | "xhtml")
                    })
                })
                .and_then(|content| content.value())
                .map(|content| extract::sanitize_html(content, base.clone()))
                .transpose()?;
            let content_fetched = feed_content.is_some();
            let content = feed_content;
            articles.push(crate::extract::ListedArticle {
                article: crate::extract::Article {
                    title: extract::xml_text(title),
                    url: url.into(),
                    published: Some(published.to_utc()),
                    summary,
                    content,
                    content_fetched,
                },
                date_failed: false,
            });
        }
        Ok(articles)
    }

    fn rss_articles(
        body: &[u8],
        base: &Url,
        timezone: Tz,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<crate::extract::ListedArticle>> {
        let channel = Channel::read_from(std::io::BufReader::new(body))?;
        let mut articles = Vec::new();

        for item in channel.items() {
            let Some(title) = item
                .title()
                .map(str::trim)
                .filter(|title| !title.is_empty())
            else {
                continue;
            };
            let link = item
                .link()
                .or_else(|| {
                    item.guid()
                        .filter(|guid| guid.is_permalink())
                        .map(|guid| guid.value())
                })
                .and_then(|link| base.join(link.trim()).ok())
                .and_then(crate::http_url::normalize_http_url);
            let Some(url) = link else {
                continue;
            };

            let date_result = match item.pub_date() {
                Some(value) => match extract::parse_date(value.trim(), timezone) {
                    Ok(date) => (Some(date), false),
                    Err(_) => (None, true),
                },
                None => (None, false),
            };
            if date_result.0.is_some_and(|date| date > now) {
                continue;
            }
            let summary = item.description().map(extract::html_text);
            let feed_content = item.content();
            let content = match item.content() {
                Some(content) => Some(extract::sanitize_html(content, base.clone())?),
                None if item.description().is_some() => Some(extract::sanitize_html(
                    item.description().unwrap(),
                    base.clone(),
                )?),
                None => None,
            };
            articles.push(crate::extract::ListedArticle {
                article: crate::extract::Article {
                    title: extract::xml_text(title),
                    url: url.into(),
                    published: date_result.0,
                    summary,
                    content,
                    content_fetched: feed_content.is_some(),
                },
                date_failed: date_result.1,
            });
        }

        Ok(articles)
    }

    fn is_atom_feed(body: &[u8]) -> bool {
        let prefix_length = body.len().min(256);
        body[..prefix_length]
            .windows(6)
            .any(|window| window == b"<feed>".as_slice() || window == b"<feed ".as_slice())
    }

    pub async fn close(&mut self) {
        if let Some(mut session) = self.browser.take() {
            let closed = time::timeout(Duration::from_secs(3), async {
                session.browser.close().await?;
                session.browser.wait().await?;
                Ok::<_, anyhow::Error>(())
            })
            .await;
            if !matches!(closed, Ok(Ok(()))) {
                let _ = session.browser.kill().await;
            }
            session.handler.abort();
        }
    }
}

async fn rendered_html(page: &Page, url: &Url, ready: &str) -> Result<(String, Url)> {
    page.goto(url.as_str()).await?;
    let check = format!(
        "JSON.stringify([performance.getEntriesByType('navigation')[0]?.responseStatus || 0, {ready}])"
    );
    loop {
        let value = page
            .evaluate_expression(check.as_str())
            .await?
            .into_value::<String>()?;
        let (status, matched): (u16, bool) = serde_json::from_str(&value)?;
        if status >= 400 {
            bail!("HTTP {status} loading {url}");
        }
        if matched {
            let base = page
                .evaluate_expression("document.baseURI")
                .await?
                .into_value::<String>()?;
            return Ok((page.content().await?, Url::parse(&base)?));
        }
        time::sleep(Duration::from_millis(100)).await;
    }
}
