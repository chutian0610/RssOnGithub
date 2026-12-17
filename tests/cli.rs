use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Command, Output},
    sync::Mutex,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

use chromiumoxide::{Browser, BrowserConfig};
use chrono::{DateTime, FixedOffset};
use futures_util::StreamExt;
use rss::Channel;
use tempfile::tempdir;
use url::Url;

const ARTICLE: &str = r#"<article><a href="/story#section">Rust &amp; RSS</a><time datetime="2025-02-03T01:00:00+08:00"></time></article>"#;
const FUTURE_ARTICLE: &str = r#"<article><a href="/about">About</a><time datetime="2117-06-07T01:00:00+08:00"></time></article>"#;
const FIRST_PAGE: &str = "<article><a href=\"/new-story\">Newest</a><time>Posted on 2025-04-03</time><p>Brief\x08 description</p></article><a rel=\"next\" href=\"/page-two\">Next</a>";
const SECOND_PAGE: &str =
    "<article><a href=\"/old-story\">Older</a><time>Date unavailable</time></article>";
const DATED_SECOND_PAGE: &str =
    "<article><a href=\"/dated-old\">Older</a><time>Posted on 2025-04-02</time></article>";
const ORDINAL_PAGE: &str = r#"<article><a href="/ordinal-story">Ordinal</a><time>Apr 30th, 2025</time></article><article><a href="/plain-month-story">Plain</a><time>February 3, 2024</time></article>"#;
const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/">
  <channel>
    <title>Sample feed</title><link>/</link><description>Test feed</description>
    <item>
      <title>Feed story</title><link>/feed-story</link>
      <pubDate>Mon, 03 Feb 2025 01:00:00 +0800</pubDate>
      <description><![CDATA[<p>Feed summary</p>]]></description>
      <content:encoded><![CDATA[<p>Feed body</p>]]></content:encoded>
    </item>
  </channel>
</rss>"#;
const ATOM_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Atom sample</title><id>urn:test:atom</id><updated>2025-02-03T00:00:00Z</updated>
  <entry>
    <title>Atom story</title><id>urn:test:atom-story</id>
    <link href="/atom-story"/><published>2025-02-03T00:00:00Z</published>
    <content type="html">&lt;p&gt;Atom body&lt;/p&gt;</content>
  </entry>
</feed>"#;
const RSS_SUMMARY_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0">
  <channel>
    <title>Summary feed</title><link>/</link><description>Test feed</description>
    <item>
      <title>Summary story one</title><link>/rss-summary-story-one</link>
      <pubDate>Mon, 03 Feb 2025 01:00:00 +0800</pubDate>
      <description><![CDATA[<p>Summary one</p>]]></description>
    </item>
    <item>
      <title>Summary story two</title><link>/rss-summary-story-two</link>
      <pubDate>Sun, 02 Feb 2025 01:00:00 +0800</pubDate>
      <description><![CDATA[<p>Summary two</p>]]></description>
    </item>
  </channel>
</rss>"#;
const LIMIT_PAGE: &str = r#"<article><a href="/limit-story-{number}">Limited {number}</a><time>{date}</time></article>{next}"#;
const RSS_DETAIL_PAGE: &str =
    r#"<html><body><div class="entry-body"><p>RSS full story {number}</p></div></body></html>"#;

fn dated_first_page() -> String {
    FIRST_PAGE.replace("/page-two", "/dated-page-two")
}
const STORY_BODY: &str = r#"<main class="entry-body"><h1>New</h1><p>Full story</p><pre><code>let x = 1;</code></pre><img src="/image.png"><a href="notes">Notes</a><script>fixture_marker</script><aside class="post-tools">Unrelated navigation</aside></main>"#;
const BROWSER_PAGE: &str = r#"<!doctype html><main><article><a>Loading</a></article></main>
<script>
setTimeout(async () => {
  const response = await fetch('/items');
  document.querySelector('main').innerHTML = await response.text() +
    '<a rel="next" href="/browser-page-two">Next</a>';
}, 400);
</script>"#;
const BROWSER_MORE: &str = r#"<main></main><script>
setTimeout(() => {
  document.querySelector('main').innerHTML =
    '<article><a href="/browser-story">Browser story</a><time>2026-01-01</time></article>';
}, 350);
</script>"#;
const BROWSER_STORY: &str = r#"<main class="entry-body"></main><script>
setTimeout(() => {
  document.querySelector('main').innerHTML = '<pre><code>Browser detail</code></pre>';
}, 350);
</script>"#;

static RICH_RENDERER_LOCK: Mutex<()> = Mutex::new(());
static BROWSER_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn follows_next_page_and_keeps_entries_with_invalid_dates() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    expect_success(&run_with_report(temp.path()));

    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 2);
    let first = feed
        .items()
        .iter()
        .find(|item| item.title() == Some("Newest"))
        .unwrap();
    assert!(!first.description().unwrap().contains('\x08'));
    let published = chrono::DateTime::parse_from_rfc2822(first.pub_date().unwrap()).unwrap();
    assert_eq!(published.to_rfc3339(), "2025-04-02T16:00:00+00:00");
    let report = read_report(temp.path());
    assert_eq!(report["status"], "partial_success");
    assert_eq!(report["sources"][0]["pages_fetched"], 2);
    assert_eq!(report["sources"][0]["date_failures"], 1);

    let config = temp.path().join("sources.yml");
    let changed = std::fs::read_to_string(&config)
        .unwrap()
        .replace("/page-one", "/bad-dates");
    std::fs::write(config, changed).unwrap();
    expect_success(&run_with_report(temp.path()));
    let feed = read_feed(temp.path());
    let first = feed
        .items()
        .iter()
        .find(|item| item.title() == Some("Newest"))
        .unwrap();
    assert_eq!(
        chrono::DateTime::parse_from_rfc2822(first.pub_date().unwrap()).unwrap(),
        published
    );
    assert_eq!(read_report(temp.path())["sources"][0]["date_failures"], 2);
}

#[test]
fn reads_english_month_and_ordinal_publication_dates() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    std::fs::write(
        temp.path().join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {}/ordinal-page
    selectors:
      item: article
      title: a
      link: a
      date: time
"#,
            server.url
        ),
    )
    .unwrap();
    expect_success(&run_with_report(temp.path()));

    let feed = read_feed(temp.path());
    let published: Vec<String> = feed
        .items()
        .iter()
        .map(|item| {
            chrono::DateTime::parse_from_rfc2822(item.pub_date().unwrap())
                .unwrap()
                .to_rfc3339()
        })
        .collect();
    assert_eq!(
        published,
        vec![
            "2025-04-29T16:00:00+00:00".to_owned(),
            "2024-02-02T16:00:00+00:00".to_owned(),
        ]
    );
}

#[test]
fn collects_feed_items_and_content_directly_from_rss() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_rss(temp.path(), &server);
    expect_success(&run_with_report(temp.path()));

    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 1);
    assert_eq!(feed.items()[0].title(), Some("Feed story"));
    assert_eq!(feed.items()[0].description(), Some("<p>Feed summary</p>"));
    assert_eq!(feed.items()[0].content(), Some("<p>Feed body</p>"));
    assert_eq!(read_report(temp.path())["sources"][0]["mode"], "rss");
    assert_eq!(read_report(temp.path())["sources"][0]["pages_fetched"], 1);
    let entry = read_entry_with_title(temp.path(), "sample", "Feed story");
    assert!(entry.contains("<p>Feed body</p>"));

    let atom_feed_data = std::fs::read(temp.path().join("public/feeds/atom-sample.xml")).unwrap();
    let atom_feed = Channel::read_from(atom_feed_data.as_slice()).unwrap();
    assert_eq!(atom_feed.items().len(), 1);
    assert_eq!(atom_feed.items()[0].title(), Some("Atom story"));
    assert_eq!(atom_feed.items()[0].content(), Some("<p>Atom body</p>"));
}

