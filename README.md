# RssOnGithub

Rust CLI，把文章列表转换为 Miniflux 可订阅的 RSS 和按天归档的静态阅读页。

## 本地运行

```sh
cargo build --locked --release
./target/release/rssongithub run --config sources.yml --state state.json --out public
```

默认配置抓取 [plantegg 的归档页](https://plantegg.github.io/archives/)。打开 `public/index.html` 可以预览阅读页，每个来源的 RSS 在 `public/feeds/<id>.xml`。

CLI 以原文链接去重。日期优先取源站的发布时间，缺失时使用首次发现时间。阅读页按配置中的时区分组，默认是 `Asia/Shanghai`。RSS 保留每个来源最近 100 篇，阅读页使用已保存的全部条目。一个来源抓取失败时，已有条目仍会参与生成。如果所有来源都失败，CLI 会返回非零退出码。

## 添加动态网页

在 `sources.yml` 的 `sources` 中追加一项，并替换 URL 和 CSS 选择器：

```yaml
- id: example
  title: Example
  url: https://example.com/articles
  mode: browser
  timeout_seconds: 30
  wait_for: '#article-list[data-loaded="true"]'
  selectors:
    item: '#article-list article'
    title: h2
    link: 'h2 a[href]'
    date: time
    summary: .excerpt
```

- `http` 是默认模式，直接读取 HTML。`browser` 需要系统安装 Chrome 或 Chromium，CLI 也接受 `--chrome-path`。
- 浏览器模式会等待至少一个条目出现标题和链接，再提取列表。站点提供明确的加载完成标记时，可以用可选的 `wait_for` 等待该元素。
- `title`、`link` 等选择器以每个 `item` 为范围。`date` 和 `summary` 可以省略。日期优先读取 `datetime` 属性，支持 RFC 3339、RFC 2822 和 `YYYY-MM-DD`。

## GitHub Actions

把工作流放到默认分支后，在 **Actions → Collect articles → Run workflow** 手动运行。工作流会从同一分支最新的有效 artifact 恢复状态，并上传 `rssongithub-state` 和 `rssongithub-site`。状态 artifact 保留 90 天。

要发布订阅地址，先在 **Settings → Pages** 选择 **GitHub Actions**，再手动运行并勾选 **Publish to GitHub Pages**。部署后可以在页面首页复制来源的 RSS 链接，并在 Miniflux 添加订阅。

## 验证

```sh
cargo test --locked
cargo test --locked --test cli -- --ignored
```

第二个命令需要 Chrome 或 Chromium。可以用 `RSSONGITHUB_CHROME_PATH` 指定测试所用的浏览器可执行文件。
