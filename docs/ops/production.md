# 生产事实

本页记录 2026-12-17 首次验收上线、2026-12-30 升级至 v0.1.1 后的生产状态，是生产事实的单一来源。操作步骤见 [deploy.md](./deploy.md)、[frontend-oss-esa.md](./frontend-oss-esa.md)、[operations.md](./operations.md)、[troubleshooting.md](./troubleshooting.md)。真实密钥、账号 ID、ECS IP、ACR 命名空间以占位符表示。

## 拓扑

```
                         ┌──────────────────────────────────────────┐
浏览器 ── 前端静态资源 ──▶│ ESA 站点 beargod.cool（*.beargod.cool）   │
                         └──────────────────┬───────────────────────┘
                                            ▼
                                   OSS Web 桶 <WEB_BUCKET>（公共读）

浏览器 ── JSON API ──────▶ hs-api.beargod.cool（DNS A → ECS）
                                   │ HTTPS 443
                                   ▼
                         ECS 宿主机 nginx（TLS 由宿主机负责）
                                   │ http://127.0.0.1:8080
                                   ▼
                         Docker 容器 app（Rust，SQLite 在 /data/home-storage）

浏览器 ── 直传 ─────────▶ OSS 私有桶 media-home-storage（PostObject / STS 分片）

浏览器 ── 媒体读取 ──────▶ ESA 媒体域 media-home-storage.beargod.cool
                         （边缘函数 Type A 鉴权 → 私有 OSS 回源）
```

## 域名与证书

| 域名 | 用途 | 指向 | 证书 | 续期 |
|---|---|---|---|---|
| `hs.beargod.cool` | 前端静态站点 | 复用 ESA 站点 `beargod.cool`，回源 OSS Web 桶 | ESA 免费边缘证书 `*.beargod.cool` | ESA 在到期前 30 天自动续签 |
| `hs-api.beargod.cool` | 后端 API | ECS 公网 IP 的 A 记录，宿主机 nginx 负责反向代理与 TLS | 位于 `/opt/home-storage/certs/api/` | 由宿主机侧负责 |
| `media-home-storage.beargod.cool` | 媒体读路径 | ESA 边缘函数 `media-auth-a` → 私有 OSS | ESA 通配证书 `*.beargod.cool` | ESA 自动续期 |

`*.beargod.cool` 覆盖一级子域名，不覆盖根域名 `beargod.cool` 与二级子域名。

## 对象存储

| 桶 | 用途 | 权限 | 关键配置 |
|---|---|---|---|
| `media-home-storage`（cn-chengdu） | 媒体原件、缩略图、数据库备份 | 私有 | CORS 允许 `https://hs.beargod.cool`，暴露 `ETag`，返回 `Vary: Origin`；生命周期配置 `AbortIncompleteMultipartUpload` 与 `backups/db/` 保留策略；媒体读经 ESA 边缘函数鉴权 |
| `<WEB_BUCKET>`（cn-chengdu） | 前端静态站点（`index.html` 与 `assets/`） | 公共读 | 静态页面默认首页与默认 404 均为 `index.html`；不存放私有数据 |

对象 key 约定：

- 原件：`originals/YYYY/MM/<ULID>`
- 缩略图与封面：`thumbs/YYYY/MM/<ULID>/<variant>.<format>`
- 备份快照：`backups/db/db-YYYYMMDD.sqlite`，日期为 UTC
- 媒体域验收探针：`probes/cdn-probe.jpg`，与 `scripts/verify_media_domain.py` 默认值一致

## ECS 与后端

- 操作系统：Arch Linux。
- 部署目录：`/opt/home-storage`，使用 Docker Compose，只运行 `app` 容器。
  - `docker-compose.yml` 默认把容器 8080 发布到宿主机 `127.0.0.1:8080`。
  - 非敏感配置来自 `deploy/home-storage.toml`，只读挂载到容器内默认路径 `/etc/home-storage/config.toml`。
  - 宿主机 nginx 监听 80/443，把 `https://hs-api.beargod.cool` 转发到 `127.0.0.1:8080`；证书与私钥位于 `/opt/home-storage/certs/api/`（`fullchain.pem`、`privkey.pem`）。配置校验用 `sudo nginx -t`，重载用 `sudo systemctl reload nginx`。
