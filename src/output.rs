use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt::Write as _,
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, Utc};
use html_escape::{encode_double_quoted_attribute, encode_text};
use rss::{ChannelBuilder, Guid, ItemBuilder};
use serde::{Deserialize, Serialize};
use tempfile::Builder;

use crate::{
    config::Config,
    extract::{Article, xml_text},
};

#[derive(Default, Deserialize, Serialize)]
pub struct State {
    sources: BTreeMap<String, BTreeMap<String, Record>>,
}

#[derive(Deserialize, Serialize)]
struct Record {
    title: String,
    published: Option<DateTime<Utc>>,
    first_seen: DateTime<Utc>,
    summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<String>,
}

impl Record {
    fn date(&self) -> DateTime<Utc> {
        self.published.unwrap_or(self.first_seen)
    }
}

impl State {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(data) => serde_json::from_slice(&data)
                .with_context(|| format!("parse state {}", path.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("read state {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_file(path, &serde_json::to_vec_pretty(self)?, 0o600)
            .with_context(|| format!("save state {}", path.display()))
    }

    pub fn article_count(&self, source: &str) -> usize {
        self.sources.get(source).map_or(0, BTreeMap::len)
    }

    pub fn has_content(&self, source: &str, url: &str) -> bool {
        self.sources
            .get(source)
            .and_then(|records| records.get(url))
            .is_some_and(|record| record.content.is_some())
    }

    pub fn published_date(&self, source: &str, url: &str) -> Option<DateTime<Utc>> {
        self.sources.get(source)?.get(url)?.published
    }

    pub fn merge(&mut self, source: &str, articles: Vec<Article>, now: DateTime<Utc>) -> usize {
        let records = self.sources.entry(source.to_owned()).or_default();
        let mut added = 0;

        for article in articles {
            match records.entry(article.url) {
                Entry::Occupied(mut entry) => {
                    let record = entry.get_mut();
                    record.title = article.title;
                    record.published = article.published.or(record.published);
                    record.summary = article.summary.or(record.summary.take());
                    record.content = article.content.or(record.content.take());
                }
                Entry::Vacant(entry) => {
                    entry.insert(Record {
                        title: article.title,
                        published: article.published,
                        first_seen: now,
                        summary: article.summary,
                        content: article.content,
                    });
                    added += 1;
                }
            }
        }

        added
    }
}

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
        let Some(records) = state.sources.get(&source.id) else {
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

pub(crate) fn write_file(path: &Path, contents: &[u8], mode: u32) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut builder = Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (&mut builder, mode);
    let mut file = builder.tempfile_in(parent)?;
    file.write_all(contents)?;
    file.persist(path)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}
