use std::fs;
use std::path::Path;
use std::{cmp::Reverse, collections::BTreeMap, fmt::Write as _};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, NaiveDate, SecondsFormat, Utc};
use html_escape::{encode_double_quoted_attribute, encode_text};
use rss::{Channel, ChannelBuilder, Guid, ItemBuilder, Source};

use crate::{
    config::Config,
    extract::xml_text,
    file::write_file,
    site_model::{ArchiveMonth, ArchiveYear, SiteModel, SiteModelEntry, SiteModelSource},
    state::State,
};

#[derive(Clone, Copy)]
pub struct GeneratedSite {
    pub feeds: usize,
    pub daily_pages: usize,
}

#[derive(Clone, Copy)]
pub struct RenderedSite {
    pub feeds: usize,
    pub entry_pages: usize,
    pub date_indexes: usize,
}

pub fn render(config: &Config, state: &State, out: &Path) -> Result<GeneratedSite> {
    let model = SiteModel::build(config, state, None, Utc::now());
    render_plain(&model, out).map(|site| GeneratedSite {
        feeds: site.feeds,
        daily_pages: site.date_indexes,
    })
}

pub fn render_plain(model: &SiteModel, out: &Path) -> Result<RenderedSite> {
    render_plain_at(model, out, Utc::now())
}

fn render_plain_at(
    model: &SiteModel,
    out: &Path,
    generated_at: DateTime<Utc>,
) -> Result<RenderedSite> {
    let feeds = render_feeds(model, out, generated_at)?;
    render_aggregate_feed(model, out, generated_at)?;
    render_opml(model, out)?;
    render_source_catalog(model, out, generated_at)?;
    render_source_pages(model, out, generated_at)?;
    let entry_pages = render_entries(model, out, generated_at)?;
    let date_indexes = render_date_indexes(model, out, generated_at)?;
    render_archives(model, out, generated_at)?;
    render_home(model, out, generated_at)?;
    write_file(&out.join("site.css"), include_bytes!("site.css"), 0o644)?;
    validate_feeds(out, feeds)?;

    Ok(RenderedSite {
        feeds,
        entry_pages,
        date_indexes,
    })
}

pub fn render_rich(model: &SiteModel, out: &Path, renderer_root: &Path) -> Result<RenderedSite> {
    render_rich_at(model, out, renderer_root, Utc::now())
}

fn render_rich_at(
    model: &SiteModel,
    out: &Path,
    renderer_root: &Path,
    rendered_at: DateTime<Utc>,
) -> Result<RenderedSite> {
    let rendered = tempfile::tempdir().context("create rendered site staging directory")?;
    let feeds = render_feeds(model, rendered.path(), rendered_at)?;
    render_aggregate_feed(model, rendered.path(), rendered_at)?;
    render_opml(model, rendered.path())?;
    rich::render(model, rendered.path(), renderer_root, rendered_at)?;
    validate_feeds(rendered.path(), feeds)?;
    rich::replace_output(rendered.path(), out)?;
    let entry_pages = model.entries.len();
    let date_indexes = model
        .archive
        .iter()
        .flat_map(|year| year.months.iter())
        .flat_map(|month| month.days.iter())
        .count();
    Ok(RenderedSite {
        feeds,
        entry_pages,
        date_indexes,
    })
}

mod rich {
    use std::{fs, path::Path, process::Command};

    use anyhow::{Context, Result};
    use chrono::{DateTime, Utc};

    use super::{REPOSITORY_URL, SiteModel, rendered_at_attribute, rendered_at_display};

