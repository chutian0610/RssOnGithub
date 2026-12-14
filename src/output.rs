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

use crate::{config::Config, fetch::Article};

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
                }
                Entry::Vacant(entry) => {
                    entry.insert(Record {
                        title: article.title,
                        published: article.published,
                        first_seen: now,
                        summary: article.summary,
                    });
                    added += 1;
                }
            }
        }

        added
    }
}

pub fn render(config: &Config, state: &State, out: &Path) -> Result<()> {
    let mut daily = BTreeMap::<NaiveDate, Vec<(&str, &str, &Record)>>::new();
    let mut index = String::from("<nav aria-label=\"RSS 订阅\"><ul class=\"feeds\">");

    for source in &config.sources {
        let Some(records) = state.sources.get(&source.id) else {
            continue;
        };
        let mut entries: Vec<_> = records.iter().collect();
        entries.sort_by_key(|(url, record)| (std::cmp::Reverse(record.date()), *url));
        let items = entries
            .iter()
            .take(100)
            .map(|(url, record)| {
                ItemBuilder::default()
                    .title(record.title.clone())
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
                            .map(|text| encode_text(text).into_owned()),
                    )
                    .build()
            })
            .collect::<Vec<_>>();
        let channel = ChannelBuilder::default()
            .title(source.title.clone())
            .link(source.url.as_str())
            .description(format!("{} 的文章更新", source.title))
            .items(items)
            .build();
        let feed_path = format!("feeds/{}.xml", source.id);
        write_file(&out.join(&feed_path), channel.to_string().as_bytes(), 0o644)?;
        write!(
            index,
            "<li><a href=\"{feed_path}\">{} RSS</a></li>",
            encode_text(&source.title)
        )?;

        for (url, record) in entries {
            let day = record.date().with_timezone(&config.timezone).date_naive();
            daily
                .entry(day)
                .or_default()
                .push((&source.title, url, record));
        }
    }

    index.push_str("</ul></nav><ul class=\"dates\">");
    for (day, articles) in daily.iter_mut().rev() {
        articles
            .sort_by_key(|(source, url, record)| (std::cmp::Reverse(record.date()), *source, *url));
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
        for (source, url, record) in articles {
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
    )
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

fn write_file(path: &Path, contents: &[u8], mode: u32) -> Result<()> {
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
