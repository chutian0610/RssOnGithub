# RssOnGithub

Rust CLI，把文章列表转换为 Miniflux 可订阅的 RSS 和按天归档的静态阅读页。

## 本地运行

```sh
cargo build --locked --release
./target/release/rssongithub run --config sources.yml --state state.json --out public
```

默认配置抓取 [plantegg 的归档页](https://plantegg.github.io/archives/) 和 [Kris 的博客](https://kriszhang.com/)。打开 `public/index.html` 可以预览阅读页，每个来源的 RSS 在 `public/feeds/<id>.xml`。

CLI 以原文链接去重。日期优先取源站的发布时间，缺失时使用首次发现时间。阅读页按配置中的时区分组，默认是 `Asia/Shanghai`。RSS 保留每个来源最近 100 篇，阅读页使用已保存的全部条目。一个来源抓取失败时，已有条目仍会参与生成。如果所有来源都失败，CLI 会返回非零退出码。

## 配置来源

在 `sources.yml` 的 `sources` 中追加一项，并替换 URL 和 CSS 选择器：

```yaml
- id: example
  title: Example
  url: https://example.com/articles
  mode: browser
  timeout_seconds: 30
  wait_for: '#article-list[data-loaded="true"]'
  pagination:
    next: 'a[rel="next"][href]'
    max_pages: 2
  detail:
    content: 'main .post-body'
    max_per_run: 10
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
- `selectors.date_pattern` 可从混合文字中提取日期。正则需包含一个捕获组，例如 `'(\d{4}-\d{2}-\d{2})$'`。配置了日期但解析失败时保留条目，沿用已记录的发布日期，缺失时按首次发现日期归档。
- `pagination.next` 在整个列表页匹配下一页的链接。`max_pages` 包含首页，默认为 1。后续页抓取失败时，保留此前抓到的条目。
- 配置了 `detail.content` 才请求详情页，每个来源每轮默认最多补抓 10 篇。优先补抓发布日期较新的条目，已有正文直接复用。`detail.exclude` 可排除正文容器里的导航等元素。RSS 和网页共用清理后的正文，网页上可按需展开。
- `timeout_seconds` 是单个页面的超时。浏览器模式下，详情页会等待 `detail.content` 出现内容。

## GitHub Actions

把工作流放到默认分支后，每天北京时间 08:30 自动抓取并发布一次；也可以在 **Actions → Collect articles → Run workflow** 手动运行。工作流会从同一分支最新的有效 artifact 恢复状态，并上传 `rssongithub-state` 和 `rssongithub-site`。状态 artifact 保留 90 天，定时抓取可以在长期不手动运行的情况下保持历史不过期。

每次运行会在 Actions Summary 显示结果和各来源的条目数、耗时及失败原因。原始 JSON 归档在 `rssongithub-run-report-<attempt>`，保留 90 天。抓取或生成失败时也会尝试上传报告。

要发布订阅地址，先在 **Settings → Pages** 选择 **GitHub Actions**，再手动运行并勾选 **Publish to GitHub Pages**。部署后可以在页面首页复制来源的 RSS 链接，并在 Miniflux 添加订阅。

## 运行报告

```sh
./target/release/rssongithub run --report run.json
```

`--report` 可选。把报告写到站点输出目录之外，并与配置文件、历史状态文件使用不同的路径。报告记录每个来源访问的列表页数、翻页失败、日期异常、待补抓和失败的正文数，以及有效条目数、新增数、耗时和产物统计。只有第一页抓取失败的来源会计入保留历史列。

| 结果 | 退出码 | Actions 行为 |
| --- | ---: | --- |
| `success` | 0 | 保存产物。新增为 0 仍是一次正常抓取。 |
| `partial_success` | 0 | 保存产物。已获得的有效条目照常入库，缺正文的条目仍展示摘要。 |
| `failed` | 1 | 停止发布，保留诊断报告。 |

## 验证

```sh
cargo test --locked
cargo test --locked --test cli -- --ignored
```

第二个命令需要 Chrome 或 Chromium。可以用 `RSSONGITHUB_CHROME_PATH` 指定测试所用的浏览器可执行文件。