    pub(super) fn render(
        model: &SiteModel,
        out: &Path,
        renderer_root: &Path,
        rendered_at: DateTime<Utc>,
    ) -> Result<()> {
        let build_root = tempfile::tempdir().context("create rich renderer build directory")?;
        copy_tree(renderer_root, build_root.path())
            .with_context(|| format!("copy rich renderer from {}", renderer_root.display()))?;
        let model_path = build_root.path().join("src/data/site-model.json");
        fs::create_dir_all(
            model_path
                .parent()
                .context("rich renderer data directory")?,
        )?;
        let metadata_path = build_root.path().join("src/data/render.json");
        fs::create_dir_all(
            metadata_path
                .parent()
                .context("rich renderer data directory")?,
        )?;
        fs::write(
            &metadata_path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "rendered_at": rendered_at_attribute(rendered_at),
                "rendered_at_display": rendered_at_display(rendered_at),
                "repository_url": REPOSITORY_URL,
            }))?,
        )
        .with_context(|| format!("write {}", metadata_path.display()))?;
        fs::write(&model_path, serde_json::to_vec_pretty(model)?)
            .with_context(|| format!("write {}", model_path.display()))?;

        run_command(
            &mut {
                let mut command = Command::new("npm");
                command
                    .args(["ci", "--ignore-scripts"])
                    .current_dir(build_root.path());
                command
            },
            "install rich renderer dependencies",
        )?;
        run_command(
            &mut {
                let mut command = Command::new("npm");
                command
                    .args(["run", "build"])
                    .current_dir(build_root.path());
                command
            },
            "build rich renderer",
        )?;

        copy_tree(&build_root.path().join("dist"), out)
            .context("copy rich renderer build output")?;
        Ok(())
    }

    pub(super) fn replace_output(source: &Path, target: &Path) -> Result<()> {
        fs::create_dir_all(target).context("create site output directory")?;
        for entry in fs::read_dir(target)
            .with_context(|| format!("read existing site output {}", target.display()))?
        {
            let path = entry?.path();
            if path.is_dir() {
                fs::remove_dir_all(&path).with_context(|| format!("remove {}", path.display()))?;
            } else {
                fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
            }
        }
        copy_tree(source, target)
            .with_context(|| format!("copy rendered site into {}", target.display()))
    }

    fn run_command(command: &mut Command, description: &'static str) -> Result<()> {
        let output = command
            .output()
            .context(format!("{description} with npm"))?;
        if output.status.success() {
            return Ok(());
        }
        let mut message = String::from_utf8_lossy(&output.stdout).into_owned();
        message.push_str(&String::from_utf8_lossy(&output.stderr));
        anyhow::bail!("{description} failed: {message}")
    }

    fn copy_tree(source: &Path, target: &Path) -> Result<()> {
        fs::create_dir_all(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            let source_path = entry.path();
            let target_path = target.join(entry.file_name());
            if source_path.is_dir() {
                let name = entry.file_name();
                if name == "node_modules" || name == "dist" || name == ".astro" {
                    continue;
                }
                copy_tree(&source_path, &target_path)?;
            } else {
                fs::copy(&source_path, &target_path)?;
            }
        }
        Ok(())
    }
}

fn render_feeds(model: &SiteModel, out: &Path, rendered_at: DateTime<Utc>) -> Result<usize> {
    let mut feeds = 0;
    for source in &model.sources {
        let items = model
            .entries
            .iter()
            .filter(|entry| entry.source_id == source.id)
            .take(100)
            .map(|entry| source_feed_item(entry, source))
            .collect::<Vec<_>>();
        let channel = ChannelBuilder::default()
            .title(xml_text(&source.title))
            .link(source.url.clone())
            .description(format!("{} 的文章更新", xml_text(&source.title)))
            .last_build_date(rendered_at.to_rfc2822())
            .items(items)
            .build();
        write_file(
            &out.join(format!("feeds/{}.xml", source.id)),
            channel.to_string().as_bytes(),
            0o644,
        )?;
        feeds += 1;
    }
    Ok(feeds)
}

fn validate_feeds(out: &Path, expected: usize) -> Result<()> {
    let feeds_directory = out.join("feeds");
    let mut feeds = Vec::new();
    for entry in fs::read_dir(&feeds_directory)
        .with_context(|| format!("read RSS output {}", feeds_directory.display()))?
    {
        let path = entry?.path();
        if path.extension().and_then(|extension| extension.to_str()) == Some("xml") {
            feeds.push(path);
        }
    }
    feeds.sort();

    ensure!(
        feeds.len() == expected,
        "expected {} RSS feeds, found {}",
        expected,
        feeds.len()
    );
    for feed in feeds {
        let data = fs::read(&feed).with_context(|| format!("read RSS feed {}", feed.display()))?;
        Channel::read_from(&data[..])
            .with_context(|| format!("validate RSS feed {}", feed.display()))?;
    }
    Ok(())
}

