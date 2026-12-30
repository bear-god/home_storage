# Git 提交规范

本规范适用于本仓库全部提交，提交信息格式遵循 Conventional Commits。

## 提交信息结构

每个提交信息由三段组成，段间以空行分隔：

```
<type>(<scope>): <subject>

<body>

<footer>
```

| 段 | 必填 | 内容 |
|---|---|---|
| type | 是 | 改动性质，取值见[类型取值](#类型取值) |
| scope | 否 | 改动归属，取值见[范围取值](#范围取值) |
| subject | 是 | 一句话概述 |
| body | 否 | 动机、方案、影响范围、验证方式 |
| footer | 否 | 破坏性变更与工作项引用 |

多段提交信息用多个 `-m` 传入：

```bash
git commit -m "docs(ops): 补全备份恢复流程" -m "补充快照清理与恢复后的校验步骤。"
```

## 类型取值

| type | 含义 |
|---|---|
| feat | 新增功能、模块 |
| fix | 修复缺陷、异常 |
| refactor | 不改变外部行为的结构调整 |
| perf | 性能、内存、网络开销优化 |
| style | 不影响逻辑的格式调整 |
| docs | 文档与注释变更 |
| test | 测试代码的新增、修改、删除 |
| chore | 依赖、工具、IDE 配置等维护性变更 |
| build | 构建与打包配置 |
| ci | 持续集成流水线 |
| merge | 合并集成分支（subject 写被合入的内容） |
| revert | 撤销既有提交 |

- 取值固定为表内英文小写单词。
- 文档类改动的 type 用 `docs`；`doc` 是 scope 取值。
- `merge` 只用于把已完成的集成分支合入目标分支，subject 写被合入的内容，例如 `merge(web): 合入前端重写`。
- 一个提交承载一类改动，跨类时按[提交拆分](#提交拆分)拆分。

## 范围取值

scope 使用小写英文，多词用短横线连接，禁止中文、驼峰与下划线。取值按下表选取：

| scope | 描述 |
|---|---|
| `backend` | 后端 Rust 服务 |
| `web` | Web 前端 |
| `deploy` | 部署产物与运维脚本（`Dockerfile`、`docker-compose.yml`、`deploy/`、`scripts/`） |
| `ops` | 部署与构建文档（`docs/ops/`） |
| `doc` | 全局文档、规范与仓库根级文档（`docs/conventions/`、`docs/README.md`、`README.md`、`GLOSSARY.md`） |
| `agents` | AI 协作约定（`AGENTS.md`） |
| `repo` | 仓库配置与工具（`.gitignore`、`tools/`） |
| `ci` | 持续集成流水线（`.github/workflows/`） |

- 改动归属单一 scope 时填写该 scope；同一件事跨多个 scope 时按主体 scope 填写，其余 scope 在 body 列出。
- 后端单模块改动（如仅涉及 `api/`）仍用 `backend`，模块名写入 body。

## 概述写法

subject 遵守下列约束：

1. 以动词开头，描述提交后的状态，例如：`新增`、`修复`、`更新`、`移除`、`重构`、`替换`、`登记`、`拆分`、`回滚`。
2. 语言为中文，type 与 scope 保持英文。
3. 长度不超过 50 个字符。
4. 结尾不加句号。
5. 分隔符固定为半角冒号加空格 `: `。
6. 指明具体对象，禁止 `更新文本`、`修改若干文件`、`杂项` 这类无法定位改动的概述。

## 详情与页脚

body 承载 subject 无法表达的信息：

| 内容 | 说明 |
|---|---|
| 动机 | 修复的缺陷、解决的问题 |
| 方案 | 核心思路、涉及的关键机制 |
| 影响范围 | 触及的文档板块、术语与引用关系 |
| 验证方式 | 执行过的检查与结果，如相对链接检查通过、对照 `docs/conventions/doc-writing.md` 通读 |

- body 每行不超过 72 个字符，段落之间以空行分隔。
- subject 已能定位改动时省略 body。

footer 承载两类标记：

| 标记 | 格式 | 用途 |
|---|---|---|
| 破坏性变更 | `BREAKING CHANGE: <说明与迁移方式>` | 接口、数据库结构、配置结构不兼容 |
| 工作项引用 | `Refs: #<编号>` | 关联需求、任务、缺陷 |

## 提交拆分

一个提交只承载一件事。出现下列情况时拆分为多个提交：

| 情况 | 拆分方式 |
|---|---|
| 跨类型的改动（文档与代码、文档与仓库配置） | 按 type 拆分 |
| 互不相关的两件事同时改动 | 按事项拆分 |
| 纯格式化与措辞调整落在同一文件 | 先 `style` 提交格式化，再提交内容改动 |
| 同一板块的文档改动 | 合并为一个提交，在 body 列出各文件 |

同一件事跨多个板块时合并为一个提交，在 body 列出各板块改动。

## 文档审阅

- AI 在制作 `docs` 类型的提交前，必须让开发者审阅本次涉及的文档与注释改动。
- 开发者明确表示审阅通过后，AI 才能提交；审阅通过前，文档与注释改动保留在工作区。
- 同一批改动同时包含代码与文档或注释时，AI 先提交代码，再通知开发者审阅文档变更；开发者审阅通过后再制作 `docs` 提交。

## 提交前检查

1. `git status` 核对暂存范围；禁止 `git add -A`、`git add .`、`git commit -a`。
2. 暂存内容中的相对链接可达；术语与 `GLOSSARY.md` 一致。
3. 确认暂存内容不含 IDE 缓存与临时文件。
4. 校验最新提交信息的前缀格式：

    ```bash
    git log -1 --format=%s | grep -Eq '^(feat|fix|refactor|perf|style|docs|test|chore|build|ci|merge|revert)(\([a-z0-9]+(-[a-z0-9]+)*\))?: [^ ]'
    ```

    该命令只校验 type、scope 与分隔符；subject 的措辞与长度按[概述写法](#概述写法)核对。

5. 文档改动遵循 [`doc-structure.md`](./doc-structure.md) 与 [`doc-writing.md`](./doc-writing.md)。
6. `docs` 类型提交已获得开发者审阅通过，见[文档审阅](#文档审阅)。
7. 禁止 `--no-verify`。

## 示例

合规示例：

```
docs(ops): 补全备份恢复流程
docs(doc): 补充提交规范的检查项
fix(web): 补齐错误码中文映射
refactor(backend): 移除 mod.rs 并改用同名模块文件
chore(repo): 移植提交钩子
revert: 回滚错误码映射
```

常见错误：

| 写法 | 问题 | 改写 |
|---|---|---|
| `update` | 缺少 type 与对象 | `docs(doc): 更新文档索引` |
| `fix bug` | 未说明修复对象 | `fix(backend): 修复游标解析的边界错误` |
| `doc：新增部署文档` | type 取值错误、全角冒号 | `docs(ops): 新增部署文档` |
| `elimination: 调整迁移顺序` | scope 被当作 type | `fix(backend): 调整迁移执行顺序` |
| `docs: 新增运维文档并调整术语` | 单提交承载两件事 | 拆为 `docs(ops)` 与 `docs(doc)` 两个提交 |
| `docs: 更新文本` | 对象无法定位 | `docs(doc): 补全提交规范的检查项` |