- `/opt/home-storage` 不是 git 仓库；服务器只保留运行时文件：`.env`、`docker-compose.yml`、`deploy/home-storage.toml`、`deploy/home-storage.env` 与 `certs/`。
- 数据目录：宿主 `/data/home-storage`（属主 `10001:10001`）挂载到容器 `/var/lib/home-storage`；SQLite 数据库为 `home_storage.db`，使用 WAL 模式。
- 容器内监听 `0.0.0.0:8080`；宿主机只在 `127.0.0.1:8080` 提供，不对外网放行。
- Docker daemon `/etc/docker/daemon.json`：`json-file` 日志轮转（`max-size 10m`、`max-file 3`）与 ACR 专属镜像加速器 `registry-mirrors`。
- 事件时间线、清理任务与上传状态机都在后端进程内，另无 worker 或缓存服务。

## 镜像与构建

- 镜像仓库：阿里云 ACR 个人版，仓库名 `home-storage`（私有）。
- 构建方式：ACR 仓库绑定 GitHub `bear-god/home_storage`，构建规则为 `Branch main`、构建上下文根目录、`Dockerfile`、镜像版本 `latest`，开启海外机器构建。
- 镜像地址：`<ACR实例域名>/<命名空间>/home-storage:latest`，ECS 通过 `docker login --username=<ACR登录名> <ACR实例域名>` 拉取。
- 2026-12-30 升级至 v0.1.1（tag `v0.1.1`，commit `8f0db5a`）；前端同步发布 v0.1.1 构建产物。
- GitHub Actions CI 只执行 fmt/clippy/test/冒烟、前端 typecheck/test/build 与镜像构建验证，不推送 ACR。
- ACR 个人版构建规则只支持固定镜像 tag；当前发布使用 `:latest`。升级前必须把当前镜像固定为 `rollback-*` 版本 tag 并推回 ACR，回滚步骤见 [operations.md](./operations.md#升级与回滚)。

## 配置与安全边界

- 非敏感配置位于 `/opt/home-storage/deploy/home-storage.toml`（不进仓库），容器内默认读取 `/etc/home-storage/config.toml`；`--config` 指定其他路径，`--bind`、`--data-dir`、`--log-level` 通过命令行覆盖。`config check` 校验配置文件与必需环境变量；`config init` 生成默认配置文件，加 `--env <路径>` 同时生成环境变量模板。字段全集见 [deploy.md](./deploy.md#配置文件与环境变量)。
- 敏感信息只通过 `/opt/home-storage/deploy/home-storage.env` 的 3 个环境变量提供：`HS_OSS_ACCESS_KEY_ID`、`HS_OSS_ACCESS_KEY_SECRET`、`HS_CDN_AUTH_KEY`（权限 `600`，不进仓库）。Compose 变量位于 `/opt/home-storage/.env`：`HS_IMAGE`、`HS_HOST_DATA_DIR`。
- `[http].web_origin=https://hs.beargod.cool`：后端 CORS 只允许该精确 Origin 携带 Cookie 访问 API。
- 登录态是 `hs-api.beargod.cool` 的 host-only `HttpOnly; Secure; SameSite=Lax` Cookie；前端域名拿不到 Cookie。
- 登录限流返回 429，响应形如 `{"error":{"code":"rate_limited","message":"too many attempts, retry in N seconds"}}`；规则与 `X-Forwarded-For` 注意事项见 [operations.md](./operations.md#客户端-ip-与限流)。
- 媒体直传 CORS 在 `media-home-storage` 桶上配置：Origin `https://hs.beargod.cool`，Methods `GET/POST/PUT/DELETE/HEAD`，Headers `*`，Expose `ETag`，`Vary: Origin`，缓存时间 600 秒。
- 浏览器上传：≤100 MiB 走 PostObject policy；>100 MiB 走 STS 临时凭证与 `ali-oss` 分片；续传状态保存在浏览器 IndexedDB；STS 凭证过期前由前端调用 `/api/uploads/{id}/credentials` 续签。
- 备份命令：`docker compose run --rm -T app backup`，执行 `VACUUM INTO`、上传 OSS `backups/db/`、清理本地快照。2026-12-16 实测已上传 `backups/db/db-20261216.sqlite`。

## 待核对项

- 前端 Web 桶的实际桶名，本页使用 `<WEB_BUCKET>` 占位。
- OSS 媒体桶的生命周期规则（`AbortIncompleteMultipartUpload`、`backups/db/` 保留份数）与 CORS 是否已在控制台固化。
- 备份 cron 是否已配置在 ECS，见 [operations.md](./operations.md#定时任务)。
- 镜像 tag 从 `:latest` 升级为不可变版本（CI 推送 `sha-<短sha>` 或 Git tag 配合 ACR 固定 tag 规则）属于后续改进，见 [operations.md](./operations.md#后续改进)。