fn render_aggregate_feed(model: &SiteModel, out: &Path, rendered_at: DateTime<Utc>) -> Result<()> {
    let items = model
        .entries
        .iter()
        .take(100)
        .map(|entry| {
            let source = model
                .source(&entry.source_id)
                .expect("site model validates entry sources");
            aggregate_item(entry, source)
        })
        .collect::<Vec<_>>();
    let channel = ChannelBuilder::default()
        .title("RssOnGithub")
        .link(REPOSITORY_URL)
        .description("全部来源的文章更新")
        .last_build_date(rendered_at.to_rfc2822())
        .items(items)
        .build();
    write_file(&out.join("rss.xml"), channel.to_string().as_bytes(), 0o644)?;

    let aggregate_data = fs::read(out.join("rss.xml"))?;
    Channel::read_from(aggregate_data.as_slice()).context("validate aggregate RSS")?;
    Ok(())
}

fn aggregate_item(entry: &SiteModelEntry, source: &SiteModelSource) -> rss::Item {
    let mut item = source_feed_item(entry, source);
    item.source = Some(Source {
        url: source.url.clone(),
        title: Some(xml_text(&source.title)),
    });
    item
}

fn source_feed_item(entry: &SiteModelEntry, source: &SiteModelSource) -> rss::Item {
    ItemBuilder::default()
        .title(xml_text(&entry.title))
        .link(entry.url.clone())
        .guid(Guid {
            value: entry.entry_id.clone(),
            permalink: false,
        })
        .pub_date(
            entry
                .published_at
                .unwrap_or(entry.first_seen_at)
                .to_rfc2822(),
        )
        .description(entry.summary_html.clone())
        .content(
            entry
                .content_html
                .clone()
                .filter(|_| source.content_enabled),
        )
        .build()
}

fn render_opml(model: &SiteModel, out: &Path) -> Result<()> {
    let mut outlines = String::new();
    for source in &model.sources {
        let title = xml_text(&source.title);
        let site_url = xml_text(&source.url);
        let feed_url = format!("{SITE_BASE_URL}feeds/{}.xml", source.id);
        let title = encode_double_quoted_attribute(&title);
        let site_url = encode_double_quoted_attribute(&site_url);
        let feed_url = encode_double_quoted_attribute(&feed_url);
        write!(
            outlines,
            "<outline type=\"rss\" text=\"{title}\" title=\"{title}\" xmlUrl=\"{feed_url}\" htmlUrl=\"{site_url}\"/>"
        )?;
    }
    let opml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\"><head><title>RssOnGithub Feeds</title></head><body>{outlines}</body></opml>\n"
    );
    write_file(&out.join("opml.xml"), opml.as_bytes(), 0o644)?;
    Ok(())
}

fn render_source_catalog(model: &SiteModel, out: &Path, rendered_at: DateTime<Utc>) -> Result<()> {
    let mut body = String::from(
        "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"../index.html\">首页</a></nav><h1>来源目录</h1><nav aria-label=\"批量订阅\"><ul class=\"feeds\"><li><a href=\"../rss.xml\" aria-label=\"订阅全部来源 RSS\">全部 RSS</a></li><li><a href=\"../opml.xml\" download=\"opml.xml\" aria-label=\"下载 OPML 批量导入文件\">OPML 导入</a></li></ul></nav></header><ol class=\"sources\">",
    );
    for source in &model.sources {
        let entries = model
            .entries
            .iter()
            .filter(|entry| entry.source_id == source.id)
            .collect::<Vec<_>>();
        let latest = entries.iter().max_by_key(|entry| entry.archive_date);
        let source_text = encode_text(&source.title);
        let source_attribute = encode_double_quoted_attribute(&source.title);
        let feed_url = format!("../feeds/{}.xml", source.id);
        let feed_attribute = encode_double_quoted_attribute(&feed_url);
        let site_attribute = encode_double_quoted_attribute(&source.url);
        let _ = write!(
            body,
            "<li><h2>{source_text}</h2><p class=\"count\">{} 篇</p>",
            entries.len()
        );
        if let Some(entry) = latest {
            let _ = write!(
                body,
                "<p class=\"meta\">最近更新<time datetime=\"{}\">{}</time></p>",
                entry.archive_date,
                format_date(entry.archive_date)
            );
        } else {
            body.push_str("<p class=\"meta\">暂无条目</p>");
        }
        let reading_attribute = encode_double_quoted_attribute(&source.id);
        let _ = write!(
            body,
            "<nav aria-label=\"{source_attribute} 阅读\"><a href=\"{reading_attribute}.html\" aria-label=\"打开 {source_attribute} 阅读视图\">阅读</a><a href=\"{feed_attribute}\" aria-label=\"订阅 {source_attribute} RSS\">RSS</a><a href=\"{site_attribute}\" rel=\"noopener noreferrer\">原文站点</a></nav></li>"
        );
    }
    body.push_str("</ol>");

    write_file(
        &out.join("sources/index.html"),
        page("来源目录", &body, "../", rendered_at).as_bytes(),
        0o644,
    )?;
    Ok(())
}

