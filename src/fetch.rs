use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use chromiumoxide::{Browser, BrowserConfig, Page};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use futures_util::StreamExt;
use scraper::{ElementRef, Html};
use tokio::{task::JoinHandle, time};
use url::Url;

use crate::config::{Mode, Source};

pub struct Article {
    pub title: String,
    pub url: String,
    pub published: Option<DateTime<Utc>>,
    pub summary: Option<String>,
}

pub struct Fetcher {
    http: reqwest::Client,
    browser: Option<BrowserSession>,
    chrome_path: Option<PathBuf>,
}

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

    pub async fn fetch(&mut self, source: &Source, timezone: Tz) -> Result<Vec<Article>> {
        let timeout = Duration::from_secs(source.timeout_seconds);
        let (html, base) = match source.mode {
            Mode::Http => {
                let response = self
                    .http
                    .get(source.url.clone())
                    .timeout(timeout)
                    .send()
                    .await?
                    .error_for_status()?;
                let base = response.url().clone();
                (response.text().await?, base)
            }
            Mode::Browser => self.fetch_browser(source, timeout).await?,
        };

        let articles = extract(&html, &base, source, timezone)?;
        ensure!(
            !articles.is_empty(),
            "no valid articles matched the selectors"
        );
        Ok(articles)
    }

    async fn fetch_browser(&mut self, source: &Source, timeout: Duration) -> Result<(String, Url)> {
        let deadline = time::Instant::now() + timeout;
        if self.browser.is_none() {
            let mut config = BrowserConfig::builder().launch_timeout(timeout);
            if let Some(path) = &self.chrome_path {
                config = config.chrome_executable(path);
            }
            let config = config.build().map_err(anyhow::Error::msg)?;
            let (browser, mut handler) =
                Browser::launch(config).await.context("launch Chromium")?;
            let handler = tokio::spawn(async move {
                while handler.next().await.is_some_and(|event| event.is_ok()) {}
            });
            self.browser = Some(BrowserSession { browser, handler });
        }

        let session = self.browser.as_ref().context("browser has not started")?;
        let page = time::timeout_at(deadline, session.browser.new_page("about:blank"))
            .await
            .context("timed out opening Chromium tab")??;
        let result = time::timeout_at(deadline, rendered_html(&page, source)).await;
        let _ = time::timeout(Duration::from_secs(3), page.close()).await;
        result.with_context(|| format!("timed out waiting for {}", source.selectors.item.text))?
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

async fn rendered_html(page: &Page, source: &Source) -> Result<(String, Url)> {
    page.goto(source.url.as_str()).await?;
    let selectors = &source.selectors;
    let wait_for = serde_json::to_string(&source.wait_for.as_ref().map(|css| &css.text))?;
    let item = serde_json::to_string(&selectors.item.text)?;
    let title = serde_json::to_string(&selectors.title.text)?;
    let link = serde_json::to_string(&selectors.link.text)?;
    let check = format!(
        "(() => {{
            const status = performance.getEntriesByType('navigation')[0]?.responseStatus || 0;
            const loaded = !{wait_for} || !!document.querySelector({wait_for});
            const ready = loaded && Array.from(document.querySelectorAll({item})).some(
                entry => entry.querySelector({title})?.textContent.trim()
                    && entry.querySelector({link})?.getAttribute('href')?.trim()
            );
            return JSON.stringify([status, ready]);
        }})()"
    );
    loop {
        let value = page
            .evaluate_expression(check.as_str())
            .await?
            .into_value::<String>()?;
        let (status, matched): (u16, bool) = serde_json::from_str(&value)?;
        if status >= 400 {
            bail!("HTTP {status} loading {}", source.url);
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

fn extract(html: &str, base: &Url, source: &Source, timezone: Tz) -> Result<Vec<Article>> {
    let document = Html::parse_document(html);
    let selectors = &source.selectors;
    let now = Utc::now();
    let mut articles = Vec::new();
    for item in document.select(&selectors.item.parsed) {
        let title = item
            .select(&selectors.title.parsed)
            .next()
            .map(element_text);
        let href = item
            .select(&selectors.link.parsed)
            .next()
            .and_then(|e| e.attr("href"));
        let (Some(title), Some(href)) = (title.filter(|title| !title.is_empty()), href) else {
            continue;
        };
        if href.trim().is_empty() || href.trim_start().starts_with('#') {
            continue;
        }
        let Ok(mut url) = base.join(href) else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            continue;
        }
        url.set_fragment(None);
        let published = selectors
            .date
            .as_ref()
            .and_then(|selector| item.select(&selector.parsed).next())
            .map(|element| {
                let value = element
                    .attr("datetime")
                    .map(str::to_owned)
                    .unwrap_or_else(|| element_text(element));
                parse_date(value.trim(), timezone)
                    .with_context(|| format!("publication date for {url}"))
            })
            .transpose()?;
        if published.is_some_and(|date| date > now) {
            continue;
        }
        let summary = selectors
            .summary
            .as_ref()
            .and_then(|selector| item.select(&selector.parsed).next())
            .map(element_text)
            .filter(|text| !text.is_empty());
        articles.push(Article {
            title,
            url: url.into(),
            published,
            summary,
        });
    }

    Ok(articles)
}

fn element_text(element: ElementRef<'_>) -> String {
    element
        .text()
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_date(value: &str, timezone: Tz) -> Result<DateTime<Utc>> {
    if let Ok(date) =
        DateTime::parse_from_rfc3339(value).or_else(|_| DateTime::parse_from_rfc2822(value))
    {
        return Ok(date.to_utc());
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .with_context(|| format!("unsupported publication date {value:?}"))?;
    let midnight = date.and_time(chrono::NaiveTime::MIN);
    timezone
        .from_local_datetime(&midnight)
        .single()
        .map(|day| day.to_utc())
        .with_context(|| format!("ambiguous or invalid midnight for {value:?} in {timezone}"))
}
