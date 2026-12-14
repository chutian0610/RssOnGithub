use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Command, Output},
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

use rss::Channel;
use tempfile::tempdir;

const ARTICLE: &str = r#"<article><a href="/story#section">Rust &amp; RSS</a><time datetime="2025-02-03T01:00:00+08:00"></time></article>"#;
const FUTURE_ARTICLE: &str = r#"<article><a href="/about">About</a><time datetime="2117-06-07T01:00:00+08:00"></time></article>"#;
const BROWSER_PAGE: &str = r#"<!doctype html><main><article><a>Loading</a></article></main>
<script>
setTimeout(async () => {
  const response = await fetch('/items');
  document.querySelector('main').innerHTML = await response.text();
}, 400);
</script>"#;

#[test]
fn keeps_previous_entries_when_one_source_fails() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure(temp.path(), &server, ("articles", "http"));
    let initial = run(temp.path(), None);
    expect_success(&initial);
    let original = std::fs::read(temp.path().join("state.json")).unwrap();
    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 1);
    assert_eq!(feed.items()[0].title(), Some("Rust & RSS"));
    assert_eq!(
        feed.items()[0].guid().unwrap().value(),
        format!("{}/story", server.url)
    );

    configure(temp.path(), &server, ("unavailable", "http"));
    let next = run(temp.path(), None);
    expect_success(&next);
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
#[ignore = "requires Chrome or Chromium"]
fn captures_articles_inserted_by_javascript() {
    let server = Server::start();
    let temp = tempdir().unwrap();
    configure(temp.path(), &server, ("browser", "browser"));
    let chrome = std::env::var_os("RSSONGITHUB_CHROME_PATH");
    let output = run(temp.path(), chrome.as_deref().map(Path::new));
    expect_success(&output);
    let feed = read_feed(temp.path());
    assert_eq!(feed.items().len(), 1);
    assert_eq!(feed.items()[0].title(), Some("Rust & RSS"));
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

fn run(path: &Path, chrome: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rssongithub"));
    command.current_dir(path).arg("run");
    if let Some(chrome) = chrome {
        command.arg("--chrome-path").arg(chrome);
    }
    command.output().unwrap()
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
        Some("/browser") => ("200 OK", BROWSER_PAGE.to_owned()),
        _ => ("503 Service Unavailable", String::new()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