fn render_source_pages(model: &SiteModel, out: &Path, rendered_at: DateTime<Utc>) -> Result<()> {
    for source in &model.sources {
        let entries = source_entries(model, &source.id);
        let months = source_archive_months(model, &source.id);
        let source_text = encode_text(&source.title);
        let source_attribute = encode_double_quoted_attribute(&source.title);
        let source_id_attribute = encode_double_quoted_attribute(&source.id);
        let mut body = format!(
            "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"index.html\">来源目录</a></nav><h1>{source_text}</h1><p class=\"count\">{} 篇</p><nav aria-label=\"{source_attribute} 订阅\"><ul class=\"feeds\"><li><a href=\"../feeds/{}.xml\" aria-label=\"订阅 {source_attribute} RSS\">RSS</a></li><li><a href=\"{}\" rel=\"noopener noreferrer\">原文站点</a></li></ul></nav></header>",
            entries.len(),
            source_id_attribute,
            encode_double_quoted_attribute(&source.url),
        );

        if !months.is_empty() {
            body.push_str("<nav class=\"source-months\" aria-label=\"月度归档\"><ol>");
            for (year, month) in &months {
                let _ = write!(
                    body,
                    "<li><a href=\"{source_id_attribute}/archive/{}-{:02}.html\"><time datetime=\"{}-{:02}\">{}年{}月</time><span>{} 篇</span></a></li>",
                    *year,
                    *month,
                    *year,
                    *month,
                    *year,
                    *month,
                    source_month_entry_count(model, *year, *month, &source.id),
                );
            }
            body.push_str("</ol></nav>");
        }

        if entries.is_empty() {
            body.push_str("<p class=\"empty\">暂无条目</p>");
        } else {
            body.push_str("<ol class=\"articles\">");
            for entry in entries {
                body.push_str("<li>");
                write_entry_summary(&mut body, model, entry, "../");
                body.push_str("</li>");
            }
            body.push_str("</ol>");
        }

        write_file(
            &out.join(format!("sources/{}.html", source.id)),
            page(&source.title, &body, "../", rendered_at).as_bytes(),
            0o644,
        )?;

        for (year, month) in months {
            let month_entries = source_month_entries(model, year, month, &source.id);
            let mut month_body = format!(
                "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"../../{}.html\">{}</a><a href=\"../../index.html\">来源目录</a></nav><h1><time datetime=\"{}-{:02}\">{}年{}月</time></h1><p class=\"count\">{} 篇</p></header><div class=\"source-days\">",
                source_id_attribute,
                source_text,
                year,
                month,
                year,
                month,
                month_entries.len(),
            );
            for (date, entries) in month_entries {
                month_body.push_str(&format!(
                    "<section class=\"source-day\"><h2><a href=\"../../../daily/{date}.html\"><time datetime=\"{date}\">{}</time></a></h2><ol class=\"articles\">",
                    format_date(date),
                ));
                for entry in entries {
                    month_body.push_str("<li>");
                    write_entry_reference(&mut month_body, model, entry, "../../../");
                    month_body.push_str("</li>");
                }
                month_body.push_str("</ol></section>");
            }
            month_body.push_str("</div>");
            write_file(
                &out.join(format!(
                    "sources/{}/archive/{}-{:02}.html",
                    source.id, year, month,
                )),
                page(
                    &format!("{} | {}年{}月", source.title, year, month),
                    &month_body,
                    "../../../",
                    rendered_at,
                )
                .as_bytes(),
                0o644,
            )?;
        }
    }
    Ok(())
}

