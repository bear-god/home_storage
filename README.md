# home_storage

家庭共享文件服务：家庭成员把照片与视频集中到一处，互相共享。

后端只签票据、记元数据、做复核；**文件字节从不经过它**——上传由浏览器直传对象存储，下发走 CDN。这是为了让它能跑在一台带宽很低的机器上。

**状态：V1 功能面完整，已在真实环境验收并部署。** 生产前端 `https://hs.beargod.cool`，API `https://hs-api.beargod.cool`。验收记录见 [2026-12-17 验收完成](docs/handoff/2026-12-17-验收完成.md)。

## 现在能做什么

| 能力 | 实现 | 验证程度 |
|---|---|---|
| 登录、会话、成员管理、改密 | ✅ | 168 个后端测试 |
| 上传票据（直传 policy / 分片 STS） | ✅ | 用内存对象存储测过 |
| 完成复核（`HeadObject` + magic bytes） | ✅ | 同上 |
| 时间线查询、软删除、回收站、彻底删除、统计 | ✅ | 同上 |
| 清理任务（过期、物理删除、对账） | ✅ | 同上 |
| 数据库备份到对象存储 | ✅ | 内存对象存储测试 + 真实 OSS 备份验证 |
| 前端登录、会话保持、改密、成员管理、深浅主题 | ✅ | 95 个前端测试 + 构建 + 浏览器实机 |
| 前端上传队列（拖拽、暂停/继续/重试、直传、分片、断点续传、缩略图、视频封面、元数据提取） | ✅ | 同上 |
| **时间线界面**（按月分组、瀑布流、详情查看器、回收站、批量操作） | ✅ | 同上 |
| **真实 OSS 连通** | ✅ | 已连真桶验证（含 STS 分片） |
| **浏览器实机** | ✅ | 已用真实桶 + 真实 CDN 验证上传/播放/续传 |
| **部署** | ✅ | 已在 ECS + OSS 静态前端 + ESA 实跑 |

类型检查与单测之外，真实上传、分片续传、CDN 下发、部署与备份都已在 2026-12-17 实跑验收。

## 架构要点

```
浏览器 ──(直传, PostObject/分片)──▶ OSS 私有桶 ──▶ CDN/ESA ──▶ 浏览器
   │                                   ▲
   └──(JSON)──▶ Rust 后端 ──(签票据、复核元数据)──┘
```

- **上传**：≤100 MiB 走 PostObject（policy 硬绑 key、大小、content-type）；更大的走 STS 临时凭证 + 分片，续传状态放浏览器 IndexedDB。
- **下发**：后端签发 CDN 的 Type A 鉴权 URL，有效期 12 小时；文件只对登录成员可见。
- **信任边界**：客户端最多把自己的上传意图标成「已完成」；`active` 只能由服务端 `HeadObject` 复核后写入。

## 技术栈

- 服务端：Rust（axum + sqlx + SQLite）
- Web 端：React + TypeScript + Tailwind CSS v4 + Vite
- 桌面端：Rust + gpui-kit（尚未开始）
- 基础设施：阿里云 ECS + OSS + ESA/CDN

## 快速开始

需要 Rust stable（版本由 `rust-toolchain.toml` 固定）与 Node 22+。

```bash
# 1. 生成默认配置文件（默认位置 /etc/home-storage/config.toml，可用 --config 指定）
cargo run -- config init --config ./home-storage.toml

# 2. 密钥只通过环境变量提供（哨兵值即可让进程起来）
export HS_OSS_ACCESS_KEY_ID=LTAIEXAMPLE
export HS_OSS_ACCESS_KEY_SECRET=example
export HS_CDN_AUTH_KEY=example

# 3. 校验配置文件（类似 nginx -t）
cargo run -- --config ./home-storage.toml config check

# 4. 起后端
cargo run -- --config ./home-storage.toml

# 5. 建第一个管理员（密码从 stdin 读）
cargo run -- --config ./home-storage.toml admin create --username me --password-stdin

# 6. 起前端（另开一个终端）
cd web
npm ci
npm run dev
```

本地开发不需要真凭据就能**启动**：配置文件用默认值、环境变量填哨兵值即可。真正的上传会失败在 OSS 侧——要打通上传，得配一个真桶。
易变的运行参数可用命令行覆盖，例如 `--bind 127.0.0.1:9090`、`--data-dir ./data`、`--log-level debug`。

更多细节见 [本地开发](docs/dev/local-setup.md)。

## 测试

```bash
cargo test          # 后端
cd web && npm test  # 前端
```

连真桶的用例是 `#[ignore]` 的，需要显式开启：

```bash
HS_TEST_OSS=1 HS_TEST_CONFIG=./home-storage.toml cargo test -- --ignored
```

需要上面配置好的配置文件与真实 OSS 密钥环境变量；它只做无害操作（HEAD/DELETE 一个不存在的 key、列一个前缀），不会动桶里的数据。

## 部署

见 [部署与运维文档](docs/ops/README.md) 与 [生产事实快照](docs/ops/production.md)。镜像由 ACR 个人版绑定 GitHub 构建；CI 在 push main / PR 时会验证镜像能建出来。

## 目录结构

```
backend/            Rust 服务
  migrations/       SQLite 迁移
  src/
    api/            HTTP 端点
    auth/           密码、会话、限流、cookie
    sign/           OSS V4、PostObject policy、CDN Type A
    objects/        对象存储接口与实现
    domain.rs       上传状态机
web/                React 前端
deploy/             部署用环境变量模板
docs/
  adr/              架构决策记录
  ops/              部署与运维（入口 docs/ops/README.md）
  dev/              本地开发
  handoff/          带日期的验收记录
  agents/           Agent 流程说明
scripts/            运维脚本
```

## 文档

- [术语表](GLOSSARY.md)
- 架构决策：[0001 浏览器直传](docs/adr/0001-浏览器直传-oss.md)、[0002 读路径走 CDN 鉴权 URL](docs/adr/0002-读路径走-cdn-鉴权-url.md)、[0003 登录态用 HttpOnly Cookie](docs/adr/0003-登录态用-httpOnly-cookie.md)、[0005 媒体读链路改由 ESA 边缘函数](docs/adr/0005-媒体读链路改由-esa-边缘函数实现.md)、[0006 生产部署拓扑](docs/adr/0006-生产部署拓扑.md)、[0007 反向代理与 TLS 由宿主机负责](docs/adr/0007-反向代理与-tls-由宿主机负责.md)
- [部署与运维文档](docs/ops/README.md)
- [本地开发](docs/dev/local-setup.md)
- [验收完成记录（2026-12-17）](docs/handoff/2026-12-17-验收完成.md)
- 路线图与决策票：GitHub Issues 里的「家庭文件服务 V1 路线图」

## 许可证

MIT
