# RssOnGithub

Rust CLI，把文章列表转换为 Miniflux 可订阅的 RSS 和静态阅读页。采集与渲染拆成两个命令：`collect` 维护文章历史并输出版本化 `site-model.json`；`render` 只读取这份渲染契约生成 RSS 和网页。

## 本地运行

```sh
cargo build --locked --release
./target/release/rssongithub collect \
  --config sources.yml --state state.json --site-model site-model.json
./target/release/rssongithub render \
  --site-model site-model.json --out public --renderer plain
```

默认配置抓取 [plantegg 的归档页](https://plantegg.github.io/archives/) 和 [Kris 的博客](https://kriszhang.com/)。打开 `public/index.html` 可以预览阅读页；来源目录在 `public/sources/index.html`，来源阅读入口在 `public/sources/<id>.html`，来源月度归档在 `public/sources/<id>/archive/YYYY-MM.html`，条目页在 `public/entries/<source>/<entry-id>.html`，日期索引在 `public/daily/YYYY-MM-DD.html`，每个来源的 RSS 在 `public/feeds/<id>.xml`。

`entry_id` 是 `source_id`、换行和原文链接的 SHA-256，因此完整保留为 64 位小写十六进制。日期优先取源站的发布时间，缺失时使用首次发现时间。阅读页按配置中的时区分组，默认是 `Asia/Shanghai`。聚合 RSS 在 `public/rss.xml`，保留全站最近 100 篇；OPML 批量导入文件在 `public/opml.xml`。每个来源的 RSS 也保留最近 100 篇，条目页使用已保存的全部条目。来源目录展示全部配置来源，包括暂无条目的来源。每个来源阅读入口只列出该来源的条目，并按时间倒序排列。首页只保留来源目录、聚合 RSS 和 OPML 入口。一个来源抓取失败时，已有条目仍会参与生成。如果所有来源都失败，CLI 会返回非零退出码。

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
- `rss` 直接读取站点已有的 RSS 或 Atom feed。feed 条目的 `content:encoded` 会清理为正文；只有 `description` 时，清理后的描述同时作为摘要和正文。RSS 不配置 `selectors` 或 `pagination`；配置可选的 `detail.content` 后，会按详情页上限补抓原文正文。`detail.mode` 默认对 RSS 使用 `http`，可设为 `browser`。
- 浏览器模式会等待至少一个条目出现标题和链接，再提取列表。站点提供明确的加载完成标记时，可以用可选的 `wait_for` 等待该元素。
- `title`、`link` 等选择器以每个 `item` 为范围。`date` 和 `summary` 可以省略。日期优先读取 `datetime` 属性，支持 RFC 3339、RFC 2822 和 `YYYY-MM-DD`。
- `selectors.date_pattern` 可从混合文字中提取日期。正则需包含一个捕获组，例如 `'(\d{4}-\d{2}-\d{2})$'`。配置了日期但解析失败时保留条目，沿用已记录的发布日期，缺失时按首次发现日期归档。
- `pagination.next` 在整个列表页匹配下一页的链接。`max_pages` 包含首页，默认为 1。后续页抓取失败时，保留此前抓到的条目。
- `pagination.max_items` 和 `recent_days` 控制翻页深度。没有日期窗口时，唯一条目达到上限后停止；配置日期窗口时，即使条目数先超过上限，也会翻到窗口边界为止，保证最近 N 天完整。两者都在完整解析一个列表页后判断，因此最多会多保留当前页的有效条目。`recent_days` 需要配置日期选择器。`delay_seconds` 控制相邻列表页之间的等待，默认 1 秒，可设为 0 关闭。
- 配置了 `detail.content` 才请求详情页，每个来源每轮默认最多补抓 10 篇。优先补抓发布日期较新的条目，已有正文直接复用。`detail.exclude` 可排除正文容器里的导航等元素。RSS 和条目页共用清理后的正文。
- `timeout_seconds` 是单个页面的超时。浏览器模式下，详情页会等待 `detail.content` 出现内容。

## 渲染器

`--renderer plain` 是 CLI 默认值，生成不依赖 JavaScript 的 HTML。`--renderer rich` 使用 Astro 预渲染同一公开路径，再用 JavaScript 渐进增强阅读体验；它需要 Node.js 和 npm，默认从 `renderer/rich` 读取实现。站点发布 workflow 默认选择 `rich`，仍可显式选择 `plain` 用于诊断或回退。

```sh
cd renderer/rich
npm ci --ignore-scripts
npm run build
cd ../..
./target/release/rssongithub render --renderer rich
```

RSS 始终由 `render` 从渲染契约统一生成一次，两个网页渲染器只负责 HTML 和静态资源。

## GitHub Actions

`Collect articles` 每天北京时间 11:17 运行，也可以手动触发。它从同一分支最新的有效 artifact 恢复状态，上传覆盖式的 `rssongithub-state` 和本次独立的 `rssongithub-site-model-<run-id>`，但不会直接部署。

`Render site` 在采集成功后自动运行，下载触发采集 run 的渲染契约并发布默认 `rich`。也可以手动运行：`collection_run_id` 为空时选择 main 最新成功采集；`renderer` 可显式选择 `plain` 或 `rich`；`publish` 控制手动链路是否发布。渲染失败时不会发布，旧站点保持不变。

`Check` 在 push 和 PR 上运行格式化、测试、Clippy、workflow 和 shell 脚本检查，以及 rich 渲染器构建。渲染 job 会先确认 GitHub runner 可用的 Chrome 路径。发布 job 使用可测试的 `scripts/publish-gh-pages.sh`，force push 后校验 Pages source 仍然是 `gh-pages` 分支的 legacy 部署。

采集和渲染的 Actions Summary 分别显示抓取、渲染和失败原因。原始报告分别是 `rssongithub-collection-report-<attempt>` 和 `rssongithub-render-report-<attempt>`；渲染产物 artifact 保留 14 天，文章历史和渲染契约保留 90 天。发布前先在 **Settings → Pages** 选择 **Deploy from a branch** 和 `gh-pages` 分支。

## 运行报告

```sh
./target/release/rssongithub run --report run.json
```

`--report` 可选。把报告写到产物输出之外，并与配置文件、历史状态或渲染契约使用不同的路径。`run` 保留原来的报告形状；`collect` 记录来源、分页、日期异常、正文补抓和契约保存结果；`render` 记录渲染器、契约版本、条目数、页面数量、RSS 数量和错误。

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