fn render_entries(model: &SiteModel, out: &Path, rendered_at: DateTime<Utc>) -> Result<usize> {
    for entry in &model.entries {
        let source = model
            .source(&entry.source_id)
            .expect("site model validates entry sources");
        let body = format!(
            "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"../../index.html\">全部日期</a></nav><h1>{}</h1><p class=\"meta\"><span>{}</span><time datetime=\"{}\">{}</time></p></header><article class=\"entry-page\">{}{}<p class=\"original-link\"><a href=\"{}\">阅读原文</a></p></article>",
            encode_text(&entry.title),
            encode_text(&source.title),
            entry.archive_date,
            format_date(entry.archive_date),
            entry
                .summary_html
                .as_deref()
                .map(|summary| format!("<div class=\"entry-summary\">{summary}</div>"))
                .unwrap_or_default(),
            entry
                .content_html
                .as_deref()
                .map(|content| format!("<div class=\"article-body\">{content}</div>"))
                .unwrap_or_default(),
            encode_double_quoted_attribute(&entry.url),
        );
        write_file(
            &out.join(relative_entry_path(entry)),
            page(&entry.title, &body, "../../", rendered_at).as_bytes(),
            0o644,
        )?;
    }
    Ok(model.entries.len())
}

fn render_date_indexes(model: &SiteModel, out: &Path, rendered_at: DateTime<Utc>) -> Result<usize> {
    let mut indexes = 0;
    for year in &model.archive {
        for month in &year.months {
            for day in &month.days {
                let mut body = format!(
                    "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"../../index.html\">全部日期</a></nav><h1><time datetime=\"{}\">{}</time></h1><p class=\"count\">{} 篇</p></header><ol class=\"articles\">",
                    day.date,
                    format_date(day.date),
                    day.count
                );
                for reference in &day.entry_refs {
                    let entry = model
                        .entry(reference)
                        .expect("archive references must match model entries");
                    body.push_str("<li>");
                    write_entry_summary(&mut body, model, entry, "../");
                    body.push_str("</li>");
                }
                body.push_str("</ol>");
                write_file(
                    &out.join(format!("daily/{}.html", day.date)),
                    page(&format_date(day.date), &body, "../", rendered_at).as_bytes(),
                    0o644,
                )?;
                indexes += 1;
            }
        }
    }
    Ok(indexes)
}

fn render_home(model: &SiteModel, out: &Path, rendered_at: DateTime<Utc>) -> Result<()> {
    let mut index = String::from(
        "<header class=\"masthead\"><div class=\"brand\"><h1>RssOnGithub</h1><p>每天收录可订阅的技术写作</p></div><nav aria-label=\"站点导航\"><ul class=\"feeds\"><li><a href=\"sources/\" aria-label=\"打开来源目录\">来源目录</a></li><li><a href=\"rss.xml\" aria-label=\"订阅全部来源 RSS\">全部 RSS</a></li>",
    );
    index.push_str(
        "<li><a href=\"opml.xml\" download=\"opml.xml\" aria-label=\"下载 OPML 批量导入文件\">OPML 导入</a></li>",
    );
    index.push_str("</ul></nav></header><div class=\"home-layout\"><section aria-labelledby=\"latest-heading\"><h2 id=\"latest-heading\">最新条目</h2><ol class=\"latest\">");

    for reference in &model.latest {
        let entry = model
            .entry(reference)
            .expect("latest references must match model entries");
        index.push_str("<li>");
        write_entry_summary(&mut index, model, entry, "");
        index.push_str("</li>");
    }
    index.push_str("</ol></section><section class=\"archive\" aria-labelledby=\"archive-heading\"><h2 id=\"archive-heading\">归档</h2>");
    render_home_archive(&mut index, &model.archive);
    index.push_str("</section></div>");

    write_file(
        &out.join("index.html"),
        page("每日阅读", &index, "", rendered_at).as_bytes(),
        0o644,
    )?;
    Ok(())
}

