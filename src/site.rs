use std::{collections::BTreeMap, fmt::Write as _, path::Path};

use anyhow::Result;
use chrono::{Datelike, NaiveDate};
use html_escape::{encode_double_quoted_attribute, encode_text};
use rss::{ChannelBuilder, Guid, ItemBuilder};
use serde::Serialize;

use crate::{
    config::Config,
    extract::xml_text,
    file::write_file,
    state::{Record, State},
};

#[derive(Serialize)]
pub struct GeneratedSite {
    pub feeds: usize,
    pub daily_pages: usize,
}

struct DailyArticle<'a> {
    source: &'a str,
    url: &'a str,
    record: &'a Record,
    content: Option<&'a str>,
}

pub fn render(config: &Config, state: &State, out: &Path) -> Result<GeneratedSite> {
    let mut daily = BTreeMap::<NaiveDate, Vec<DailyArticle>>::new();
    let mut feeds = 0;

    for source in &config.sources {
        let Some(records) = state.records(&source.id) else {
            continue;
        };
        let mut entries: Vec<_> = records.iter().collect();
        entries.sort_by_key(|(url, record)| (std::cmp::Reverse(record.date()), *url));
        let include_content = source.detail.is_some();
        let items = entries
            .iter()
            .take(100)
            .map(|(url, record)| {
                ItemBuilder::default()
                    .title(xml_text(&record.title))
                    .link((*url).clone())
                    .guid(Guid {
                        value: (*url).clone(),
                        permalink: true,
                    })
                    .pub_date(record.date().to_rfc2822())
                    .description(
                        record
                            .summary
                            .as_deref()
                            .map(|text| encode_text(&xml_text(text)).into_owned()),
                    )
                    .content(
                        record
                            .content
                            .as_deref()
                            .filter(|_| include_content)
                            .map(xml_text),
                    )
                    .build()
            })
            .collect::<Vec<_>>();
        let channel = ChannelBuilder::default()
            .title(xml_text(&source.title))
            .link(source.url.as_str())
            .description(format!("{} 的文章更新", xml_text(&source.title)))
            .items(items)
            .build();
        let feed_path = format!("feeds/{}.xml", source.id);
        write_file(&out.join(&feed_path), channel.to_string().as_bytes(), 0o644)?;
        feeds += 1;
        for (url, record) in entries {
            let day = record.date().with_timezone(&config.timezone).date_naive();
            daily.entry(day).or_default().push(DailyArticle {
                source: &source.title,
                url,
                record,
                content: record.content.as_deref().filter(|_| include_content),
            });
        }
    }

    let mut latest = daily
        .iter()
        .flat_map(|(day, articles)| articles.iter().map(move |article| (*day, article)))
        .collect::<Vec<_>>();
    latest.sort_by_key(|(_day, article)| {
        (
            std::cmp::Reverse(article.record.date()),
            article.source,
            article.url,
        )
    });
    latest.truncate(10);

    let mut archive = BTreeMap::<i32, BTreeMap<u32, Vec<(NaiveDate, usize)>>>::new();
    for (day, articles) in &daily {
        archive
            .entry(day.year())
            .or_default()
            .entry(day.month())
            .or_default()
            .push((*day, articles.len()));
    }

    let mut index = String::from(
        "<header class=\"masthead\"><div class=\"brand\"><h1>RssOnGithub</h1><p>每天收录可订阅的技术写作</p></div><nav aria-label=\"RSS 订阅\"><ul class=\"feeds\">",
    );
    for source in &config.sources {
        let feed_path = format!("feeds/{}.xml", source.id);
        let source_text = encode_text(&source.title);
        let source_attribute = encode_double_quoted_attribute(&source.title);
        write!(
            index,
            "<li><a href=\"{feed_path}\" aria-label=\"订阅 {source_attribute} RSS\">{source_text} RSS</a></li>"
        )?;
    }
    index.push_str("</ul></nav></header><div class=\"home-layout\"><section aria-labelledby=\"latest-heading\"><h2 id=\"latest-heading\">最新条目</h2><ol class=\"latest\">");
    for (day, article) in latest {
        let DailyArticle {
            source,
            url,
            record,
            content: _,
        } = article;
        write!(
            index,
            "<li><p class=\"meta\"><span class=\"source\">{}</span><time datetime=\"{day}\">{}</time></p><h3><a href=\"{}\">{}</a></h3>",
            encode_text(source),
            format_date(day),
            encode_double_quoted_attribute(url),
            encode_text(&record.title)
        )?;
        if let Some(summary) = &record.summary {
            write!(index, "<p class=\"excerpt\">{}</p>", encode_text(summary))?;
        }
        index.push_str("</li>");
    }
    index.push_str("</ol></section><section class=\"archive\" aria-labelledby=\"archive-heading\"><h2 id=\"archive-heading\">归档</h2>");

    let newest_year = archive.keys().next_back().copied();
    for (year, months) in archive.iter().rev() {
        let article_count = months
            .values()
            .map(|days| days.iter().map(|(_, count)| count).sum::<usize>())
            .sum::<usize>();
        let open = newest_year == Some(*year);
        let open_attribute = if open { " open" } else { "" };
        write!(
            index,
            "<details class=\"archive-year\"{open_attribute}><summary><span>{}年</span><span>{} 篇</span></summary><div class=\"archive-months\">",
            year, article_count
        )?;
        for (month, days) in months.iter().rev() {
            write!(index, "<h3>{}月</h3><ul class=\"archive-days\">", month)?;
            for (day, count) in days {
                write!(
                    index,
                    "<li><a href=\"daily/{day}.html\"><time datetime=\"{day}\">{}</time><span>{} 篇</span></a></li>",
                    format_month_day(*day),
                    count
                )?;
            }
            index.push_str("</ul>");
        }
        index.push_str("</div></details>");
    }
    index.push_str("</section></div>");

    for (day, articles) in daily.iter_mut().rev() {
        articles.sort_by_key(|article| {
            (
                std::cmp::Reverse(article.record.date()),
                article.source,
                article.url,
            )
        });
        let path = format!("daily/{day}.html");
        let mut body = format!(
            "<header class=\"page-head\"><nav aria-label=\"页面导航\"><a href=\"../index.html\">全部日期</a></nav><h1><time datetime=\"{day}\">{}</time></h1><p class=\"count\">{} 篇</p></header><ol class=\"articles\">",
            format_date(*day),
            articles.len()
        );
        for article in articles {
            let DailyArticle {
                source,
                url,
                record,
                content,
            } = article;
            write!(
                body,
                "<li><p class=\"meta\"><span class=\"source\">{}</span><time datetime=\"{day}\">{}</time></p><h2><a href=\"{}\">{}</a></h2>",
                encode_text(source),
                format_date(*day),
                encode_double_quoted_attribute(url),
                encode_text(&record.title)
            )?;
            if let Some(summary) = &record.summary {
                write!(body, "<p>{}</p>", encode_text(summary))?;
            }
            if let Some(content) = content {
                write!(
                    body,
                    "<details><summary>阅读正文</summary><div class=\"article-body\">{content}</div></details>"
                )?;
            }
            body.push_str("</li>");
        }
        body.push_str("</ol>");
        write_file(
            &out.join(path),
            page(&day.to_string(), &body, "../").as_bytes(),
            0o644,
        )?;
    }
    write_file(&out.join("site.css"), include_bytes!("site.css"), 0o644)?;
    write_file(
        &out.join("index.html"),
        page("每日阅读", &index, "").as_bytes(),
        0o644,
    )?;
    Ok(GeneratedSite {
        feeds,
        daily_pages: daily.len(),
    })
}

fn format_date(day: NaiveDate) -> String {
    format!("{}年{}月{}日", day.year(), day.month(), day.day())
}

fn format_month_day(day: NaiveDate) -> String {
    format!("{}月{}日", day.month(), day.day())
}

fn page(title: &str, content: &str, base: &str) -> String {
    let title = encode_text(title);
    format!(
        "<!doctype html>\n<html lang=\"zh-CN\"><head><meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title} | RssOnGithub</title><link rel=\"stylesheet\" href=\"{base}site.css\"></head>\n\
         <body><main>{content}</main></body></html>\n"
    )
}
