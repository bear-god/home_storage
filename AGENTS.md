# AGENTS.md

本仓库是公开开源仓库（MIT）。

## 硬性约束

- 不提交密钥、token、密码、证书。
- 不提交真实的家庭照片、视频、通讯录等隐私数据；测试素材必须自造小文件，放 `fixtures/`。
- 提交信息遵循 [Git 提交规范](./docs/conventions/git-commit-convention.md)（Conventional Commits，简体中文）；提交前必须获得审阅的范围见[文档审阅](./docs/conventions/git-commit-convention.md#文档审阅)。
- 注释与临时文件：注释遵循 [注释规范](./docs/conventions/comment-convention.md)；临时文件放 `tmp/`。

## 常用命令

```bash
# 提交前检查
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all

# 前端
cd web
npm ci
npm run typecheck
npm test
npm run build

# 本地提交钩子（非 docs 提交禁止改动注释）
python tools/git-hooks/install.py
```

真实 OSS 连通测试默认跳过：`HS_TEST_OSS=1 HS_TEST_CONFIG=./home-storage.toml cargo test -- --ignored`。

## 约定

- 运行期文本（日志、CLI 输出、接口错误 `message`、panic/expect、测试字符串）使用英文 ASCII；Web 界面文案使用中文，按错误 `code` 映射。规则见 [Rust 编程规范](./docs/conventions/rust-convention.md#运行期文本)。
- Rust 代码遵循 [Rust 编程规范](./docs/conventions/rust-convention.md)；日志遵循 [日志规范](./docs/conventions/logging-convention.md)。
- 术语与 [术语表](./GLOSSARY.md) 一致；新增领域术语先登记术语表。
- 文档结构与写作遵循 [文档结构规范](./docs/conventions/doc-structure.md) 与 [文档写作规范](./docs/conventions/doc-writing.md)；文档索引见 [docs/README.md](./docs/README.md)。

## Issue 与标签

Issue 存放在 GitHub（`bear-god/home_storage`），通过 `gh` CLI 操作。分诊标签沿用默认五标签：`needs-triage`、`needs-info`、`ready-for-agent`、`ready-for-human`、`wontfix`。

## 领域文档

单上下文：术语见根目录 [GLOSSARY.md](./GLOSSARY.md)。