fn write_entry_summary(output: &mut String, model: &SiteModel, entry: &SiteModelEntry, base: &str) {
    write_entry_heading(output, model, entry, base);
    if let Some(summary) = &entry.summary_html {
        output.push_str(&format!("<div class=\"excerpt\">{summary}</div>"));
    }
}

fn write_entry_reference(
    output: &mut String,
    model: &SiteModel,
    entry: &SiteModelEntry,
    base: &str,
) {
    write_entry_heading(output, model, entry, base);
}

fn write_entry_heading(output: &mut String, model: &SiteModel, entry: &SiteModelEntry, base: &str) {
    let source = model
        .source(&entry.source_id)
        .expect("site model validates entry sources");
    let _ = write!(
        output,
        "<p class=\"meta\"><span>{}</span><time datetime=\"{}\">{}</time></p><h3><a href=\"{}\">{}</a></h3>",
        encode_text(&source.title),
        entry.archive_date,
        format_date(entry.archive_date),
        encode_double_quoted_attribute(&format!("{base}{}", relative_entry_path(entry))),
        encode_text(&entry.title),
    );
}

fn render_archives(model: &SiteModel, out: &Path, rendered_at: DateTime<Utc>) -> Result<()> {
    let mut index = String::from(
        "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"../index.html\">首页</a></nav><h1>完整归档</h1></header><ol class=\"archive-years\">",
    );
    for year in &model.archive {
        let entry_count = archive_entry_count(&year.months);
        let _ = write!(
            index,
            "<li><section class=\"archive-year\"><h2><a href=\"{}.html\">{}年</a><span>{} 篇</span></h2><ol class=\"archive-months\">",
            year.year, year.year, entry_count
        );
        for month in &year.months {
            write_archive_month_link(&mut index, year.year, month, "");
        }
        index.push_str("</ol></section></li>");
    }
    index.push_str("</ol>");
    write_file(
        &out.join("archive/index.html"),
        page("完整归档", &index, "../", rendered_at).as_bytes(),
        0o644,
    )?;

    for year in &model.archive {
        let mut body = format!(
            "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"../archive/index.html\">完整归档</a></nav><h1>{}年</h1><p class=\"count\">{} 篇</p></header><ol class=\"archive-months\">",
            year.year,
            archive_entry_count(&year.months),
        );
        for month in &year.months {
            write_archive_month_link(&mut body, year.year, month, "");
        }
        body.push_str("</ol>");
        write_file(
            &out.join(format!("archive/{}.html", year.year)),
            page(&format!("{}年归档", year.year), &body, "../", rendered_at).as_bytes(),
            0o644,
        )?;

        for month in &year.months {
            let mut body = format!(
                "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"{}.html\">{}年</a></nav><h1><time datetime=\"{}-{:02}\">{}年{}月</time></h1><p class=\"count\">{} 篇</p></header><ul class=\"archive-days\">",
                year.year,
                year.year,
                year.year,
                month.month,
                year.year,
                month.month,
                archive_entry_count(std::slice::from_ref(month)),
            );
            for day in &month.days {
                let _ = write!(
                    body,
                    "<li><a href=\"../daily/{}.html\"><time datetime=\"{}\">{}</time><span>{} 篇</span></a></li>",
                    day.date,
                    day.date,
                    format_date(day.date),
                    day.count
                );
            }
            body.push_str("</ul>");
            write_file(
                &out.join(format!("archive/{}-{:02}.html", year.year, month.month)),
                page(
                    &format!("{}年{}月归档", year.year, month.month),
                    &body,
                    "../",
                    rendered_at,
                )
                .as_bytes(),
                0o644,
            )?;
        }
    }
    Ok(())
}

fn write_archive_month_link(output: &mut String, year: i32, month: &ArchiveMonth, base: &str) {
    let _ = write!(
        output,
        "<li><a href=\"{base}{}-{:02}.html\"><time datetime=\"{}-{:02}\">{}年{}月</time><span>{} 篇</span></a></li>",
        year,
        month.month,
        year,
        month.month,
        year,
        month.month,
        archive_entry_count(std::slice::from_ref(month)),
    );
}

