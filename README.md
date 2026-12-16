# RssOnGithub

Rust CLI，把文章列表转换为 RSS 和静态阅读页。采集与渲染拆成两个阶段：`collect` 抓取来源、维护文章历史，并输出版本化的[渲染契约](GLOSSARY.md)；`render` 只读取这份契约，生成 RSS 和网页。

线上站点：<https://github.victorchu.info/RssOnGithub/>

## 核心能力

- 支持 `http`、`browser` 和 `rss` 三种采集模式；HTML 列表可翻页，feed 可按详情页补抓正文。
- 文章历史保存在私有 `state.json`；渲染输入是版本化 `site-model.json`，两个阶段可以独立失败、重跑和演进。
- RSS 由 `render` 统一生成，包括聚合 RSS、OPML 和每个来源的 RSS。
- 网页提供 `plain` 与 `rich` 两个渲染器：plain 不依赖 JavaScript，是 CLI 默认值；rich 使用 Astro 预渲染并用 JavaScript 渐进增强，是站点发布默认值。
- 局部来源或页面失败时，已抓到的有效条目仍会入库并发布；全部来源失败时命令返回非零退出码。

## 本地运行

准备 Rust 工具链。使用 `browser` 模式或浏览器集成测试时，还需要 Chrome 或 Chromium。

```sh
cargo build --locked --release

# 抓取来源，维护文章历史，并生成渲染契约
./target/release/rssongithub collect \
  --config sources.yml --state state.json --site-model site-model.json

# 从渲染契约生成发布产物
./target/release/rssongithub render \
  --site-model site-model.json --out public --renderer plain
```

需要 JavaScript 渐进增强时，先安装 rich 渲染器依赖，再把 `--renderer` 改成 `rich`：

```sh
cd renderer/rich
npm ci --ignore-scripts
npm run build
cd ../..
./target/release/rssongithub render --renderer rich
```

本地预览入口是 `public/index.html`。完整的页面路径、RSS/OPML 路径、数量上限和渲染契约规则见[发布产物](docs/outputs.md)。

## 配置来源

`sources.yml` 的顶层包含可选 `timezone`（默认 `Asia/Shanghai`）和必填 `sources`。下面是一个 browser 来源示例：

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

三种模式的完整字段、默认值、校验规则和示例见[采集配置](docs/configuration.md)。

## 渲染器与发布

`plain` 生成不依赖 JavaScript 的 HTML，`rich` 使用 Astro 预渲染同一公开路径。渲染器选择不影响公开 URL；rich 发布时固定使用 `/RssOnGithub` 基础路径。架构决策见 [ADR 0010](docs/adr/0010-publish-rich-renderer-by-default.md) 和 [ADR 0011](docs/adr/0011-publish-rich-site-under-project-base.md)。

## GitHub Actions

`Collect articles` 和 `Render site` 分开运行，渲染成功后通过 `gh-pages` 分支发布。手动渲染可以选择渲染器、采集 run 和是否发布。完整流程、输入、artifact 保留期、发布前置条件与故障边界见 [CI/CD 运维](docs/operations.md)。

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
cargo fmt --all -- --check
cargo test --locked
cargo test --locked --test cli -- --ignored
cargo clippy --locked --all-targets -- -D warnings
```

需要 Chrome 或 Chromium 的集成测试命令，可用 `RSSONGITHUB_CHROME_PATH` 指定浏览器可执行文件。

Rich 渲染器构建：

```sh
cd renderer/rich
npm ci --ignore-scripts
npm run build
```

## 文档地图

| 文档 | 用途 |
| --- | --- |
| [文档地图](docs/index.md) | 按任务查找用户、架构和 Agent 文档。 |
| [采集配置](docs/configuration.md) | 三种来源模式的字段、默认值、约束与示例。 |
| [发布产物](docs/outputs.md) | 公开路径、RSS/OPML、稳定 ID 与日期归档规则。 |
| [CI/CD 运维](docs/operations.md) | 调度、artifact、手动渲染、Pages 发布与检查。 |
| [术语表](GLOSSARY.md) | 领域术语和禁用别名。 |
| [决策记录](docs/adr/) | 已接受的架构决策、状态和影响。 |
