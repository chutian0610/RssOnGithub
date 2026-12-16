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
        assert!(page.contains("RSS 生成于"));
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
    assert!(index.contains("Asia/Shanghai"));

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
    assert!(index.contains(r#"href="rss.xml""#));
    assert!(index.contains(">全部 RSS</a>"));
    assert!(index.contains(r#"href="opml.xml""#));
    assert!(index.contains(">OPML 导入</a>"));
    assert!(index.contains(r#"<time class="build-time" datetime=""#));
    assert!(index.contains("Asia/Shanghai"));
    assert!(index.contains(r#"<footer class="site-footer">"#));
    assert!(
        index.find(r#"<footer class="site-footer">"#).unwrap()
            < index.find(r#"class="build-time""#).unwrap()
    );
    let first_page_time = build_time(&index);
    let first_feed_times = feed_build_times(temp.path());
    assert!(first_feed_times.contains(&first_page_time));
    assert_eq!(first_feed_times.len(), 2);
    assert!(index.contains("entries/sample/"));
    assert!(index.contains(r#"href="archive/2025-04.html""#));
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
    let sample_position = catalog.find("<h2>Sample</h2>").unwrap();
    let other_position = catalog.find("<h2>Other</h2>").unwrap();
    let empty_position = catalog.find("<h2>Empty</h2>").unwrap();
    assert!(sample_position < other_position);
    assert!(other_position < empty_position);
    for source_id in ["sample", "other", "empty"] {
        assert!(catalog.contains(&format!(r#"href="../feeds/{source_id}.xml""#)));
    }
    let sample_section = &catalog[sample_position..other_position];
    let other_section = &catalog[other_position..empty_position];
    let empty_section = &catalog[empty_position..];
    assert!(sample_section.contains(r#"<p class="count">2 篇</p>"#));
    assert!(other_section.contains(r#"<p class="count">1 篇</p>"#));
    assert!(empty_section.contains(r#"<p class="count">0 篇</p>"#));
    assert!(sample_section.contains(&format!(r#"href="{}/page-one""#, server.url)));
    assert!(other_section.contains(&format!(r#"href="{}/articles""#, server.url)));
    assert!(empty_section.contains(&format!(r#"href="{}/unavailable""#, server.url)));
    assert!(other_section.contains(r#"<time datetime="2025-02-03">"#));
    assert!(empty_section.contains("暂无条目"));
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
    assert!(!index.contains("data-source-filter"));
    assert!(index.contains("entries/sample/"));
    assert!(index.contains(r#"href="archive/2025-04.html""#));
    assert!(!index.contains("daily/"));
    assert!(temp.path().join("public/daily/2025-04-03.html").is_file());
}

#[test]
#[ignore = "requires npm"]
fn renders_rich_collapsible_searchable_source_selector() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_many_sources(temp.path(), &server, 12);
    add_empty_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");
    expect_success(&render_rich(temp.path(), &renderer_root));

    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"<details class="source-selector" data-source-selector>"#));
    assert!(!index.contains(r#"<details class="source-selector" data-source-selector open>"#));
    assert_eq!(
        index.matches(r#"<details class="source-selector""#).count(),
        1
    );
    assert!(index.contains(r#"<summary id="source-selector-summary">"#));
    assert!(
        index.contains(r#"<label class="visually-hidden" for="source-search">查找来源</label>"#)
    );
    assert!(index.contains(
        r#"<input id="source-search" class="source-search" type="search" autocomplete="off" aria-controls="source-options" aria-describedby="source-selector-count" placeholder="查找来源">"#
    ));
    assert!(index.contains(
        r#"<p id="source-selector-count" class="source-selector-count" aria-live="polite" aria-atomic="true">"#
    ));
    assert!(index.contains(r#"<ul id="source-options" class="source-options">"#));
    assert!(index.contains(r#"id="source-selector-count""#));
    assert!(index.contains("13 个来源"));
    assert_eq!(index.matches(r#"class="source-option""#).count(), 13);
    for number in 1..=12 {
        let id = format!("source-{number:02}");
        assert!(index.contains(&format!(r#"href="sources/{id}.html""#)));
        assert!(index.contains(&format!(r#"data-search="{id} Source {number:02}""#)));
    }
    assert!(index.contains(r#"href="sources/empty.html""#));
    assert!(index.contains(r#"data-search="empty Empty""#));
    assert!(temp.path().join("public/sources/source-01.html").is_file());
    assert!(temp.path().join("public/sources/index.html").is_file());

    let catalog = std::fs::read_to_string(temp.path().join("public/sources/index.html")).unwrap();
    for number in 1..=12 {
        let id = format!("source-{number:02}");
        assert!(catalog.contains(&format!(r#"href="../feeds/{id}.xml""#)));
    }
    let entry_path = entry_path_in(&index, "source-01").expect("latest source entry");
    let entry = std::fs::read_to_string(temp.path().join("public").join(&entry_path)).unwrap();
    let source_view =
        std::fs::read_to_string(temp.path().join("public/sources/source-01.html")).unwrap();
    assert!(source_view.contains(r#"href="../feeds/source-01.xml""#));
    assert_eq!(entry.matches("<h1").count(), 1);
    assert!(entry.contains(r#"class="github-corner""#));

    assert!(index.contains("source-option"));
    assert!(index.contains("ArrowDown"));
    assert!(index.contains("ArrowUp"));
    assert!(index.contains("Escape"));
    assert!(index.contains(r#"href="/RssOnGithub/assets/"#));
    assert!(index.contains(r#"src="/RssOnGithub/assets/"#));
    assert!(!index.contains(r#"href="/assets/"#));
    assert!(!index.contains(r#"src="/assets/"#));

    assert!(index.contains("entries/source-01/"));
    assert!(index.contains(r#"href="archive/""#));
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
    let reading_nav = entry
        .find(r#"<nav class="reading-nav""#)
        .expect("reading nav");
    let article_body = entry.find(r#"class="article-body""#).expect("article body");
    assert!(reading_nav < article_body);
    assert!(entry.contains(r#"href="../../sources/sample.html""#));
    assert!(entry.contains(r#"href="../../index.html""#));
    assert_eq!(entry.matches(r#"class="entry-actions""#).count(), 1);
    assert_eq!(entry.matches("阅读原文").count(), 1);
    assert!(!entry.contains(">返回首页</a>"));
}

#[test]
#[ignore = "requires Chrome or Chromium"]
fn exercises_rich_source_selector_filtering_and_keyboard_navigation() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure_many_sources(temp.path(), &server, 12);
    add_empty_source(temp.path(), &server);
    expect_success(&collect(temp.path()));
    let renderer_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("renderer/rich");
    expect_success(&render_rich(temp.path(), &renderer_root));

    let chrome = std::env::var_os("RSSONGITHUB_CHROME_PATH").expect("Chrome or Chromium path");
    let index_url = Url::from_file_path(temp.path().join("public/index.html")).unwrap();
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
            let page = browser.new_page(index_url.as_str()).await.unwrap();

            let open = page
                .evaluate_expression("document.querySelector('[data-source-selector]').open")
                .await
                .unwrap()
                .into_value::<bool>()
                .unwrap();
            assert!(!open);

            let summary = page.find_element("#source-selector-summary").await.unwrap();
            summary.click().await.unwrap();
            let open = page
                .evaluate_expression("document.querySelector('[data-source-selector]').open")
                .await
                .unwrap()
                .into_value::<bool>()
                .unwrap();
            assert!(open);

            let input = page.find_element("#source-search").await.unwrap();
            input
                .click()
                .await
                .unwrap()
                .type_str("Source 0")
                .await
                .unwrap();
            let result = page
                .evaluate_expression(
                    "JSON.stringify({
                      visible: Array.from(document.querySelectorAll('.source-option')).filter((option) => !option.hidden).length,
                      count: document.querySelector('#source-selector-count').textContent,
                    })",
                )
                .await
                .unwrap()
                .into_value::<String>()
                .unwrap();
            let value: serde_json::Value = serde_json::from_str(&result).unwrap();
            assert_eq!(value["visible"], 9);
            assert_eq!(value["count"], "9 / 13 个来源");

            input.press_key("ArrowDown").await.unwrap();
            let focused = page
                .evaluate_expression("document.activeElement?.textContent?.trim() ?? ''")
                .await
                .unwrap()
                .into_value::<String>()
                .unwrap();
            assert!(focused.contains("Source 01"));

            input.press_key("ArrowDown").await.unwrap();
            let focused = page
                .evaluate_expression("document.activeElement?.textContent?.trim() ?? ''")
                .await
                .unwrap()
                .into_value::<String>()
                .unwrap();
            assert!(focused.contains("Source 02"));

            input.press_key("ArrowUp").await.unwrap();
            let focused = page
                .evaluate_expression("document.activeElement?.textContent?.trim() ?? ''")
                .await
                .unwrap()
                .into_value::<String>()
                .unwrap();
            assert!(focused.contains("Source 01"));

            input.press_key("Escape").await.unwrap();
            let state = page
                .evaluate_expression(
                    "JSON.stringify({
                      open: document.querySelector('[data-source-selector]').open,
                      focused: document.activeElement?.id ?? '',
                    })",
                )
                .await
                .unwrap()
                .into_value::<String>()
                .unwrap();
            let value: serde_json::Value = serde_json::from_str(&state).unwrap();
            assert_eq!(value["open"], false);
            assert_eq!(value["focused"], "source-selector-summary");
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
    assert!(archive_index.contains(r#"href="2025.html""#));
    assert!(archive_index.contains(r#"href="2024.html""#));
    assert!(archive_index.contains(r#"href="2025-04.html""#));
    assert!(archive_index.contains(r#"href="2024-12.html""#));
    let year = std::fs::read_to_string(temp.path().join("public/archive/2025.html")).unwrap();
    assert!(year.contains(r#"href="2025-04.html""#));
    assert!(year.contains(r#"href="2025-03.html""#));
    assert!(temp.path().join("public/archive/2025-03.html").is_file());
    let month = std::fs::read_to_string(temp.path().join("public/archive/2025-04.html")).unwrap();
    assert!(month.contains(r#"href="../daily/2025-04-01.html""#));
    let old_month =
        std::fs::read_to_string(temp.path().join("public/archive/2024-12.html")).unwrap();
    assert!(old_month.contains(r#"href="../daily/2024-12-01.html""#));
    assert!(temp.path().join("public/daily/2024-12-01.html").is_file());
    assert!(temp.path().join("public/archive/2024-11.html").is_file());

    let index = std::fs::read_to_string(temp.path().join("public/index.html")).unwrap();
    assert!(index.contains(r#"href="archive/""#));
    assert!(!index.contains("archive-days"));
    assert_eq!(index.matches(r#"<ul class="archive-summary">"#).count(), 1);
    assert_eq!(index.matches(r#"href="archive/202"#).count(), 3);
    assert_eq!(index.matches(r#"href="archive/""#).count(), 1);
    assert!(index.contains("entries/sample/"));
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
    assert!(catalog.contains(r#"href="sample.html""#));
    assert!(catalog.contains(r#"href="other.html""#));
    assert!(catalog.contains(r#"href="empty.html""#));

    for source_id in ["sample", "other"] {
        let view =
            std::fs::read_to_string(temp.path().join(format!("public/sources/{source_id}.html")))
                .unwrap();
        assert!(view.contains(&format!(r#"href="../feeds/{source_id}.xml""#)));
        assert!(view.contains(&format!(r#"href="{}/dated-page-one""#, server.url)));
        assert!(view.contains(r#"href="index.html""#));
        assert!(
            view.contains(&format!(r#"href="{source_id}/archive/2025-04.html""#)),
            "{view}"
        );
        assert!(view.contains("Newest"));
        assert!(view.contains("Older"));
        assert!(view.contains("2 篇"));
        assert!(view.contains("Brief description"));
        assert_eq!(view.matches(&format!("entries/{source_id}/")).count(), 2);
        let other_source = if source_id == "sample" {
            "other"
        } else {
            "sample"
        };
        assert_eq!(view.matches(&format!("entries/{other_source}/")).count(), 0);
        let newest_position = view.find("Newest").unwrap();
        let older_position = view.find("Older").unwrap();
        assert!(newest_position < older_position);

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
    serde_json::from_slice(&std::fs::read(path.join(file)).unwrap()).unwrap()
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
        Some("/new-story") => ("200 OK", STORY_BODY.to_owned()),
        Some("/dated-old") => ("200 OK", STORY_BODY.to_owned()),
        Some("/browser") => ("200 OK", BROWSER_PAGE.to_owned()),
        Some("/browser-page-two") => ("200 OK", BROWSER_MORE.to_owned()),
        Some("/browser-story") => ("200 OK", BROWSER_STORY.to_owned()),
        _ => ("503 Service Unavailable", String::new()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
