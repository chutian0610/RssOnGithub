# Limit HTML pagination and consume existing feeds

## Status

accepted; RSS detail behavior amended by ADR 0013

## Context

HTML 列表可能无限翻页，而浏览器抓取也会放大站点压力。RSS 或 Atom feed 本身已经提供标题、链接、发布时间和正文，不需要用选择器重复解析列表页。

## Decision

HTML 和 browser 来源的翻页支持 `max_items`、`recent_days` 和页间 `delay_seconds`。没有日期窗口时达到条目上限即停止；配置日期窗口时，继续翻到窗口边界为止，保证最近 N 天完整。判断发生在完整解析一个列表页之后，不会截断单个页面。RSS 模式直接读取 feed，不配置选择器或翻页；详情补抓行为由 ADR 0013 修订。

## Consequences

翻页请求更可控，站点提供 feed 时采集更直接、请求更少。日期窗口可能比 `max_items` 保留更多条目，这是为完整覆盖最近 N 天而明确接受的结果。
