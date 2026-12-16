# 发布产物

`render` 读取 `site-model.json`，生成完整的 HTML、CSS、RSS 和 OPML。RSS 在调用网页渲染器之前统一生成一次，因此 `plain` 和 `rich` 使用同一套订阅输出和公开路径。契约的整型 `schema_version` 是稳定边界：渲染器拒绝不支持的版本，而不是猜测私有文章历史格式。

## 公开路径

| 路径 | 内容 |
| --- | --- |
| `index.html` | 昨日全部条目；没有昨日数据时展示最近一期条目，并提供归档入口。 |
| `archive/index.html` | 完整归档。 |
| `archive/YYYY.html` | 年度归档。 |
| `daily/YYYY-MM-DD.html` | 日期索引，只包含条目引用。 |
| `sources/index.html` | 来源目录，包括暂无条目的来源。 |
| `sources/<id>.html` | 来源阅读入口，按时间倒序列出该来源条目。 |
| `sources/<id>/archive/YYYY-MM.html` | 来源月度归档。 |
| `entries/<source>/<entry-id>.html` | 条目页，包含元信息、摘要、正文和原文链接。 |
| `feeds/<id>.xml` | 来源 RSS，保留最近 100 篇。 |
| `rss.xml` | 聚合 RSS，保留最近 100 篇。 |
| `opml.xml` | OPML 批量导入文件。 |

`plain` 生成不依赖 JavaScript 的 HTML。`rich` 使用 Astro 预渲染相同公开路径，并添加带哈希文件名的静态资源；JavaScript 只做渐进增强。发布站点固定在项目基础路径 `/RssOnGithub/` 下。

## 渲染契约与稳定 ID

`site-model.json` 是采集和渲染之间的版本化契约，独立于私有文章历史 `state.json`。它包含来源、条目、最新引用和归档索引；`render` 不修改文章历史。

`entry_id` 由 `source_id`、换行和原文链接计算 SHA-256，完整保留为 64 位小写十六进制。它不依赖标题变化，并且区分不同来源中相同原文链接的条目。

发布日期优先取源站标注时间；缺失或暂时无法解析时，新条目按首次发现日期归档。已收录条目遇到日期解析失败时沿用既有发布日期。所有页面按配置时区分组。

## 失败与保留

单个来源、后续列表页或详情页失败时，已抓到的有效条目仍会入库、渲染并发布。缺正文的条目展示标题、日期、摘要和原文链接。全部来源第一页都没有有效条目时，采集失败且命令返回非零退出码；已有线上站点保持不变。
