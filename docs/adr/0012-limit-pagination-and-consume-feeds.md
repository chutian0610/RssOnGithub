# Limit HTML pagination and consume existing feeds

## Status

accepted; RSS detail behavior amended by ADR 0013; recent-window placement and retention amended by ADR 0020

## Context

HTML 列表可能无限翻页，而浏览器抓取也会放大站点压力。RSS 或 Atom feed 本身已经提供标题、链接、发布时间和正文，不需要用选择器重复解析列表页。

## Decision

HTML 和 browser 来源的翻页支持 `max_items`、`recent_days` 和页间 `delay_seconds`。未配置日期窗口时，`max_items` 是唯一条目上限；配置 `recent_days` 后，它优先于 `max_items`，窗口内的有效条目全部保留，直到遇到可靠日期早于窗口的文章或达到 `max_pages`。RSS 模式直接读取 feed，不配置选择器或翻页；详情补抓行为由 ADR 0013 修订。

## Consequences

翻页请求更可控，站点提供 feed 时采集更直接、请求更少。日期窗口保证完整覆盖最近 N 天，即使条目数超过 `max_items`；`max_pages` 仍是硬上限。如果列表页先出现超期文章，立即停止，不会为了凑满条目数继续翻页。

日期窗口最初只约束本次列表页翻页，不是文章历史保留策略。该边界已由 ADR 0020 改为来源级保留窗口。
