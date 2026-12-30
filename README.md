# home_storage

家庭共享文件服务：家庭成员把照片与视频集中到一处，互相共享。

后端只签发凭证、记录元数据并做复核；文件字节由浏览器直传对象存储，读取经 ESA 边缘下发。这套结构让服务跑在带宽很低的机器上。

当前版本为 V1，已在真实环境验收并部署。

## 架构要点

```
浏览器 ──(直传, PostObject/分片)──▶ OSS 私有桶 ──▶ ESA ──▶ 浏览器
   │                                  ▲
   └──(JSON)──▶ Rust 后端 ──(签票据、复核元数据)──┘
```

- 上传：≤100 MiB 走 PostObject，policy 硬绑 key、大小与 content-type；>100 MiB 走 STS 临时凭证与分片，续传状态保存在浏览器 IndexedDB。
- 读取：后端签发 ESA 的 Type A 鉴权 URL，有效期 12 小时；文件只对登录成员可见。
- 信任边界：客户端最多把上传意图标成「已完成」；`active` 状态只在服务端用 `HeadObject` 与 magic bytes 复核后写入。

## 技术栈

- 服务端：Rust（axum、sqlx、SQLite）
- Web 端：React、TypeScript、Tailwind CSS v4、Vite
- 桌面端：Rust + gpui-kit（尚未开始）
- 基础设施：阿里云 ECS、OSS、ESA/CDN

## 快速开始

本地运行需要 Rust stable（版本由 `rust-toolchain.toml` 固定）与 Node 22+。

```bash
# 1. 生成默认配置文件（默认位置 /etc/home-storage/config.toml，可用 --config 指定）
cargo run -- config init --config ./home-storage.toml

# 2. 密钥只通过环境变量提供（哨兵值即可让进程起来）
export HS_OSS_ACCESS_KEY_ID=LTAIEXAMPLE
export HS_OSS_ACCESS_KEY_SECRET=example
export HS_CDN_AUTH_KEY=example

# 首次启动前设置 root 初始密码；root 创建后该变量会被忽略，可从环境删除
export HS_ROOT_PASSWORD=change-me

# 3. 校验配置文件（类似 nginx -t）
cargo run -- --config ./home-storage.toml config check

# 4. 启动后端（数据库没有 root 时按 HS_ROOT_PASSWORD 创建）
cargo run -- --config ./home-storage.toml

# 5. 启动前端（另开终端）
cd web
npm ci
npm run dev
```

首次启动时若未设置 `HS_ROOT_PASSWORD` 且标准输入是终端，会提示隐藏输入两次 root 密码；两者都不可用时启动失败并提示设置 `HS_ROOT_PASSWORD`。数据库中已有 `root` 后，启动时忽略该变量且不再提示输入。忘记 `root` 密码时，可在服务器上重置：

```bash
# 交互输入两次新密码；或加 --password-stdin 从标准输入读取一行
cargo run -- --config ./home-storage.toml root passwd --password-stdin
```

本地启动不需要真实凭据：配置文件使用默认值，环境变量填哨兵值即可；真实上传会在 OSS 侧失败，打通上传需要配置真实桶。临时参数用命令行覆盖，例如 `--bind 127.0.0.1:9090`、`--data-dir ./data`、`--log-level debug`。

## 测试

```bash
# 后端
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all

# 前端
cd web
npm run typecheck
npm test
npm run build
```

连真桶的用例标记为 `#[ignore]`，显式开启：

```bash
HS_TEST_OSS=1 HS_TEST_CONFIG=./home-storage.toml cargo test -- --ignored
```

该用例只做无害操作（HEAD 与 DELETE 一个不存在的 key、列出一个前缀），不修改桶内数据。

## 部署与构建

部署与构建见 [部署与构建文档](./docs/ops/README.md)。CI 在 push `main` 与 PR 时验证 Rust、Web 与镜像构建。

## 目录结构

```
backend/            Rust 服务
  migrations/       SQLite 迁移
  src/
    api/            HTTP 端点
    auth/           密码、会话、限流、cookie
    sign/           OSS V4、PostObject policy、ESA Type A
    objects/        对象存储接口与实现
    domain.rs       上传状态机
web/                React 前端
deploy/             部署模板（TOML 配置与环境变量）
docs/
  README.md         文档索引
  conventions/      开发与协作规范（入口 docs/conventions/README.md）
  ops/              部署与构建（入口 docs/ops/README.md）
scripts/            运维与验收脚本
tools/git-hooks/    Git 提交钩子
```

## 文档

- [文档索引](./docs/README.md)
- [术语表](./GLOSSARY.md)
- [AI 协作约定](./AGENTS.md)
- 路线图与决策票：GitHub Issues 中的「家庭文件服务 V1 路线图」

## 许可证

MIT
