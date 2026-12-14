use std::{collections::BTreeMap, fmt::Write as _, path::Path};

use anyhow::Result;
use chrono::NaiveDate;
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

pub fn render(config: &Config, state: &State, out: &Path) -> Result<GeneratedSite> {
    let mut daily = BTreeMap::<NaiveDate, Vec<(&str, &str, &Record, Option<&str>)>>::new();
    let mut index = String::from("<nav aria-label=\"RSS 订阅\"><ul class=\"feeds\">");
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
        write!(
            index,
            "<li><a href=\"{feed_path}\">{} RSS</a></li>",
            encode_text(&source.title)
        )?;

        for (url, record) in entries {
            let day = record.date().with_timezone(&config.timezone).date_naive();
            daily.entry(day).or_default().push((
                &source.title,
                url,
                record,
                record.content.as_deref().filter(|_| include_content),
            ));
        }
    }

    index.push_str("</ul></nav><ul class=\"dates\">");
    for (day, articles) in daily.iter_mut().rev() {
        articles.sort_by_key(|(source, url, record, _)| {
            (std::cmp::Reverse(record.date()), *source, *url)
        });
        let path = format!("daily/{day}.html");
        write!(
            index,
            "<li><a href=\"{path}\"><time datetime=\"{day}\">{day}</time></a><span>{} 篇</span></li>",
            articles.len()
        )?;

        let mut body = format!(
            "<nav><a href=\"../index.html\">全部日期</a></nav><p class=\"count\">{} 篇</p><ul class=\"articles\">",
            articles.len()
        );
        for (source, url, record, content) in articles {
            write!(
                body,
                "<li><p class=\"source\">{}</p><h2><a href=\"{}\">{}</a></h2>",
                encode_text(source),
                encode_double_quoted_attribute(url),
                encode_text(&record.title)
            )?;
            if let Some(summary) = &record.summary {
                write!(body, "<p>{}</p>", encode_text(summary))?;
            }
            if let Some(content) = content {
                write!(
                    body,
                    "<details><summary>展开正文</summary><div class=\"article-body\">{content}</div></details>"
                )?;
            }
            body.push_str("</li>");
        }
        body.push_str("</ul>");
        write_file(
            &out.join(path),
            page(&day.to_string(), &body, "../").as_bytes(),
            0o644,
        )?;
    }
    index.push_str("</ul>");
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

fn page(title: &str, content: &str, base: &str) -> String {
    let title = encode_text(title);
    format!(
        "<!doctype html>\n<html lang=\"zh-CN\"><head><meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title} | RssOnGithub</title><link rel=\"stylesheet\" href=\"{base}site.css\"></head>\n\
         <body><main><h1>{title}</h1>{content}</main></body></html>\n"
    )
}
