# Hydrate RSS items from detail pages

## Status

accepted

## Context

有些站点提供的 RSS 或 Atom feed 只有摘要，没有 `content:encoded`。纯 feed 采集能减少请求，但阅读页只能显示摘要，不足以替代原文阅读。

## Decision

`rss` 来源可以显式配置 `detail`。采集仍先从 feed 读取标题、链接、日期、摘要和 feed 提供的正文；配置 `detail.content` 后，再访问原文详情页补抓正文。`detail.mode` 默认 HTTP，可显式选择 browser。此前由 feed 摘要生成的正文会被视为可升级内容，后续运行按 `detail.max_per_run` 逐步替换为详情页正文。

## Consequences

RSS 来源获得完整的阅读体验，同时未配置详情的 feed 仍保持单请求采集。正文升级会消耗额外请求，并沿用部分成功规则：详情失败时保留已有摘要，报告标记待补抓或失败。