#[test]
fn expires_history_and_filters_rss_with_recent_window() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_recent_rss(temp.path(), &server);
    let now = chrono::Utc::now();
    let expired_at = now - chrono::Duration::days(31);
    std::fs::write(
        temp.path().join("state.json"),
        serde_json::json!({
            "sources": {
                "sample": {
                    format!("{}/feed-story", server.url): {
                        "title": "Feed story",
                        "published": now,
                        "first_seen": now,
                        "summary": "<p>History summary</p>",
                        "content": "<p>History body</p>",
                        "content_fetched": true,
                    },
                    format!("{}/expired-story", server.url): {
                        "title": "Expired story",
                        "published": expired_at,
                        "first_seen": expired_at,
                        "summary": "<p>Expired summary</p>",
                        "content_fetched": false,
                    },
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let collect_output = Command::new(env!("CARGO_BIN_EXE_rssongithub"))
        .current_dir(temp.path())
        .args(["collect", "--report", "collection.json"])
        .output()
        .unwrap();
    expect_success(&collect_output);

    let report = read_json(temp.path(), "collection.json");
    assert_eq!(report["sources"][0]["articles"], 1);
    assert_eq!(report["sources"][0]["new_articles"], 0);
    assert_eq!(report["sources"][0]["expired_articles"], 1);
    let state = read_json(temp.path(), "state.json");
    let records = state["sources"]["sample"].as_object().unwrap();
    assert_eq!(records.len(), 1);
    assert!(records.contains_key(&format!("{}/feed-story", server.url)));
    assert_eq!(
        records[&format!("{}/feed-story", server.url)]["title"],
        "Feed story"
    );
    expect_success(&render(temp.path(), "plain", None));
    let model = read_json(temp.path(), "site-model.json");
    assert_eq!(model["entries"].as_array().unwrap().len(), 1);
    assert_eq!(read_feed(temp.path()).items().len(), 1);
    let entry = read_entry_with_title(temp.path(), "sample", "Feed story");
    assert!(entry.contains("<p>History body</p>"));
}

#[test]
fn hydrates_stored_rss_summaries_from_detail_pages() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_rss_summary(temp.path(), &server, false);
    expect_success(&run_with_report(temp.path()));
    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 2);
    assert_eq!(feed.items()[0].description(), Some("<p>Summary one</p>"));
    let report = read_report(temp.path());
    assert_eq!(report["sources"][0]["details_fetched"], 0);

    configure_rss_summary(temp.path(), &server, true);
    expect_success(&run_with_report(temp.path()));
    let report = read_report(temp.path());
    assert_eq!(report["sources"][0]["details_fetched"], 1);
    assert_eq!(report["sources"][0]["details_pending"], 1);
    let entry = read_entry_with_title(temp.path(), "sample", "Summary story one");
    assert!(entry.contains("<p>RSS full story one</p>"));

    expect_success(&run_with_report(temp.path()));
    let report = read_report(temp.path());
    assert_eq!(report["sources"][0]["details_fetched"], 1);
    assert_eq!(report["sources"][0]["details_pending"], 0);
    let entry = read_entry_with_title(temp.path(), "sample", "Summary story two");
    assert!(entry.contains("<p>RSS full story two</p>"));
}

#[test]
fn stops_html_pagination_at_the_item_limit_without_a_date_window() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_html_limit(
        temp.path(),
        &server,
        "      max_items: 2\n      delay_seconds: 0\n",
        None,
    );
    let started = std::time::Instant::now();
    expect_success(&run_with_report(temp.path()));
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(read_feed(temp.path()).items().len(), 2);
    let report = read_report(temp.path());
    assert_eq!(report["sources"][0]["pages_fetched"], 2);
}

#[test]
fn waits_between_html_pages_for_the_configured_delay() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_html_limit(
        temp.path(),
        &server,
        "      max_items: 10\n      delay_seconds: 1\n",
        None,
    );
    let started = std::time::Instant::now();
    expect_success(&run_with_report(temp.path()));
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "two next-page fetches should wait twice"
    );
    assert_eq!(read_feed(temp.path()).items().len(), 3);
}

#[test]
fn completes_the_recent_window_even_when_it_exceeds_the_item_limit() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_html_limit(
        temp.path(),
        &server,
        "      max_items: 2\n      delay_seconds: 0\n",
        Some(36_500),
    );
    expect_success(&run_with_report(temp.path()));
    assert_eq!(read_feed(temp.path()).items().len(), 3);
    assert_eq!(read_report(temp.path())["sources"][0]["pages_fetched"], 3);
}

#[test]
fn keeps_all_entries_within_a_recent_window_page() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_bounded_recent_window(temp.path(), &server);
    expect_success(&run_with_report(temp.path()));

    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 3);
    assert_eq!(feed.items()[0].title(), Some("Bounded one"));
    assert_eq!(feed.items()[1].title(), Some("Bounded two"));
    assert_eq!(feed.items()[2].title(), Some("Bounded three"));
    let report = read_report(temp.path());
    assert_eq!(report["sources"][0]["pages_fetched"], 1);
}

#[test]
fn keeps_only_the_configured_recent_window_on_a_mixed_page() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_recent_boundary(temp.path(), &server);
    expect_success(&run_with_report(temp.path()));

    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 1);
    assert_eq!(feed.items()[0].title(), Some("Recent"));
    let report = read_report(temp.path());
    assert_eq!(report["sources"][0]["pages_fetched"], 1);
    assert_eq!(report["sources"][0]["date_failures"], 0);
}

#[test]
#[ignore = "requires Chrome or Chromium"]
fn completes_the_recent_window_for_a_browser_source() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    let chrome = std::env::var_os("RSSONGITHUB_CHROME_PATH").expect("Chrome or Chromium path");
    let _browser_guard = BROWSER_LOCK.lock().unwrap();
    configure_html_limit(
        temp.path(),
        &server,
        "      max_items: 2\n      delay_seconds: 0\n",
        Some(36_500),
    );
    let config = temp.path().join("sources.yml");
    let browser_config = std::fs::read_to_string(&config)
        .unwrap()
        .replace("mode: http", "mode: browser")
        .replace("/limit-page-one", "/browser-limit-page-one");
    std::fs::write(config, browser_config).unwrap();

    expect_success(&run_with_report_and_chrome(temp.path(), Path::new(&chrome)));
    assert_eq!(read_feed(temp.path()).items().len(), 3);
    assert_eq!(read_report(temp.path())["sources"][0]["pages_fetched"], 3);
}

#[test]
fn retains_first_page_when_the_next_page_fails() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    let config = temp.path().join("sources.yml");
    let changed = std::fs::read_to_string(&config)
        .unwrap()
        .replace("/page-one", "/broken-next");
    std::fs::write(config, changed).unwrap();

    expect_success(&run_with_report(temp.path()));
    assert_eq!(read_feed(temp.path()).items().len(), 1);
    let report = read_report(temp.path());
    assert_eq!(report["status"], "partial_success");
    assert_eq!(report["sources"][0]["pages_fetched"], 1);
    assert_eq!(report["sources"][0]["pagination_failed"], true);
}

#[test]
fn shares_sanitized_content_and_reuses_it_on_later_runs() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(
        temp.path(),
        &server,
        "    detail:\n      content: .entry-body\n      exclude: [.post-tools]\n      max_per_run: 1\n",
    );
    expect_success(&run_with_report(temp.path()));
    let report = read_report(temp.path());
    assert_eq!(report["sources"][0]["details_fetched"], 1);
    assert_eq!(report["sources"][0]["details_pending"], 1);
    assert_eq!(report["sources"][0]["details_failed"], 0);
    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 2);
    let article = feed
        .items()
        .iter()
        .find(|item| item.title() == Some("Newest"))
        .unwrap();
    let content = article.content().unwrap();
    assert!(content.contains("<pre><code>let x = 1;</code></pre>"));
    assert!(content.contains(&format!("{}/image.png", server.url)));
    assert!(content.contains(&format!("{}/notes", server.url)));
    assert!(!content.contains("fixture_marker"));
    assert!(!content.contains("Unrelated navigation"));
    let entry = read_entry_with_title(temp.path(), "sample", "Newest");
    assert!(entry.contains(content));
    let day = std::fs::read_to_string(temp.path().join("public/daily/2025-04-03.html")).unwrap();
    assert!(!day.contains(content));
    assert!(entry_path_in(&day, "sample").is_some());

    expect_success(&run_with_report(temp.path()));
    let report = read_report(temp.path());
    assert_eq!(report["sources"][0]["details_fetched"], 0);
    assert_eq!(report["sources"][0]["details_pending"], 0);
    assert_eq!(report["sources"][0]["details_failed"], 1);
    assert_eq!(report["sources"][0]["new_articles"], 0);
    assert_eq!(read_feed(temp.path()).items(), feed.items());
}

