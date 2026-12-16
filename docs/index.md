# 文档地图

这里按任务组织文档。历史规格保留在 `docs/superpowers/specs/`，用于追溯当次设计背景；新实现应优先核对 ADR 和当前 CLI 行为。

## 使用项目

| 文档 | 内容 |
| --- | --- |
| [README](../README.md) | 项目概述、快速启动和验证入口。 |
| [采集配置](configuration.md) | `sources.yml` 的模式、字段、默认值和校验约束。 |
| [发布产物](outputs.md) | 页面、RSS、OPML 的公开路径与渲染契约约定。 |
| [CI/CD 运维](operations.md) | Actions 调度、artifact、Pages 发布和手动回退。 |
| [术语表](../GLOSSARY.md) | 来源、条目、采集、渲染契约等核心术语。 |

## 设计与变更

| 文档 | 内容 |
| --- | --- |
| [决策记录](adr/) | 采集/渲染边界、渲染契约、页面布局、RSS 与发布策略。 |
| [历史规格](superpowers/specs/) | 阅读体验改版、交互统一和 RSS 详情补抓的设计记录。 |
| [设计稿](superpowers/mockups/) | rich 阅读页改版的 HTML/CSS 原型。 |

## Agent 工作约定

| 文档 | 内容 |
| --- | --- |
| [领域文档约定](agents/domain.md) | 探索代码前读取术语表和相关 ADR。 |
| [Issue 跟踪](agents/issue-tracker.md) | GitHub Issues、父子工单、阻塞关系和确认规则。 |
| [分诊标签](agents/triage-labels.md) | 分诊和可执行工单使用的标签映射。 |
