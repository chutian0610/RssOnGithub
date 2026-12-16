# CI/CD 运维

GitHub Actions 分为采集、渲染/发布和检查三条链路。采集与渲染分开运行，渲染失败不会替换旧站点。

## 采集

`Collect articles` 每天北京时间 11:17 运行，也可手动触发。它：

1. 从同一分支最新未过期的 `rssongithub-state` 恢复文章历史。
2. 构建并执行 `rssongithub collect`。
3. 覆盖保存 `rssongithub-state`，保存 90 天。
4. 为本次 run 保存独立的 `rssongithub-site-model-<run-id>`，保存 90 天。

采集不直接部署。它把来源结果、新增/保留/过期删除条目、日期异常、正文状态和失败原因写入 Actions Summary；原始报告是 `rssongithub-collection-report-<attempt>`。

### 文章历史合并

`state.json` 按**来源**保存**条目**，同一来源中的原文链接是合并键。采集成功后：

- 新链接会插入新记录，并记录本轮**首次发现日期**。
- 已有链接会更新本次抓到的标题；本次有可靠**发布日期**时更新日期，否则沿用旧日期。
- 本次有**摘要**时替换旧摘要，本次没有时不保留旧摘要。
- 本次有**正文**时替换旧正文，本次没有时保留旧正文；正文抓取状态只能从未抓升级为已抓。
- 合并本身不删除记录；后续保留清理按来源 `recent_days` 删除过时记录。

合并本身只新增和更新记录。合并后，配置了 `recent_days` 的来源会执行保留清理：可靠日期早于窗口的记录删除，缺失日期的记录按**首次发现日期**判断。清理独立于本次抓取是否成功，因此来源暂时抓不到时，过期历史仍会按配置移除。

报告中 `expired_articles` 是本次从文章历史删除的记录数；`retained_articles` 只在来源整体失败时表示清理后保留的旧条目数，采集成功来源固定为 0，不代表该来源没有历史。至少一个来源成功后，清理和合并结果会保存到 `state.json` 并构建渲染契约。

## 渲染与发布

`Render site` 在 main 采集成功后自动运行，也可手动触发。

- 自动链路使用触发本次渲染的采集 run 的契约，默认 `rich` 并发布。
- 手动 `collection_run_id` 留空时，选择 main 最新成功采集；填写时必须是采集 run ID。
- 手动 `renderer` 可选 `plain` 或 `rich`；`plain` 可用于诊断和回退。
- 手动链路的 `publish` 控制是否发布。渲染失败或选择不发布时不会替换线上站点。

渲染 job 下载并校验契约和 `collection_run_id`，构建 CLI，生成 `rssongithub-site-<run-id>`，保留 14 天。Actions Summary 显示渲染器、契约版本、条目数、页面和 RSS 数量；原始报告是 `rssongithub-render-report-<attempt>`，保留 90 天。

发布 job 把渲染产物复制进孤儿提交，添加 `CNAME` 和 `.nojekyll`，force push 到 `gh-pages`，然后校验 Pages source 是 `gh-pages` 分支的 legacy 部署。

## Pages 前置条件

首次部署前在 **Settings → Pages** 配置：

1. **Source**: **Deploy from a branch**。
2. **Branch**: `gh-pages`。
3. **Folder**: `/ (root)`。

站点域名由根目录 `CNAME` 决定，发布基础路径是 `/RssOnGithub/`。

## Check

`Check` 在 push 和 PR 上运行：

- `shellcheck` 和 `actionlint`。
- `cargo fmt --all -- --check`。
- `cargo test --locked -- --include-ignored`，包含浏览器集成测试。
- `cargo clippy --locked --all-targets -- -D warnings`。
- Rich 渲染器的 `npm ci --ignore-scripts` 和 `npm run build`。

CI 中的 Chrome 路径是 `/usr/bin/google-chrome`，并在测试前确认可执行。
