# 采集配置

`sources.yml` 顶层字段：

| 字段 | 必填 | 默认值 | 说明 |
| --- | :-: | --- | --- |
| `timezone` | 否 | `Asia/Shanghai` | 分组网页使用的 IANA 时区。 |
| `sources` | 是 | 无 | 来源列表，不能为空；`id` 必须唯一。 |

## 来源公共字段

| 字段 | 必填 | 默认值 | 说明 |
| --- | :-: | --- | --- |
| `id` | 是 | 无 | 来源标识。只能使用小写 ASCII 字母、数字和连字符。 |
| `title` | 是 | 无 | 来源展示标题。 |
| `url` | 是 | 无 | 列表页或 feed 的 HTTP(S) URL。 |
| `mode` | 否 | `http` | 可选 `http`、`browser`、`rss`。 |
| `timeout_seconds` | 否 | `30` | 单个页面、feed 请求或 browser 启动尝试的超时秒数，必须大于 0。 |
| `recent_days` | 否 | 无 | 来源保留窗口，同时限制抓取并删除文章历史中的过时条目。 |
| `wait_for` | 否 | 无 | browser 模式的加载完成元素。 |
| `selectors` | 视模式而定 | 无 | `http` 与 `browser` 必填；`rss` 禁止配置。 |
| `pagination` | 否 | 无 | 只适用于 HTML 和 browser 列表；`rss` 禁止配置。 |
| `detail` | 否 | 无 | 显式开启详情页正文补抓。 |

CLI 的 `--chrome-path` 指定 browser 模式使用的 Chrome 或 Chromium 可执行文件。

## `http`

`http` 直接读取服务端返回的 HTML，适合静态站点。它必须提供 `selectors`，可按需配置 `pagination` 和 `detail`。

```yaml
- id: example-http
  title: Example
  url: https://example.com/articles
  mode: http
  timeout_seconds: 30
  pagination:
    next: 'a[rel="next"][href]'
    max_pages: 2
    max_items: 20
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

## `browser`

`browser` 使用 Chrome 或 Chromium 抓取依赖 JavaScript 的列表页。CLI 会先等待至少一个条目出现标题和链接；源站有明确加载标记时，可额外配置 `wait_for`。

Browser 会话启动最多尝试 3 次，每次启动使用 `timeout_seconds`；页面打开和渲染仍按 `timeout_seconds` 独立计时。启动重试只处理 Chromium 进程启动失败，不会重复提交已打开的页面请求。

```yaml
- id: example-browser
  title: Example
  url: https://example.com/articles
  mode: browser
  timeout_seconds: 45
  recent_days: 30
  wait_for: '#article-list[data-loaded="true"]'
  pagination:
    next: 'a[rel="next"][href]'
    max_pages: 2
    delay_seconds: 2
  detail:
    content: 'main .post-body'
    mode: browser
    max_per_run: 3
  selectors:
    item: '#article-list article'
    title: h2
    link: 'h2 a[href]'
    date: time
```

## `rss`

`rss` 直接读取 RSS 或 Atom feed。Feed 提供的 `content:encoded` 清理后作为正文；只有 `description` 时，清理后的描述同时作为摘要和正文。RSS 来源不配置 `selectors` 或 `pagination`。

```yaml
- id: example-rss
  title: Example
  url: https://example.com/feed.xml
  mode: rss
  timeout_seconds: 30
  detail:
    content: '.post-body'
    mode: http
    max_per_run: 10
```

配置 `detail.content` 后，采集器继续从 feed 读取标题、链接、日期、摘要和 feed 正文，再访问详情页升级正文。`detail.mode` 默认 `http`，可设为 `browser`。

RSS 和 Atom 也支持 `recent_days`。采集器会扫描整个 feed 并移除可靠发布日期早于窗口的条目；缺少或无法解析日期的条目保留，并按首次发现日期参与保留判断。

## 选择器

`selectors` 只在 `http` 和 `browser` 模式使用：

| 字段 | 必填 | 说明 |
| --- | :-: | --- |
| `item` | 是 | 在列表页选择一个条目容器。 |
| `title` | 是 | 在条目容器内选择标题。 |
| `link` | 是 | 在条目容器内选择原文链接。 |
| `date` | 否 | 在条目容器内选择日期。 |
| `date_pattern` | 否 | 从混合文字中提取日期的正则。 |
| `summary` | 否 | 在条目容器内选择摘要。 |

日期优先读取 `datetime` 属性，支持 RFC 3339、RFC 2822、`YYYY-MM-DD` 和英文月份格式（如 `January 3, 2025`、`Jan 3rd, 2025`）。`date_pattern` 必须且只能包含一个捕获组，例如 `'(\d{4}-\d{2}-\d{2})$'`；它依赖 `date` 选择器。配置了日期但解析失败时保留条目：已收录条目沿用此前保存的发布日期，新条目按首次发现日期归档。

## 翻页

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `next` | 必填 | 在整个列表页选择下一页链接。 |
| `max_pages` | `1` | 最多访问的列表页数，包含首页。 |
| `max_items` | 无 | 未配置日期窗口时的唯一条目上限。 |
| `delay_seconds` | `1` | 相邻列表页之间的等待秒数，可设为 0。 |

来源级 `recent_days` 是抓取窗口和文章历史保留窗口。HTML 和 browser 列表按顺序解析，遇到可靠日期早于窗口的文章立即停止；RSS 扫描整个 feed 并只过滤过时条目。窗口内有效条目全部保留，即使数量超过 `max_items`。例如窗口内有 35 篇、`max_items: 20` 时，只要 `max_pages` 允许读到这 35 篇，就保留 35 篇。未配置窗口时，`max_items` 是唯一条目上限。`max_pages` 仍是硬上限，后续页失败时保留此前抓到的条目。

同一轮中重复出现的原文链接只保留一次。日期异常条目不会触发 HTML/browser 窗口停止；已收录条目沿用历史日期，新条目按首次发现日期归档。每轮合并后，可靠日期早于 `recent_days` 的历史条目会被删除；缺失日期的记录按首次发现日期判断。下次渲染契约和站点都不会再包含这些过期条目。

## 正文补抓

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `content` | 必填 | 选择详情页正文容器。 |
| `mode` | `http` | 详情页抓取模式，可选 `http` 或 `browser`。 |
| `exclude` | 空 | 从正文容器中移除导航等元素。 |
| `max_per_run` | `10` | 每轮最多补抓的条目数，必须大于 0。 |

正文补抓按发布日期从新到旧处理；已有正文的条目直接复用。browser 详情页等待 `detail.content` 出现内容。补抓失败不会丢掉已有条目：正文缺失的条目继续展示摘要，并进入待补抓状态。
