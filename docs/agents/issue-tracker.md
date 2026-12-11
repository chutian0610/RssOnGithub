# Issue 跟踪

规格和工单放在 `chutian0610/RssOnGithub` 的 GitHub Issues，使用 `gh` CLI。

- 读取用 `gh issue view`，查询用 `gh issue list`。
- 发布用 `gh issue create`。多行正文通过 `--body-file` 传入。
- 用 `--parent` 或 `--add-sub-issue` 建立父子关系。
- 用 `--blocked-by` 或 `--add-blocked-by` 记录依赖。所有阻塞项关闭后，工单可开始。
- 应用标签前查阅 [标签映射](triage-labels.md)。
- 发布规格或工单前，先确认标题、正文和工单拆分。

**PRs as a request surface: no.**

`wayfinder` 用带 `wayfinder:map` 标签的 Issue 保存路线图，
用子 Issue 保存工单。领取工单时用 `gh issue edit <n> --add-assignee @me`。
