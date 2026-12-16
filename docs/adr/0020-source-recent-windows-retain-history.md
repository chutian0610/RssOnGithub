# Use source recent windows for fetching and retention

## Status

accepted; amends ADR 0012

## Context

分页日期窗口原本嵌套在 HTML/browser 配置里，只影响本次翻页；文章历史没有过期清理，RSS 也没有日期窗口。这会让 `state.json` 持续增长，并让已淘汰的老条目继续出现在渲染结果中。

## Decision

`recent_days` 移到来源级，对 `http`、`browser` 和 `rss` 来源统一生效。窗口内条目仍优先于 `max_items` 全量保留；HTML/browser 列表遇到可靠旧日期停止翻页，RSS 扫描完整 feed 后过滤旧日期。每轮合并后，可靠日期早于窗口的文章历史记录会被删除；缺失或异常日期使用首次发现日期参与判断。

## Consequences

文章历史和渲染契约按配置保留窗口收敛，旧站点条目在下一次采集后消失。RSS 可以继续按 ADR 0013 配置详情页正文补抓。HTML/browser 使用窗口时仍必须提供日期选择器；没有可靠发布日期的条目只能按首次发现日期估算过期时间。