fn render_home_archive(output: &mut String, archive: &[ArchiveYear]) {
    let latest_months = archive
        .iter()
        .flat_map(|year| year.months.iter().map(move |month| (year.year, month)))
        .take(3);
    output.push_str("<ul class=\"archive-summary\">");
    for (year, month) in latest_months {
        write_archive_month_link(output, year, month, "archive/");
    }
    output.push_str("</ul><p class=\"archive-more\"><a href=\"archive/\">进入完整归档</a></p>");
}

fn archive_entry_count(months: &[ArchiveMonth]) -> usize {
    months
        .iter()
        .flat_map(|month| month.days.iter())
        .map(|day| day.count)
        .sum()
}

fn source_entries<'a>(model: &'a SiteModel, source_id: &str) -> Vec<&'a SiteModelEntry> {
    model
        .entries
        .iter()
        .filter(|entry| entry.source_id == source_id)
        .collect()
}

fn source_archive_months(model: &SiteModel, source_id: &str) -> Vec<(i32, u32)> {
    let months = source_entries(model, source_id)
        .into_iter()
        .map(|entry| {
            (
                (
                    Reverse(entry.archive_date.year()),
                    entry.archive_date.month(),
                ),
                (),
            )
        })
        .collect::<BTreeMap<(Reverse<i32>, u32), ()>>();
    months
        .into_keys()
        .map(|(Reverse(year), month)| (year, month))
        .collect()
}

fn source_month_entry_count(model: &SiteModel, year: i32, month: u32, source_id: &str) -> usize {
    source_entries(model, source_id)
        .iter()
        .filter(|entry| entry.archive_date.year() == year && entry.archive_date.month() == month)
        .count()
}

fn source_month_entries<'a>(
    model: &'a SiteModel,
    year: i32,
    month: u32,
    source_id: &str,
) -> Vec<(NaiveDate, Vec<&'a SiteModelEntry>)> {
    let entries = source_entries(model, source_id)
        .into_iter()
        .filter(|entry| entry.archive_date.year() == year && entry.archive_date.month() == month)
        .fold(
            BTreeMap::<NaiveDate, Vec<&'a SiteModelEntry>>::new(),
            |mut days, entry| {
                days.entry(entry.archive_date).or_default().push(entry);
                days
            },
        );
    entries.into_iter().collect()
}

fn relative_entry_path(entry: &SiteModelEntry) -> String {
    format!("entries/{}/{}.html", entry.source_id, entry.entry_id)
}

fn format_date(day: NaiveDate) -> String {
    format!("{}年{}月{}日", day.year(), day.month(), day.day())
}

fn page(title: &str, content: &str, base: &str, rendered_at: DateTime<Utc>) -> String {
    let title = encode_text(title);
    let rendered_at_attribute = rendered_at_attribute(rendered_at);
    let rendered_at_display = rendered_at_display(rendered_at);
    let site_header = format!(
        "<header class=\"site-header\"><nav class=\"site-links\" aria-label=\"站点链接\"><time class=\"build-time\" datetime=\"{rendered_at_attribute}\">RSS 生成于 {rendered_at_display} Asia/Shanghai</time><a class=\"repo-link\" href=\"{REPOSITORY_URL}\" rel=\"noopener noreferrer\">GitHub 仓库</a></nav></header>"
    );
    format!(
        "<!doctype html>\n<html lang=\"zh-CN\"><head><meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title} | RssOnGithub</title><link rel=\"stylesheet\" href=\"{base}site.css\"></head>\n\
         <body><main>{site_header}{content}</main></body></html>\n"
    )
}

const REPOSITORY_URL: &str = "https://github.com/chutian0610/RssOnGithub";
const SITE_BASE_URL: &str = "https://github.victorchu.info/RssOnGithub/";

fn rendered_at_attribute(rendered_at: DateTime<Utc>) -> String {
    rendered_at
        .with_timezone(&chrono_tz::Asia::Shanghai)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn rendered_at_display(rendered_at: DateTime<Utc>) -> String {
    rendered_at
        .with_timezone(&chrono_tz::Asia::Shanghai)
        .format("%Y年%m月%d日 %H:%M:%S")
        .to_string()
}