#[test]
fn collect_and_render_are_separated_by_the_site_model() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(
        temp.path(),
        &server,
        "    detail:\n      content: .entry-body\n      exclude: [.post-tools]\n      max_per_run: 2\n",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_rssongithub"))
        .current_dir(temp.path())
        .args([
            "collect",
            "--collection-run-id",
            "42",
            "--report",
            "collection.json",
        ])
        .output()
        .unwrap();
    expect_success(&output);
    assert!(temp.path().join("state.json").is_file());
    assert!(!temp.path().join("public").exists());

    let collection = read_json(temp.path(), "collection.json");
    assert_eq!(collection["status"], "partial_success");
    assert_eq!(collection["model_saved"], true);
    let model = read_json(temp.path(), "site-model.json");
    assert_eq!(model["schema_version"], 1);
    assert_eq!(model["collection_run_id"], "42");
    assert_eq!(model["sources"].as_array().unwrap().len(), 1);
    assert_eq!(model["entries"].as_array().unwrap().len(), 2);
    assert_eq!(model["latest"].as_array().unwrap().len(), 2);
    assert!(
        model["archive"].as_array().unwrap()[0]["months"][0]["days"][0]["entry_refs"].is_array()
    );

    let output = Command::new(env!("CARGO_BIN_EXE_rssongithub"))
        .current_dir(temp.path())
        .args([
            "render",
            "--site-model",
            "site-model.json",
            "--out",
            "public",
            "--renderer",
            "plain",
            "--report",
            "render.json",
        ])
        .output()
        .unwrap();
    expect_success(&output);
    let render = read_json(temp.path(), "render.json");
    assert_eq!(render["renderer"], "plain");
    assert_eq!(render["schema_version_input"], 1);
    assert_eq!(render["entries"], 2);
    assert_eq!(render["entry_pages"], 2);
    assert_eq!(render["date_indexes"], 2);
    assert_eq!(render["feeds"], 1);
    assert_eq!(render["state_saved"], false);

    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 2);
    assert_eq!(feed.items()[0].guid().unwrap().value().len(), 64);
    assert!(!feed.items()[0].guid().unwrap().is_permalink());
    let entry = read_entry_with_title(temp.path(), "sample", "Newest");
    assert!(entry.contains("Full story"));
    assert!(entry.contains(&format!(r#"href="{}/notes""#, server.url)));
    let day = std::fs::read_to_string(temp.path().join("public/daily/2025-04-03.html")).unwrap();
    assert!(day.contains("Newest"));
    assert!(entry_path_in(&day, "sample").is_some());
    assert!(!day.contains("Full story"));
}

#[test]
fn renders_magazine_home_and_readable_article_day() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(
        temp.path(),
        &server,
        "    detail:\n      content: .entry-body\n      exclude: [.post-tools]\n      max_per_run: 2\n",
    );
    let config = temp.path().join("sources.yml");
    let dated_pagination = std::fs::read_to_string(&config)
        .unwrap()
        .replace("id: sample", "id: plantegg")
        .replace("title: Sample", "title: plantegg")
        .replace("/page-one", "/dated-page-one")
        .replace("/page-two", "/dated-page-two");
    std::fs::write(config, dated_pagination).unwrap();
    expect_success(&run_with_report(temp.path()));
    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    let newest_position = index.find("Newest").unwrap();
    let older_position = index.find("Older").unwrap();
    assert!(
        newest_position < older_position,
        "newest={newest_position}, older={older_position}"
    );
    assert!(index.contains("RssOnGithub"));
    assert!(index.contains(r#"aria-label="打开来源目录""#));
    assert!(index.contains(r#"href="sources/""#));
    assert!(!index.contains("feeds/plantegg.xml"));
    assert!(index.contains("2025年4月3日"));
    assert!(index.contains("2025年4月2日"));
    assert!(index.contains(r#"href="archive/2025-04.html""#));
    assert!(!index.contains("daily/2025-04-03.html"));
    assert!(!index.contains("daily/2025-04-02.html"));

    let day = std::fs::read_to_string(temp.path().join("public/daily/2025-04-03.html")).unwrap();
    assert!(day.contains(r#"<time datetime="2025-04-03">2025年4月3日</time>"#));
    assert!(day.contains("plantegg"));
    assert!(day.contains("Newest"));
    assert!(day.contains("Brief description"));
    assert!(entry_path_in(&day, "plantegg").is_some());
    assert!(!day.contains("Full story"));
}

#[test]
fn keeps_previous_entries_when_one_source_fails() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure(temp.path(), &server, ("articles", "http"));
    let initial = run_with_report(temp.path());
    expect_success(&initial);
    let report = read_report(temp.path());
    assert_eq!(report["status"], "success");
    assert_eq!(report["sources"][0]["new_articles"], 1);
    assert_eq!(report["output"]["feeds"], 2);
    let original = std::fs::read(temp.path().join("state.json")).unwrap();
    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 1);
    assert_eq!(feed.items()[0].title(), Some("Rust & RSS"));
    let guid = feed.items()[0].guid().unwrap();
    assert_eq!(guid.value().len(), 64);
    assert!(!guid.is_permalink());

    configure(temp.path(), &server, ("unavailable", "http"));
    let next = run_with_report(temp.path());
    expect_success(&next);
    let report = read_report(temp.path());
    assert_eq!(report["status"], "partial_success");
    assert_eq!(report["sources"][0]["id"], "sample");
    assert_eq!(report["sources"][0]["mode"], "http");
    assert_eq!(report["sources"][0]["status"], "failed");
    assert_eq!(report["sources"][0]["retained_articles"], 1);
    assert!(
        report["sources"][0]["error"]
            .as_str()
            .unwrap()
            .contains("503")
    );
    assert_eq!(report["sources"][1]["status"], "success");
    assert_eq!(report["sources"][1]["articles"], 1);
    assert_eq!(report["sources"][1]["new_articles"], 0);
    assert_eq!(report["output"]["daily_pages"], 1);
    assert_eq!(report["output"]["state_saved"], true);
    let log = String::from_utf8_lossy(&next.stderr);
    assert!(log.contains("sample: fetch failed"));
    assert!(log.contains("other: 1 articles, 0 new"));
    assert_eq!(
        std::fs::read(temp.path().join("state.json")).unwrap(),
        original
    );
    assert_eq!(read_feed(temp.path()).items(), feed.items());
    assert!(temp.path().join("public/daily/2025-02-03.html").is_file());
}

#[test]
fn renders_repository_link_and_updates_plain_rss_build_time() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    add_other_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    set_site_model_generated_at(temp.path(), "1970-01-01T00:00:00Z");

    expect_success(&render(temp.path(), "plain", None));
    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    let entry = read_entry_with_title(temp.path(), "sample", "Newest");
    let day = std::fs::read_to_string(temp.path().join("public/daily/2025-04-03.html")).unwrap();
    for page in [&index, &entry, &day] {
        assert!(page.contains(r#"href="https://github.com/chutian0610/RssOnGithub""#));
        assert!(page.contains(">GitHub 仓库</a>"));
        assert!(page.contains(r#"<time class="build-time" datetime=""#));
        assert!(page.contains("RSS 更新于"));
    }

    let first_page_time = build_time(&index);
    let first_feed_times = feed_build_times(temp.path());
    assert!(first_feed_times.contains(&first_page_time));
    assert_eq!(first_feed_times.len(), 2);
    assert_ne!(
        first_page_time.to_rfc3339(),
        "1970-01-01T00:00:00+00:00",
        "build time must come from rendering, not the collection contract"
    );
    assert!(index.contains("北京时间"));

    std::thread::sleep(Duration::from_millis(1100));
    expect_success(&render(temp.path(), "plain", None));
    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert_ne!(build_time(&index), first_page_time);
    let second_feed_times = feed_build_times(temp.path());
    assert_ne!(second_feed_times[0], first_feed_times[0]);
    assert_eq!(build_time(&index), second_feed_times[0]);
    assert_eq!(second_feed_times[0], second_feed_times[1]);
}

#[test]
fn renders_aggregate_rss_and_bulk_import_entries_on_the_home_page() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    add_other_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    expect_success(&render(temp.path(), "plain", None));

    let aggregate_data = std::fs::read(temp.path().join("public/rss.xml")).expect("aggregate RSS");
    let aggregate = Channel::read_from(aggregate_data.as_slice()).unwrap();
    assert_eq!(aggregate.title(), "RssOnGithub");
    assert_eq!(aggregate.items().len(), 3);
    let source_title = |title: &str| {
        aggregate
            .items()
            .iter()
            .find(|item| item.title() == Some(title))
            .map(|item| item.source().and_then(|source| source.title()))
    };
    assert_eq!(source_title("Newest"), Some(Some("Sample")));
    assert_eq!(source_title("Rust & RSS"), Some(Some("Other")));
    assert!(aggregate.items().iter().all(|item| {
        matches!(
            item.source().and_then(|source| source.title()),
            Some("Sample") | Some("Other")
        )
    }));

    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"href="rss.xml""#));
    assert!(index.contains(">全部 RSS</a>"));
    assert!(index.contains(r#"href="opml.xml""#));
    assert!(index.contains(">OPML 导入</a>"));
    assert!(index.contains(r#"href="sources/""#));
    assert!(index.contains(">来源目录</a>"));
    assert!(!index.contains(r#"href="feeds/sample.xml""#));
    assert!(!index.contains(r#"href="feeds/other.xml""#));
}

#[test]
fn renders_source_catalog_with_empty_sources_and_limits_home_entries() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    add_other_source(temp.path(), &server);
    add_empty_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    expect_success(&render(temp.path(), "plain", None));

    let catalog = std::fs::read_to_string(temp.path().join("public/sources/index.html")).unwrap();
    let sample_position = catalog.find("<h2>Sample</h2>").unwrap();
    let other_position = catalog.find("<h2>Other</h2>").unwrap();
    let empty_position = catalog.find("<h2>Empty</h2>").unwrap();
    assert!(sample_position < other_position);
    assert!(other_position < empty_position);

    for source_id in ["sample", "other", "empty"] {
        assert!(catalog.contains(&format!(r#"href="../feeds/{source_id}.xml""#)));
    }
    assert!(catalog.contains(&format!(r#"href="{}/page-one""#, server.url)));
    assert!(catalog.contains(&format!(r#"href="{}/articles""#, server.url)));
    assert!(catalog.contains(&format!(r#"href="{}/unavailable""#, server.url)));
    assert!(catalog.contains("Sample</h2><p class=\"count\">2 篇</p>"));
    assert!(catalog.contains("Other</h2><p class=\"count\">1 篇</p>"));
    assert!(catalog.contains("Empty</h2><p class=\"count\">0 篇</p>"));
    assert!(catalog.contains(r#"<time datetime="2025-02-03">2025年2月3日</time>"#));
    assert!(catalog.contains("暂无条目"));
    assert!(catalog.contains(r#"href="../rss.xml""#));
    assert!(catalog.contains(r#"href="../opml.xml""#));

    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"href="sources/""#));
    assert!(index.contains(r#"href="rss.xml""#));
    assert!(index.contains(r#"href="opml.xml""#));
    assert!(!index.contains(r#"href="feeds/sample.xml""#));
    assert!(!index.contains(r#"href="feeds/other.xml""#));
    assert!(!index.contains(r#"href="feeds/empty.xml""#));
    assert!(!index.contains(r#"aria-label="订阅 Sample RSS""#));
    assert!(!index.contains(r#"aria-label="订阅 Other RSS""#));
    assert!(!index.contains(r#"aria-label="订阅 Empty RSS""#));
}

#[test]
fn renders_source_reading_views_and_monthly_archives() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_same_url_sources(temp.path(), &server);
    add_empty_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    expect_success(&render(temp.path(), "plain", None));

    let catalog = std::fs::read_to_string(temp.path().join("public/sources/index.html")).unwrap();
    assert!(catalog.contains(r#"href="sample.html""#));
    assert!(catalog.contains(r#"href="other.html""#));
    assert!(catalog.contains(r#"href="empty.html""#));

    for source_id in ["sample", "other"] {
        let view =
            std::fs::read_to_string(temp.path().join(format!("public/sources/{source_id}.html")))
                .unwrap();
        assert!(view.contains(&format!(r#"href="../feeds/{source_id}.xml""#)));
        assert!(
            view.contains(&format!(r#"href="{}/dated-page-one""#, server.url)),
            "{view}"
        );
        assert!(view.contains(r#"href="index.html""#));
        assert!(
            view.contains(&format!(r#"href="{source_id}/archive/2025-04.html""#)),
            "{view}"
        );
        assert!(view.contains("Newest"));
        assert!(view.contains("Older"));
        assert!(view.contains("2 篇"));
        assert!(view.contains("Brief description"));
        let newest_position = view.find("Newest").unwrap();
        let older_position = view.find("Older").unwrap();
        assert!(newest_position < older_position);
        assert_eq!(view.matches(&format!("entries/{source_id}/")).count(), 2);
        let other_source = if source_id == "sample" {
            "other"
        } else {
            "sample"
        };
        assert_eq!(view.matches(&format!("entries/{other_source}/")).count(), 0);

        let archive_path = temp
            .path()
            .join(format!("public/sources/{source_id}/archive/2025-04.html"));
        let month_view = std::fs::read_to_string(archive_path).unwrap();
        assert!(month_view.contains(&format!(r#"href="../../{source_id}.html""#)));
        assert!(month_view.contains(r#"href="../../index.html""#));
        assert!(month_view.contains(r#"href="../../../daily/2025-04-03.html""#));
        assert!(month_view.contains(r#"href="../../../daily/2025-04-02.html""#));
        assert!(month_view.contains("Newest"));
        assert!(month_view.contains("Older"));
        assert!(!month_view.contains("Brief description"));
        assert!(!month_view.contains(r#"class="excerpt""#));
        assert_eq!(
            month_view.matches(&format!("entries/{source_id}/")).count(),
            2
        );
        assert_eq!(
            month_view
                .matches(&format!("entries/{other_source}/"))
                .count(),
            0
        );
    }

    let empty = std::fs::read_to_string(temp.path().join("public/sources/empty.html")).unwrap();
    assert!(empty.contains("0 篇"));
    assert!(empty.contains("暂无条目"));
    assert!(empty.contains(r#"href="../feeds/empty.xml""#));
    assert!(!empty.contains("entries/"));
    assert!(!empty.contains("archive/"));
}

#[test]
fn renders_yearly_and_monthly_archives_with_limited_home_summary() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    expect_success(&collect(temp.path()));

    let mut model = read_json(temp.path(), "site-model.json");
    let newest_reference = serde_json::json!({
        "source_id": model["entries"][0]["source_id"],
        "entry_id": model["entries"][0]["entry_id"],
    });
    let older_reference = serde_json::json!({
        "source_id": model["entries"][1]["source_id"],
        "entry_id": model["entries"][1]["entry_id"],
    });
    model["entries"][0]["archive_date"] = serde_json::json!("2025-04-03");
    model["entries"][1]["archive_date"] = serde_json::json!("2024-12-31");
    model["archive"] = serde_json::json!([
        archive_year(2025, &[4, 3], &newest_reference),
        archive_year(2024, &[12, 11], &older_reference),
    ]);
    std::fs::write(
        temp.path().join("site-model.json"),
        serde_json::to_vec_pretty(&model).unwrap(),
    )
    .unwrap();
    expect_success(&render(temp.path(), "plain", None));

    let archive_index =
        std::fs::read_to_string(temp.path().join("public/archive/index.html")).unwrap();
    let year_2025_position = archive_index.find("2025年").unwrap();
    let year_2024_position = archive_index.find("2024年").unwrap();
    assert!(year_2025_position < year_2024_position);
    let month_2025_04_position = archive_index.find("2025年4月").unwrap();
    let month_2025_03_position = archive_index.find("2025年3月").unwrap();
    let month_2024_12_position = archive_index.find("2024年12月").unwrap();
    let month_2024_11_position = archive_index.find("2024年11月").unwrap();
    assert!(month_2025_04_position < month_2025_03_position);
    assert!(month_2024_12_position < month_2024_11_position);
    assert!(archive_index.contains(r#"href="2025.html""#));
    assert!(archive_index.contains(r#"href="2024.html""#));
    assert!(archive_index.contains(r#"href="2025-04.html""#));
    assert!(archive_index.contains(r#"href="2025-03.html""#));
    assert!(archive_index.contains(r#"href="2024-12.html""#));
    assert!(archive_index.contains(r#"href="2024-11.html""#));
    assert!(!temp.path().join("public/archive/2023.html").exists());
    assert!(!temp.path().join("public/archive/2025-05.html").exists());
    assert!(!temp.path().join("public/archive/2024-10.html").exists());
    for month_path in [
        "2025-04.html",
        "2025-03.html",
        "2024-12.html",
        "2024-11.html",
    ] {
        assert!(
            temp.path()
                .join("public/archive")
                .join(month_path)
                .is_file()
        );
    }

    let year = std::fs::read_to_string(temp.path().join("public/archive/2025.html")).unwrap();
    assert!(
        year.contains(r#"href="2025-04.html""#),
        "year archive: {year}"
    );
    assert!(!year.contains("archive/2024"));
    let month = std::fs::read_to_string(temp.path().join("public/archive/2025-04.html")).unwrap();
    assert!(month.contains(r#"href="../daily/2025-04-01.html""#));
    assert!(month.contains("1 篇"));
    let march = std::fs::read_to_string(temp.path().join("public/archive/2025-03.html")).unwrap();
    assert!(march.contains(r#"href="../daily/2025-03-01.html""#));
    let old_month =
        std::fs::read_to_string(temp.path().join("public/archive/2024-12.html")).unwrap();
    assert!(old_month.contains(r#"href="../daily/2024-12-01.html""#));
    assert!(temp.path().join("public/daily/2024-12-01.html").is_file());
    assert!(temp.path().join("public/daily/2025-04-01.html").is_file());

    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"href="archive/""#));
    assert!(index.contains(r#"href="archive/2025-04.html""#));
    assert!(index.contains(r#"href="archive/2025-03.html""#));
    assert!(index.contains(r#"href="archive/2024-12.html""#));
    assert!(index.contains("2025年"));
    assert!(!index.contains("archive-days"));
    assert_eq!(index.matches(r#"<ul class="archive-summary">"#).count(), 1);
    assert_eq!(index.matches(r#"href="archive/202"#).count(), 3);
    assert_eq!(index.matches(r#"href="archive/""#).count(), 1);
    assert!(!index.contains("2024年11月"));
    assert!(!index.contains("daily/2025-04-03.html"));
    assert!(!index.contains("daily/2024-12-31.html"));
}

#[test]
fn renders_parseable_opml_with_every_configured_source() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    add_other_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    expect_success(&render(temp.path(), "plain", None));

    let opml = std::fs::read_to_string(temp.path().join("public/opml.xml")).unwrap();
    let mut reader = quick_xml::Reader::from_str(&opml);
    reader.config_mut().trim_text(true);
    let mut outlines = Vec::new();
    loop {
        match reader.read_event().unwrap() {
            quick_xml::events::Event::Empty(element) if element.name().as_ref() == b"outline" => {
                let attributes = element
                    .attributes()
                    .map(|attribute| {
                        let attribute = attribute.unwrap();
                        (
                            String::from_utf8_lossy(attribute.key.as_ref()).into_owned(),
                            String::from_utf8_lossy(attribute.value.as_ref()).into_owned(),
                        )
                    })
                    .collect::<std::collections::HashMap<_, _>>();
                outlines.push(attributes);
            }
            quick_xml::events::Event::Eof => break,
            _ => {}
        }
    }

    assert_eq!(outlines.len(), 2);
    assert_eq!(
        outlines[0],
        std::collections::HashMap::from([
            ("type".to_owned(), "rss".to_owned()),
            ("text".to_owned(), "Sample".to_owned()),
            ("title".to_owned(), "Sample".to_owned()),
            (
                "xmlUrl".to_owned(),
                format!("{}/feeds/sample.xml", site_base_url())
            ),
            ("htmlUrl".to_owned(), format!("{}/page-one", server.url)),
        ])
    );
    assert_eq!(
        outlines[1],
        std::collections::HashMap::from([
            ("type".to_owned(), "rss".to_owned()),
            ("text".to_owned(), "Other".to_owned()),
            ("title".to_owned(), "Other".to_owned()),
            (
                "xmlUrl".to_owned(),
                format!("{}/feeds/other.xml", site_base_url())
            ),
            ("htmlUrl".to_owned(), format!("{}/articles", server.url)),
        ])
    );
}

fn site_base_url() -> &'static str {
    "https://github.victorchu.info/RssOnGithub"
}

#[test]
fn aggregate_rss_keeps_the_most_recent_100_entries() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    let config = temp.path().join("sources.yml");
    let dated_config = std::fs::read_to_string(&config)
        .unwrap()
        .replace("/page-one", "/dated-page-one")
        .replace("/page-two", "/dated-page-two");
    std::fs::write(config, dated_config).unwrap();
    expect_success(&collect(temp.path()));

    let mut model = read_json(temp.path(), "site-model.json");
    let newest = model["entries"][0].clone();
    let mut entries = vec![newest.clone()];
    for number in 1..101 {
        let mut entry = newest.clone();
        entry["entry_id"] = serde_json::json!(format!("{:064x}", number));
        entry["url"] = serde_json::json!(format!("{}/aggregate-{}", server.url, number));
        entries.push(entry);
    }
    model["entries"] = serde_json::json!(entries);
    model["latest"] = serde_json::json!([{
        "source_id": "sample",
        "entry_id": newest["entry_id"],
    }]);
    model["archive"] = serde_json::json!([]);
    std::fs::write(
        temp.path().join("site-model.json"),
        serde_json::to_vec_pretty(&model).unwrap(),
    )
    .unwrap();

    expect_success(&render(temp.path(), "plain", None));
    let aggregate_data = std::fs::read(temp.path().join("public/rss.xml")).unwrap();
    let aggregate = Channel::read_from(aggregate_data.as_slice()).unwrap();
    assert_eq!(aggregate.items().len(), 100);
    assert_eq!(aggregate.items()[0].title(), Some("Newest"));
    assert!(
        aggregate
            .items()
            .iter()
            .all(|item| item.source().and_then(|source| source.title()) == Some("Sample"))
    );

    let render = read_json(temp.path(), "render.json");
    assert_eq!(render["entries"], 101);
    assert_eq!(render["entry_pages"], 101);
    assert_eq!(read_feed(temp.path()).items().len(), 100);
}

#[test]
fn reports_all_sources_failed_without_overwriting_history() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure(temp.path(), &server, ("articles", "http"));
    expect_success(&run_with_report(temp.path()));
    let state = temp.path().join("state.json");
    let feed = temp.path().join("public/feeds/sample.xml");
    let before_state = std::fs::read(&state).unwrap();
    let before_feed = std::fs::read(&feed).unwrap();

    let config = temp.path().join("sources.yml");
    let unavailable = std::fs::read_to_string(&config)
        .unwrap()
        .replace("/articles", "/unavailable");
    std::fs::write(config, unavailable).unwrap();
    assert!(!run_with_report(temp.path()).status.success());
    let report = read_report(temp.path());
    assert_eq!(report["status"], "failed");
    assert_eq!(report["error"], "all configured sources failed");
    assert!(report["output"].is_null());
    assert_eq!(report["sources"][0]["retained_articles"], 1);
    assert_eq!(report["sources"][1]["status"], "failed");
    assert_eq!(std::fs::read(state).unwrap(), before_state);
    assert_eq!(std::fs::read(feed).unwrap(), before_feed);
}

#[test]
fn reports_generation_failure_after_successful_fetches() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure(temp.path(), &server, ("articles", "http"));
    std::fs::write(temp.path().join("public"), "").unwrap();

    assert!(!run_with_report(temp.path()).status.success());
    let report = read_report(temp.path());
    assert_eq!(report["status"], "failed");
    assert_eq!(report["sources"][0]["status"], "success");
    assert!(
        report["error"]
            .as_str()
            .unwrap()
            .contains("generate RSS and daily pages")
    );
    assert!(report["output"].is_null());
    assert!(!temp.path().join("state.json").exists());
}

#[test]
#[ignore = "requires npm"]
fn renders_repository_link_and_updates_rich_rss_build_time() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    add_other_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    set_site_model_generated_at(temp.path(), "1970-01-01T00:00:00Z");
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");

    expect_success(&render_rich(temp.path(), &renderer_root));
    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"href="https://github.com/chutian0610/RssOnGithub""#));
    assert!(index.contains(r#"class="github-corner""#));
    assert!(!index.contains(">GitHub 仓库</a>"));
    assert!(index.contains(r#"href="/RssOnGithub/rss.xml""#));
    assert!(index.contains(">全部 RSS</a>"));
    assert!(index.contains(r#"href="/RssOnGithub/opml.xml""#));
    assert!(index.contains(">OPML 导入</a>"));
    assert!(index.contains(r#"<time class="build-time" datetime=""#));
    assert!(index.contains("Asia/Shanghai"));
    assert!(index.contains(r#"<footer class="site-footer">"#));
    assert!(
        index.find(r#"<footer class="site-footer">"#).unwrap()
            < index.find(r#"class="build-time""#).unwrap()
    );
    assert!(
        index.find(r#"<header class="site-header">"#).unwrap()
            < index.find(r#"id="theme-toggle""#).unwrap()
    );
    let first_page_time = build_time(&index);
    let first_feed_times = feed_build_times(temp.path());
    assert!(first_feed_times.contains(&first_page_time));
    assert_eq!(first_feed_times.len(), 2);
    assert!(index.contains("entries/sample/"));
    assert!(index.contains(r#"href="/RssOnGithub/archive/2025-04.html""#));
    assert!(!index.contains("daily/"));
    assert_ne!(
        first_page_time.to_rfc3339(),
        "1970-01-01T00:00:00+00:00",
        "build time must come from rendering, not the collection contract"
    );
    assert_eq!(first_feed_times[0], first_feed_times[1]);

    std::thread::sleep(Duration::from_millis(1100));
    expect_success(&render_rich(temp.path(), &renderer_root));
    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert_ne!(build_time(&index), first_page_time);
    let second_feed_times = feed_build_times(temp.path());
    assert_ne!(second_feed_times[0], first_feed_times[0]);
    assert_eq!(build_time(&index), second_feed_times[0]);
    assert_eq!(second_feed_times[0], second_feed_times[1]);
}

#[test]
#[ignore = "requires npm"]
fn renders_rich_source_catalog_with_empty_sources_and_limits_home_entries() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    add_other_source(temp.path(), &server);
    add_empty_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");
    expect_success(&render_rich(temp.path(), &renderer_root));

    let catalog = std::fs::read_to_string(temp.path().join("public/sources/index.html")).unwrap();
    let sample_position = catalog
        .find(r#"<p class="source-name"><a href="/RssOnGithub/sources/sample.html">Sample</a></p>"#)
        .unwrap();
    let other_position = catalog
        .find(r#"<p class="source-name"><a href="/RssOnGithub/sources/other.html">Other</a></p>"#)
        .unwrap();
    let empty_position = catalog
        .find(r#"<p class="source-name"><a href="/RssOnGithub/sources/empty.html">Empty</a></p>"#)
        .unwrap();
    assert!(sample_position < other_position);
    assert!(other_position < empty_position);
    for source_id in ["sample", "other", "empty"] {
        assert!(catalog.contains(&format!(r#"href="/RssOnGithub/feeds/{source_id}.xml""#)));
    }
    let sample_section = &catalog[sample_position..other_position];
    let other_section = &catalog[other_position..empty_position];
    let empty_section = &catalog[empty_position..];
    assert!(
        sample_section.contains("<span>2 篇</span>"),
        "sample section: {sample_section}"
    );
    assert!(other_section.contains("<span>1 篇</span>"));
    assert!(empty_section.contains("<span>0 篇</span>"));
    assert!(sample_section.contains(&format!(r#"href="{}/page-one""#, server.url)));
    assert!(other_section.contains(&format!(r#"href="{}/articles""#, server.url)));
    assert!(empty_section.contains(&format!(r#"href="{}/unavailable""#, server.url)));
    assert!(other_section.contains(r#"<time datetime="2025-02-03">"#));
    assert!(empty_section.contains("暂无条目"));
    assert!(catalog.contains("暂无条目"));
    assert!(catalog.contains(r#"href="/RssOnGithub/rss.xml""#));
    assert!(catalog.contains(r#"href="/RssOnGithub/opml.xml""#));

    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"href="/RssOnGithub/sources/""#));
    assert!(index.contains(r#"<div class="home-layout">"#));
    assert!(index.contains(r#"class="date-group""#));
    assert!(index.contains(r#"class="reading-list""#));
    assert!(index.contains(r#"href="/RssOnGithub/rss.xml""#));
    assert!(index.contains(r#"href="/RssOnGithub/opml.xml""#));
    assert!(!index.contains(r#"href="feeds/sample.xml""#));
    assert!(!index.contains(r#"href="feeds/other.xml""#));
    assert!(!index.contains(r#"href="feeds/empty.xml""#));
    assert!(!index.contains("data-source-filter"));
    assert!(index.contains("/entries/sample/"));
    assert!(index.contains(r#"href="/RssOnGithub/archive/2025-04.html""#));
    assert!(!index.contains("daily/"));
    assert!(temp.path().join("public/daily/2025-04-03.html").is_file());
}

#[test]
#[ignore = "requires npm"]
fn renders_rich_source_catalog_and_shell_assets() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_many_sources(temp.path(), &server, 12);
    add_empty_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");
    expect_success(&render_rich(temp.path(), &renderer_root));

    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"<nav class="primary-nav" aria-label="主导航">"#));
    assert!(
        index.contains(r#"<a href="/RssOnGithub/" class="active" aria-current="page">首页</a>"#)
    );
    assert!(index.contains(r#"<a href="/RssOnGithub/sources/">来源</a>"#));
    assert!(index.contains(r#"<a href="/RssOnGithub/archive/">归档</a>"#));
    assert!(temp.path().join("public/sources/source-01.html").is_file());
    assert!(temp.path().join("public/sources/index.html").is_file());

    let catalog = std::fs::read_to_string(temp.path().join("public/sources/index.html")).unwrap();
    assert!(catalog.contains("13 个来源"));
    for number in 1..=12 {
        let id = format!("source-{number:02}");
        assert!(catalog.contains(&format!(r#"href="/RssOnGithub/sources/{id}.html""#)));
    }
    assert!(catalog.contains(r#"href="/RssOnGithub/sources/empty.html""#));
    for number in 1..=12 {
        let id = format!("source-{number:02}");
        assert!(catalog.contains(&format!(r#"href="/RssOnGithub/feeds/{id}.xml""#)));
    }
    let entry_path = entry_path_in(&index, "source-01").expect("latest source entry");
    let entry = std::fs::read_to_string(temp.path().join("public").join(&entry_path)).unwrap();
    let source_view =
        std::fs::read_to_string(temp.path().join("public/sources/source-01.html")).unwrap();
    assert!(source_view.contains(r#"href="/RssOnGithub/feeds/source-01.xml""#));
    assert_eq!(entry.matches("<h1").count(), 1);
    assert!(entry.contains(r#"class="github-corner""#));

    assert!(index.contains(r#"id="theme-toggle""#));
    assert!(index.contains(r#"href="/RssOnGithub/assets/"#));
    assert!(index.contains(r#"src="/RssOnGithub/assets/"#));
    assert!(!index.contains(r#"href="/assets/"#));
    assert!(!index.contains(r#"src="/assets/"#));

    assert!(index.contains("/entries/source-01/"));
    assert!(index.contains(r#"href="/RssOnGithub/archive/""#));
    assert!(temp.path().join("public/daily/2025-02-03.html").is_file());
}

#[test]
#[ignore = "requires npm"]
fn renders_rich_entry_title_once_when_source_body_shortens_it() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(
        temp.path(),
        &server,
        "    detail:\n      content: .entry-body\n      max_per_run: 1\n",
    );
    expect_success(&collect(temp.path()));
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");
    expect_success(&render_rich(temp.path(), &renderer_root));

    let entry = read_entry_with_title(temp.path(), "sample", "Newest");
    assert!(entry.contains("<p>Full story</p>"));
    assert_eq!(entry.matches("<h1").count(), 1);
    let breadcrumb = entry
        .find(r#"<nav class="breadcrumb" aria-label="当前位置">"#)
        .expect("breadcrumb");
    let article_body = entry.find(r#"class="article-body""#).expect("article body");
    assert!(breadcrumb < article_body);
    assert!(entry.contains(r#"href="/RssOnGithub/sources/sample.html""#));
    assert_eq!(entry.matches(r#"class="page-actions""#).count(), 1);
    assert!(!entry.contains(r#"class="reading-nav""#));
    assert_eq!(entry.matches("阅读原文").count(), 1);
    assert!(!entry.contains(r#"<a href="" title="" rel="noopener noreferrer"></a>"#));
}

#[test]
#[ignore = "requires Chrome or Chromium"]
fn preserves_rich_site_controls_after_client_navigation() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_many_sources(temp.path(), &server, 12);
    add_empty_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");
    expect_success(&render_rich(temp.path(), &renderer_root));

    let chrome = std::env::var_os("RSSONGITHUB_CHROME_PATH").expect("Chrome or Chromium path");
    let entry_path = entry_path_in(
        &std::fs::read_to_string(temp.path().join("public/index.html")).unwrap(),
        "source-01",
    )
    .expect("latest source entry");
    let entry_url = Url::from_file_path(temp.path().join("public").join(entry_path)).unwrap();
    let _browser_guard = BROWSER_LOCK.lock().unwrap();
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(async {
            let config = BrowserConfig::builder()
                .chrome_executable(chrome)
                .build()
                .map_err(anyhow::Error::msg)
                .unwrap();
            let (browser, mut handler) = Browser::launch(config).await.unwrap();
            tokio::spawn(async move {
                while handler.next().await.is_some_and(|event| event.is_ok()) {}
            });
            let page = browser.new_page(entry_url.as_str()).await.unwrap();
            page.evaluate_expression("!!document.querySelector('.article-body')")
                .await
                .unwrap()
                .into_value::<bool>()
                .unwrap();

            let result = page
                .evaluate_expression(
                    "(() => {
                      document.querySelector('#theme-toggle')?.click();
                      window.scrollTo(0, document.body.scrollHeight);
                      window.dispatchEvent(new Event('scroll'));
                      return JSON.stringify({
                        url: location.href,
                        theme: document.documentElement.classList.contains('theme-dark'),
                        hasToggle: !!document.querySelector('#theme-toggle'),
                        hasFooter: !!document.querySelector('.site-footer'),
                        buttonText: document.querySelector('#theme-toggle')?.textContent,
                      });
                    })()",
                )
                .await
                .unwrap()
                .into_value::<String>()
                .unwrap();
            let value: serde_json::Value = serde_json::from_str(&result).unwrap();
            assert!(value["url"].as_str().unwrap().contains("/entries/"));
            assert_eq!(value["theme"], true);
            assert_eq!(value["buttonText"], "浅色");

            page.evaluate_expression("document.body.style.height = '2000px'")
                .await
                .unwrap();
            page.evaluate_expression("window.scrollTo(0, document.body.scrollHeight)")
                .await
                .unwrap();
            thread::sleep(Duration::from_millis(100));
            let scroll_state = page
                .evaluate_expression(
                    "JSON.stringify({
                      progressWidth: document.querySelector('.progress')?.style.width ?? '',
                      toTopVisible: document.querySelector('.to-top')?.classList.contains('visible') ?? false,
                    })",
                )
                .await
                .unwrap()
                .into_value::<String>()
                .unwrap();
            let scroll_value: serde_json::Value = serde_json::from_str(&scroll_state).unwrap();
            assert!(scroll_value["progressWidth"].as_str().unwrap() != "");
            assert_eq!(scroll_value["toTopVisible"], true);

            page.evaluate_expression("document.querySelector('.to-top').click()")
                .await
                .unwrap();
            thread::sleep(Duration::from_millis(1200));
            let scroll_top = page
                .evaluate_expression("window.scrollY")
                .await
                .unwrap()
                .into_value::<f64>()
                .unwrap();
            assert!(scroll_top < 10.0);
        });
}

#[test]
#[ignore = "requires npm"]
fn renders_rich_yearly_and_monthly_archives_with_limited_home_summary() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_pagination(temp.path(), &server, "");
    expect_success(&collect(temp.path()));
    let mut model = read_json(temp.path(), "site-model.json");
    let newest_reference = serde_json::json!({
        "source_id": model["entries"][0]["source_id"],
        "entry_id": model["entries"][0]["entry_id"],
    });
    let older_reference = serde_json::json!({
        "source_id": model["entries"][1]["source_id"],
        "entry_id": model["entries"][1]["entry_id"],
    });
    model["entries"][0]["archive_date"] = serde_json::json!("2025-04-03");
    model["entries"][1]["archive_date"] = serde_json::json!("2024-12-31");
    model["archive"] = serde_json::json!([
        archive_year(2025, &[4, 3], &newest_reference),
        archive_year(2024, &[12, 11], &older_reference),
    ]);
    std::fs::write(
        temp.path().join("site-model.json"),
        serde_json::to_vec_pretty(&model).unwrap(),
    )
    .unwrap();
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");
    expect_success(&render_rich(temp.path(), &renderer_root));

    let archive_index =
        std::fs::read_to_string(temp.path().join("public/archive/index.html")).unwrap();
    assert!(archive_index.find("2025年").unwrap() < archive_index.find("2024年").unwrap());
    assert!(archive_index.contains(r#"href="/RssOnGithub/archive/2025.html""#));
    assert!(archive_index.contains(r#"href="/RssOnGithub/archive/2024.html""#));
    assert!(archive_index.contains(r#"href="/RssOnGithub/archive/2025-04.html""#));
    assert!(archive_index.contains(r#"href="/RssOnGithub/archive/2024-12.html""#));
    let year = std::fs::read_to_string(temp.path().join("public/archive/2025.html")).unwrap();
    assert!(year.contains(r#"href="/RssOnGithub/archive/2025-04.html""#));
    assert!(year.contains(r#"href="/RssOnGithub/archive/2025-03.html""#));
    assert!(temp.path().join("public/archive/2025-03.html").is_file());
    let month = std::fs::read_to_string(temp.path().join("public/archive/2025-04.html")).unwrap();
    assert!(month.contains(r#"href="/RssOnGithub/entries/"#));
    assert!(entry_path_in(&month, "sample").is_some());
    assert!(!month.contains(r#"href="/RssOnGithub/daily/""#));
    let old_month =
        std::fs::read_to_string(temp.path().join("public/archive/2024-12.html")).unwrap();
    assert!(old_month.contains(r#"href="/RssOnGithub/entries/"#));
    assert!(entry_path_in(&old_month, "sample").is_some());
    assert!(!old_month.contains(r#"href="/RssOnGithub/daily/""#));
    assert!(temp.path().join("public/daily/2024-12-01.html").is_file());
    assert!(temp.path().join("public/archive/2024-11.html").is_file());

    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"href="/RssOnGithub/archive/""#));
    assert!(!index.contains("archive-days"));
    assert_eq!(index.matches(r#"<ol class="time-list">"#).count(), 1);
    assert_eq!(
        index.matches(r#"href="/RssOnGithub/archive/202"#).count(),
        4
    );
    assert_eq!(index.matches(r#"href="/RssOnGithub/archive/""#).count(), 1);
    assert!(index.contains("/entries/sample/"));
    assert!(!index.contains("daily/"));
}

#[test]
#[ignore = "requires npm"]
fn renders_rich_source_reading_views_and_monthly_archives() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_same_url_sources(temp.path(), &server);
    add_empty_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");
    expect_success(&render_rich(temp.path(), &renderer_root));

    let catalog = std::fs::read_to_string(temp.path().join("public/sources/index.html")).unwrap();
    assert!(catalog.contains(r#"href="/RssOnGithub/sources/sample.html""#));
    assert!(catalog.contains(r#"href="/RssOnGithub/sources/other.html""#));
    assert!(catalog.contains(r#"href="/RssOnGithub/sources/empty.html""#));

    for source_id in ["sample", "other"] {
        let view =
            std::fs::read_to_string(temp.path().join(format!("public/sources/{source_id}.html")))
                .unwrap();
        assert!(view.contains(&format!(r#"href="/RssOnGithub/feeds/{source_id}.xml""#)));
        assert!(view.contains(&format!(r#"href="{}/dated-page-one""#, server.url)));
        assert!(view.contains(r#"<nav class="breadcrumb""#));
        assert!(
            view.contains(&format!(
                r#"href="/RssOnGithub/sources/{source_id}/archive/2025-04.html""#
            )),
            "{view}"
        );
        assert!(view.contains("Newest"));
        assert!(view.contains("Older"));
        assert!(view.contains("2 篇"));
        assert!(view.contains("Brief description"));
        assert_eq!(view.matches(&format!("/entries/{source_id}/")).count(), 2);
        let other_source = if source_id == "sample" {
            "other"
        } else {
            "sample"
        };
        assert_eq!(
            view.matches(&format!("/entries/{other_source}/")).count(),
            0
        );
        let newest_position = view.find("Newest").unwrap();
        let older_position = view.find("Older").unwrap();
        assert!(newest_position < older_position);

        let archive_path = temp
            .path()
            .join(format!("public/sources/{source_id}/archive/2025-04.html"));
        let month_view = std::fs::read_to_string(archive_path).unwrap();
        assert!(month_view.contains(&format!(r#"href="/RssOnGithub/sources/{source_id}.html""#)));
        assert!(month_view.contains(r#"<time datetime="2025-04-03">2025-04-03</time>"#));
        assert!(month_view.contains(r#"<time datetime="2025-04-02">2025-04-02</time>"#));
        assert!(month_view.contains("Newest"));
        assert!(month_view.contains("Older"));
        assert!(!month_view.contains("Brief description"));
        assert!(!month_view.contains(r#"class="excerpt""#));
        assert_eq!(
            month_view
                .matches(&format!("/entries/{source_id}/"))
                .count(),
            2
        );
        assert_eq!(
            month_view
                .matches(&format!("/entries/{other_source}/"))
                .count(),
            0
        );
    }

    let empty = std::fs::read_to_string(temp.path().join("public/sources/empty.html")).unwrap();
    assert!(empty.contains("0 篇"));
    assert!(empty.contains("暂无条目"));
    assert!(empty.contains(r#"href="/RssOnGithub/feeds/empty.xml""#));
    assert!(!empty.contains("/entries/"));
}

#[test]
#[ignore = "requires Chrome or Chromium"]
fn navigates_rendered_pages_and_fetches_javascript_article_content() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure(temp.path(), &server, ("browser", "browser"));
    let config = temp.path().join("sources.yml");
    let content = std::fs::read_to_string(&config).unwrap().replace(
        "    mode: browser\n",
        "    mode: browser\n    pagination:\n      next: 'a[rel=\"next\"]'\n      max_pages: 2\n    detail:\n      content: .entry-body\n      max_per_run: 1\n",
    )
    .replace(
        "    timeout_seconds: 10\n",
        "    timeout_seconds: 30\n",
    );
    std::fs::write(config, content).unwrap();
    let chrome = std::env::var_os("RSSONGITHUB_CHROME_PATH");
    let _browser_guard = BROWSER_LOCK.lock().unwrap();
    let output = run(temp.path(), chrome.as_deref().map(Path::new));
    expect_success(&output);
    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 2);
    assert_eq!(feed.items()[1].title(), Some("Rust & RSS"));
    assert_eq!(feed.items()[0].title(), Some("Browser story"));
    assert_eq!(
        feed.items()[0].content(),
        Some("<pre><code>Browser detail</code></pre>")
    );
}

fn configure(path: &Path, server: &Server, sample: (&str, &str)) {
    let config = format!(
        r#"sources:
  - id: sample
    title: Sample
    url: {base}/{route}
    mode: {mode}
    timeout_seconds: 10
    selectors: &selectors
      item: article
      title: a
      link: a
      date: time
  - id: other
    title: Other
    url: {base}/articles
    selectors: *selectors
"#,
        base = server.url,
        route = sample.0,
        mode = sample.1
    );
    std::fs::write(path.join("sources.yml"), config).unwrap();
}

fn configure_pagination(path: &Path, server: &Server, extra: &str) {
    std::fs::write(
        path.join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {}/page-one
    pagination:
      next: 'a[rel="next"]'
      max_pages: 2
{extra}    selectors:
      item: article
      title: a
      link: a
      date: time
      date_pattern: '(\d{{4}}-\d{{2}}-\d{{2}})$'
      summary: p
"#,
            server.url
        ),
    )
    .unwrap();
}

fn configure_rss(path: &Path, server: &Server) {
    std::fs::write(
        path.join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {base}/feed.xml
    mode: rss
    timeout_seconds: 10
  - id: atom-sample
    title: Atom Sample
    url: {base}/atom.xml
    mode: rss
    timeout_seconds: 10
"#,
            base = server.url
        ),
    )
    .unwrap();
}

fn configure_recent_rss(path: &Path, server: &Server) {
    std::fs::write(
        path.join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {base}/recent-rss-feed.xml
    mode: rss
    timeout_seconds: 10
    recent_days: 30
    detail:
      content: .entry-body
      max_per_run: 10
"#,
            base = server.url
        ),
    )
    .unwrap();
}

fn configure_rss_summary(path: &Path, server: &Server, with_detail: bool) {
    let detail = if with_detail {
        "    detail:\n      content: .entry-body\n      max_per_run: 1\n"
    } else {
        ""
    };
    std::fs::write(
        path.join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {base}/rss-summary-feed.xml
    mode: rss
    timeout_seconds: 10
    recent_days: 36500
{detail}"#,
            base = server.url
        ),
    )
    .unwrap();
}

fn configure_html_limit(path: &Path, server: &Server, options: &str, recent_days: Option<u64>) {
    let recent_days = recent_days
        .map(|days| format!("    recent_days: {days}\n"))
        .unwrap_or_default();
    std::fs::write(
        path.join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {base}/limit-page-one
    mode: http
    timeout_seconds: 10
{recent_days}    pagination:
      next: 'a[rel="next"]'
      max_pages: 3
{options}    selectors:
      item: article
      title: a
      link: a
      date: time
      date_pattern: '(\d{{4}}-\d{{2}}-\d{{2}})$'
"#,
            base = server.url
        ),
    )
    .unwrap();
}

fn configure_recent_boundary(path: &Path, server: &Server) {
    std::fs::write(
        path.join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {base}/recent-boundary
    mode: http
    timeout_seconds: 10
    recent_days: 2
    pagination:
      next: 'a[rel="next"]'
      max_items: 10
      delay_seconds: 0
    selectors:
      item: article
      title: a
      link: a
      date: time
      date_pattern: '(\d{{4}}-\d{{2}}-\d{{2}})$'
"#,
            base = server.url
        ),
    )
    .unwrap();
}

fn configure_bounded_recent_window(path: &Path, server: &Server) {
    std::fs::write(
        path.join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {base}/bounded-recent-page
    mode: http
    timeout_seconds: 10
    recent_days: 36500
    pagination:
      next: 'a[rel="next"]'
      max_items: 2
      delay_seconds: 0
    selectors:
      item: article
      title: a
      link: a
      date: time
      date_pattern: '(\d{{4}}-\d{{2}}-\d{{2}})$'
"#,
            base = server.url
        ),
    )
    .unwrap();
}

fn configure_same_url_sources(path: &Path, server: &Server) {
    let selectors = r#"    selectors:
      item: article
      title: a
      link: a
      date: time
      date_pattern: '(\d{4}-\d{2}-\d{2})$'
      summary: p
"#;
    std::fs::write(
        path.join("sources.yml"),
        format!(
            r#"sources:
  - id: sample
    title: Sample
    url: {base}/dated-page-one
    pagination:
      next: 'a[rel="next"]'
      max_pages: 2
{selectors}  - id: other
    title: Other
    url: {base}/dated-page-one
    pagination:
      next: 'a[rel="next"]'
      max_pages: 2
{selectors}"#,
            base = server.url,
        ),
    )
    .unwrap();
}

fn add_other_source(path: &Path, server: &Server) {
    let config = std::fs::read_to_string(path.join("sources.yml")).unwrap();
    std::fs::write(
        path.join("sources.yml"),
        format!(
            "{config}  - id: other\n    title: Other\n    url: {base}/articles\n    selectors:\n      item: article\n      title: a\n      link: a\n      date: time\n",
            base = server.url
        ),
    )
    .unwrap();
}

fn configure_many_sources(path: &Path, server: &Server, count: usize) {
    let sources = (1..=count)
        .map(|number| {
            format!(
                r#"  - id: source-{number:02}
    title: Source {number:02}
    url: {base}/articles
    selectors:
      item: article
      title: a
      link: a
      date: time
"#,
                base = server.url
            )
        })
        .collect::<String>();
    std::fs::write(path.join("sources.yml"), format!("sources:\n{sources}")).unwrap();
}

fn add_empty_source(path: &Path, server: &Server) {
    let config = std::fs::read_to_string(path.join("sources.yml")).unwrap();
    std::fs::write(
        path.join("sources.yml"),
        format!(
            "{config}  - id: empty\n    title: Empty\n    url: {base}/unavailable\n    selectors:\n      item: article\n      title: a\n      link: a\n",
            base = server.url
        ),
    )
    .unwrap();
}

fn run(path: &Path, chrome: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rssongithub"));
    command.current_dir(path).arg("run");
    if let Some(chrome) = chrome {
        command.arg("--chrome-path").arg(chrome);
    }
    command.output().unwrap()
}

fn run_with_report(path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rssongithub"))
        .current_dir(path)
        .args(["run", "--report", "run.json"])
        .output()
        .unwrap()
}

fn run_with_report_and_chrome(path: &Path, chrome: &Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rssongithub"));
    command
        .current_dir(path)
        .args(["run", "--report", "run.json", "--chrome-path"]);
    command.arg(chrome);
    command.output().unwrap()
}

fn collect(path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rssongithub"))
        .current_dir(path)
        .args(["collect", "--collection-run-id", "42"])
        .output()
        .unwrap()
}

fn render(path: &Path, renderer: &str, rich_renderer_root: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rssongithub"));
    command
        .current_dir(path)
        .args(["render", "--renderer", renderer, "--report", "render.json"]);
    if let Some(renderer_root) = rich_renderer_root {
        command.arg("--rich-renderer-root").arg(renderer_root);
    }
    command.output().unwrap()
}

fn render_rich(path: &Path, renderer_root: &Path) -> Output {
    let _renderer_guard = RICH_RENDERER_LOCK.lock().unwrap();
    render(path, "rich", Some(renderer_root))
}

fn set_site_model_generated_at(path: &Path, generated_at: &str) {
    let mut model = read_json(path, "site-model.json");
    model["generated_at"] = serde_json::json!(generated_at);
    std::fs::write(
        path.join("site-model.json"),
        serde_json::to_vec_pretty(&model).unwrap(),
    )
    .unwrap();
}

fn archive_year(
    year: i32,
    months: &[u32],
    entry_reference: &serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "year": year,
        "months": months
            .iter()
            .map(|month| {
                serde_json::json!({
                    "month": month,
                    "days": [{
                        "date": format!("{year}-{month:02}-01"),
                        "count": 1,
                        "entry_refs": [entry_reference],
                    }],
                })
            })
            .collect::<Vec<_>>(),
    })
}

fn build_time(html: &str) -> DateTime<FixedOffset> {
    let marker = r#"<time class="build-time" datetime=""#;
    let start = html.find(marker).expect("build time element") + marker.len();
    let end = start + html[start..].find('"').expect("closed build time datetime");
    DateTime::parse_from_rfc3339(&html[start..end]).expect("valid build time")
}

fn feed_build_times(path: &Path) -> Vec<DateTime<FixedOffset>> {
    let mut times = std::fs::read_dir(path.join("public/feeds"))
        .unwrap()
        .map(|entry| {
            let feed_path = entry.unwrap().path();
            assert_eq!(
                feed_path.extension().and_then(|value| value.to_str()),
                Some("xml")
            );
            let feed = Channel::read_from(std::fs::read(feed_path).unwrap().as_slice()).unwrap();
            DateTime::parse_from_rfc2822(feed.last_build_date().expect("RSS last build date"))
                .unwrap()
        })
        .collect::<Vec<_>>();
    times.sort();
    times
}

fn read_report(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(path.join("run.json")).unwrap()).unwrap()
}

fn expect_success(output: &Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn read_feed(path: &Path) -> Channel {
    let data = std::fs::read(path.join("public/feeds/sample.xml")).unwrap();
    Channel::read_from(data.as_slice()).unwrap()
}

fn read_json(path: &Path, file: &str) -> serde_json::Value {
    serde_json::from_slice(
        &std::fs::read(path.join(file)).unwrap_or_else(|error| panic!("read {file}: {error}")),
    )
    .unwrap()
}

fn read_entry_with_title(path: &Path, source: &str, title: &str) -> String {
    let directory = path.join("public/entries").join(source);
    std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("html"))
        .map(|path| std::fs::read_to_string(path).unwrap())
        .find(|content| content.contains(title))
        .expect("entry page with title")
}

fn entry_path_in(html: &str, source: &str) -> Option<String> {
    let marker = format!("entries/{source}/");
    let start = html.find(&marker)?;
    let rest = &html[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

struct Server {
    url: String,
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (stop, stopped) = mpsc::channel();
        let worker = thread::spawn(move || {
            while stopped.try_recv().is_err() {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = serve(stream);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("{error}"),
                }
            }
        });
        Self {
            url,
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        self.worker.take().unwrap().join().unwrap();
    }
}

fn serve(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    let mut request = String::new();
    let mut reader = BufReader::new(&stream);
    reader.read_line(&mut request)?;
    let mut header = String::new();
    loop {
        header.clear();
        if reader.read_line(&mut header)? == 0 || header == "\r\n" {
            break;
        }
    }
    let (status, body) = match request.split_whitespace().nth(1) {
        Some("/articles" | "/items") => ("200 OK", format!("{ARTICLE}{FUTURE_ARTICLE}")),
        Some("/page-one") => ("200 OK", FIRST_PAGE.to_owned()),
        Some("/dated-page-one") => ("200 OK", dated_first_page()),
        Some("/broken-next") => ("200 OK", FIRST_PAGE.replace("/page-two", "/unavailable")),
        Some("/bad-dates") => (
            "200 OK",
            FIRST_PAGE.replace("Posted on 2025-04-03", "Date unavailable"),
        ),
        Some("/page-two") => ("200 OK", SECOND_PAGE.to_owned()),
        Some("/dated-page-two") => ("200 OK", DATED_SECOND_PAGE.to_owned()),
        Some("/ordinal-page") => ("200 OK", ORDINAL_PAGE.to_owned()),
        Some("/new-story") => ("200 OK", STORY_BODY.to_owned()),
        Some("/dated-old") => ("200 OK", STORY_BODY.to_owned()),
        Some("/browser") => ("200 OK", BROWSER_PAGE.to_owned()),
        Some("/browser-page-two") => ("200 OK", BROWSER_MORE.to_owned()),
        Some("/browser-story") => ("200 OK", BROWSER_STORY.to_owned()),
        Some("/feed.xml") => ("200 OK", FEED.to_owned()),
        Some("/atom.xml") => ("200 OK", ATOM_FEED.to_owned()),
        Some("/rss-summary-feed.xml") => ("200 OK", RSS_SUMMARY_FEED.to_owned()),
        Some("/recent-rss-feed.xml") => {
            let now = chrono::Utc::now();
            let expired_at = now - chrono::Duration::days(31);
            (
                "200 OK",
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0">
  <channel>
    <title>Recent feed</title><link>/</link><description>Test feed</description>
    <item>
      <title>Feed story</title><link>/feed-story</link>
      <pubDate>{}</pubDate>
    </item>
    <item>
      <title>Expired feed story</title><link>/expired-story</link>
      <pubDate>{}</pubDate>
    </item>
  </channel>
</rss>"#,
                    now.to_rfc2822(),
                    expired_at.to_rfc2822(),
                ),
            )
        }
        Some("/rss-summary-story-one") => ("200 OK", RSS_DETAIL_PAGE.replace("{number}", "one")),
        Some("/rss-summary-story-two") => ("200 OK", RSS_DETAIL_PAGE.replace("{number}", "two")),
        Some("/limit-page-one" | "/browser-limit-page-one") => (
            "200 OK",
            LIMIT_PAGE
                .replace("{number}", "1")
                .replace("{date}", "2025-04-03")
                .replace("{next}", r#"<a rel="next" href="/limit-page-two">Next</a>"#),
        ),
        Some("/limit-page-two" | "/browser-limit-page-two") => (
            "200 OK",
            LIMIT_PAGE
                .replace("{number}", "2")
                .replace("{date}", "2025-04-02")
                .replace(
                    "{next}",
                    r#"<a rel="next" href="/limit-page-three">Next</a>"#,
                ),
        ),
        Some("/limit-page-three" | "/browser-limit-page-three") => (
            "200 OK",
            LIMIT_PAGE
                .replace("{number}", "3")
                .replace("{date}", "2025-04-01")
                .replace("{next}", ""),
        ),
        Some("/recent-boundary") => {
            let timezone = chrono_tz::Asia::Shanghai;
            let today = chrono::Utc::now().with_timezone(&timezone).date_naive();
            let old = today - chrono::Duration::days(3);
            let body = format!(
                r#"<article><a href="/recent">Recent</a><time>{today}</time></article><article><a href="/old">Old</a><time>{old}</time></article>"#
            );
            ("200 OK", body)
        }
        Some("/bounded-recent-page") => {
            let timezone = chrono_tz::Asia::Shanghai;
            let today = chrono::Utc::now().with_timezone(&timezone).date_naive();
            let body = format!(
                r#"<article><a href="/bounded-one">Bounded one</a><time>{today}</time></article><article><a href="/bounded-two">Bounded two</a><time>{}</time></article><article><a href="/bounded-three">Bounded three</a><time>{}</time></article>"#,
                today - chrono::Duration::days(1),
                today - chrono::Duration::days(2),
            );
            ("200 OK", body)
        }
        _ => ("503 Service Unavailable", String::new()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
