# 本地开发

目标：在一台没有对象存储凭据的机器上也能把**服务起起来**、跑通测试、改前端。

## 前置

- Rust stable（版本由 `rust-toolchain.toml` 固定）
- Node 22+ 与 npm
- 不需要 Docker、不需要 OSS 账号

测试数据全部在内存或临时目录里现造，仓库里没有二进制素材。

## 后端

### 1. 环境变量

服务启动时会校验配置，缺任何一项都会**明确报错退出**（不会跑到一半才 500）。

```bash
export HS_OSS_BUCKET=dev-bucket
export HS_OSS_ENDPOINT=https://dev-bucket.oss-cn-chengdu.aliyuncs.com
export HS_OSS_REGION=cn-chengdu
export HS_OSS_ACCESS_KEY_ID=LTAIEXAMPLE
export HS_OSS_ACCESS_KEY_SECRET=example
export HS_CDN_AUTH_KEY=example
```

这些是**哨兵值**：够让进程起来、健康检查能过，但真正调用 OSS 时会失败。
想打通上传链路，需要换成真桶与真凭据；`HS_OSS_API_ENDPOINT` 可选，默认由 `HS_OSS_REGION` 推导为 `https://oss-<region>.aliyuncs.com`。

可选变量：

| 变量 | 默认 | 作用 |
|---|---|---|
| `HS_BIND` | `0.0.0.0:8080` | 监听地址 |
| `HS_DATA_DIR` | `./data` | SQLite 与临时文件所在目录 |
| `HS_MEDIA_HOST` | `media-home-storage.beargod.cool` | 拼 CDN 签名 URL 用 |
| `HS_WEB_ORIGIN` | `https://hs.beargod.cool` | 后端 CORS 允许的前端 Origin（生产跨源用；本地 Vite 代理同源，不需要改） |
| `HS_STS_ROLE_ARN` | 未设置 | 不设置则 >100 MiB 的分片上传不可用；不要留空字符串（会被当成已配置） |
| `RUST_LOG` | `info` | 日志级别 |

### 2. 起服务

```bash
cargo run
curl -sS http://127.0.0.1:8080/api/healthz   # {"ok":true}
```

首次启动会在 `HS_DATA_DIR` 下建库并跑迁移。

### 3. 建管理员

库里一个成员都没有时，登录页进不去。用子命令建：

```bash
cargo run -- admin create --username me --password-stdin
```

密码从 **stdin** 读（不进 shell 历史、不进进程列表）。已有成员时命令会拒绝执行。

### 4. 测试

```bash
cargo test
```

真桶用例是 `#[ignore]` 的：

```bash
HS_TEST_OSS=1 cargo test -- --ignored
```

它只做无害操作，不会改动桶里的数据。

## 前端

```bash
cd web
npm ci
npm run dev
```

开发服务器把 `/api` 代理到 `http://127.0.0.1:8080`（见 `vite.config.ts`），所以本地不用配 `VITE_API_BASE`。

生产环境才需要：`VITE_API_BASE=https://hs-api.beargod.cool`。

其它命令：

```bash
npm run typecheck   # tsc --noEmit
npm test            # vitest
npm run build       # 产物在 dist/
```

## 前端里哪些地方不能用单测证明

上传相关的纯逻辑（路径选择、进度聚合、checkpoint 同一性、抽帧位置）有 vitest 覆盖，
但下面这些**只有真浏览器能验**：

- 直传 PostObject 的实际 CORS 与 201 响应解析
- `ali-oss` 分片的真实续传（刷新页面后能否接上）
- 缩略图与视频封面的实际生成（canvas 编码、Safari 的 WebP 回退）
- 视频不可解码时的降级显示

改这些地方时，请务必在真机上看一眼。

## 常见问题

**`cargo test` 很慢**：`auth::password` 的测试会真的做 argon2id 哈希（19 MiB × 数次），这是刻意的。

**前端 `npm ci` 报错**：`ali-oss` 是被维护者放下的包（最后发布于 2025-05），我们对它的依赖被压在一层最小接口后面（`web/src/uploads/uploader.ts`）。

**数据库想重置**：停服务，删掉 `HS_DATA_DIR/home_storage.db*`，重启即重建。
