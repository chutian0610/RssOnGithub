use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use chromiumoxide::{Browser, BrowserConfig, Page};
use chrono_tz::Tz;
use futures_util::StreamExt;
use serde_json::json;
use tokio::{task::JoinHandle, time};
use url::Url;

use crate::{
    config::{Detail, Mode, Source},
    extract::{self, Listing},
};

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

    pub async fn listing(&mut self, url: &Url, source: &Source, timezone: Tz) -> Result<Listing> {
        let selectors = &source.selectors;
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

    pub async fn content(&mut self, url: &str, source: &Source, detail: &Detail) -> Result<String> {
        let url = Url::parse(url)?;
        let ready = || {
            format!(
                "!!document.querySelector({})?.innerHTML.trim()",
                json!(detail.content.text)
            )
        };
        let (html, base) = self.html(&url, source, ready).await?;
        extract::content(&html, base, detail)
    }

    async fn html(
        &mut self,
        url: &Url,
        source: &Source,
        ready: impl FnOnce() -> String,
    ) -> Result<(String, Url)> {
        let timeout = Duration::from_secs(source.timeout_seconds.get());
        match source.mode {
            Mode::Http => {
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
            Mode::Browser => self.fetch_browser(url, timeout, &ready()).await,
        }
    }

    async fn fetch_browser(
        &mut self,
        url: &Url,
        timeout: Duration,
        ready: &str,
    ) -> Result<(String, Url)> {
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
        let result = time::timeout_at(deadline, rendered_html(&page, url, ready)).await;
        let _ = time::timeout(Duration::from_secs(3), page.close()).await;
        result.with_context(|| format!("timed out waiting for content at {url}"))?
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
