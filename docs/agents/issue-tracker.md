# Issue tracker: GitHub

本仓库的 issue 与规格都存放在 GitHub Issues，统一通过 `gh` CLI 操作。仓库：`bear-god/home_storage`（公开）。

## 约定

- **创建 issue**：`gh issue create --title "..." --body "..."`；多行正文用 heredoc。
- **读取 issue**：`gh issue view <number> --json number,title,body,labels,comments`。
- **列出 issue**：`gh issue list --state open --json number,title,body,labels,comments --jq '[.[] | {number, title, body, labels: [.labels[].name], comments: [.comments[].body]}]'`，配合 `--label` / `--state` 过滤。
- **设为子 issue**：`gh issue create --parent <parent> ...`，或事后 `gh issue edit <parent> --add-sub-issue <child>`（gh 2.94+）。旧版本用 `gh api --method POST repos/bear-god/home_storage/issues/<parent>/sub_issues -F sub_issue_id=<child-db-id>`（数据库 id，见下）。不支持子 issue 时，在子 issue 正文顶部写 `Part of #<parent>`。
- **阻塞关系**：用 GitHub 原生 issue 依赖。`gh issue create --blocked-by <n>,<n> ...` 或 `gh issue edit <child> --add-blocked-by <blocker>`（gh 2.94+）。旧版本：`gh api --method POST repos/bear-god/home_storage/issues/<child>/dependencies/blocked_by -F issue_id=<blocker-db-id>`，`<blocker-db-id>` 是阻塞方的数字数据库 id（`gh api repos/bear-god/home_storage/issues/<n> --jq .id`，不是 `#number`，也不是 `node_id`）。不可用时退化为正文顶部 `Blocked by: #<n>, #<n>`。所有阻塞项关闭后，该 ticket 才算可开始。
- **统计未关闭阻塞项**：`gh api repos/bear-god/home_storage/issues/<n> --jq .issue_dependencies_summary.blocked_by`（0 表示可开工）。`gh issue view <n> --json blockedBy` 也会列出已关闭的，需过滤：`--jq '[.blockedBy.nodes[] | select(.state == "OPEN")] | length'`。
- **评论**：`gh issue comment <number> --body "..."`。
- **加/删标签**：`gh issue edit <number> --add-label "..."` / `--remove-label "..."`。
- **关闭**：先 `gh issue comment <number> --body "..."` 说明原因，再 `gh issue close <number>`。对已关闭的 issue 执行 `gh issue close --comment` 会丢弃评论但仍以 0 退出。

仓库由 `git remote -v` 推断；在克隆目录内 `gh` 会自动推断。

只向自己的仓库提 issue。在 fork 中 `gh` 可能默认指向上游父仓库，因此每次会话第一次 `gh issue create` 前，用 `gh repo view --json nameWithOwner` 确认目标，不是自己的仓库就先和用户确认。

## Pull requests 作为 triage 入口

**PRs as a request surface: no。**（若本仓库把外部 PR 当作功能请求，改成 `yes`；`/triage` 会读取这个开关。）

设为 `yes` 时，PR 与 issue 走同一套标签和状态，命令换成 `gh pr` 版本：

- 读取 PR：`gh pr view <number>`，再 `gh pr view <number> --comments`（非 TTY 下 `--comments` 只打印评论，不含正文），diff 用 `gh pr diff <number>`。
- 列出待 triage 的外部 PR：`gh api --paginate 'repos/{owner}/{repo}/pulls?state=open' --jq '.[] | select(.author_association | IN("OWNER","MEMBER","COLLABORATOR") | not) | {number, title, author: .user.login, author_association, labels: [.labels[].name]}'`。
- 评论 / 打标签 / 关闭：`gh pr comment`、`gh pr edit --add-label` / `--remove-label`、`gh pr close`。

GitHub 的 issue 和 PR 共用编号，裸写的 `#42` 可能是两者之一：先用 `gh pr view 42` 解析，失败再回退 `gh issue view 42`。

## 当技能说“发布到 issue tracker”

创建 GitHub issue。

## 当技能说“取出对应 ticket”

按上面的“读取 issue”处理。

## Wayfinding 操作

供 `/wayfinder` 使用。**地图**是一个 issue，**子 ticket** 是它的子 issue。

- **地图**：单个 issue，标签 `wayfinder:map`，正文写 Notes / Decisions-so-far / Fog。`gh issue create --label wayfinder:map`。
- **子 ticket**：作为地图的子 issue（见上）。不支持子 issue 时，把子 issue 加进地图正文的任务列表，并在子 issue 顶部写 `Part of #<map>`。标签 `wayfinder:<type>`（`research`/`prototype`/`grilling`/`task`）。认领后把 ticket 指派给执行的开发者。
- **阻塞**：见“约定”中的阻塞关系。
- **前沿查询**：列出地图下未关闭的子 issue（`gh issue list --state open`，范围限于地图的子 issue / 任务列表），排除有未关闭阻塞项（见“统计未关闭阻塞项”，或 `Blocked by` 行里未关闭的 issue）或已有 assignee 的，按地图顺序取第一个。
- **认领**：`gh issue edit <n> --add-assignee @me`，这是本次会话的第一次写操作。
- **解决**：`gh issue comment <n> --body "<答案>"`，`gh issue close <n>`，再把上下文指针（gist + 链接）追加到地图的 Decisions-so-far。
