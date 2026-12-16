# 生产事实快照

> 2026-12-17 验收并上线后的生产状态。这是本仓库的**单一事实来源**；操作步骤见
> [deploy.md](deploy.md)、[frontend-oss-esa.md](frontend-oss-esa.md)、
> [operations.md](operations.md)、[troubleshooting.md](troubleshooting.md)。
> 真实密钥、账号 ID、ECS IP、ACR 命名空间用占位符表示。

## 1. 拓扑

```
                         ┌──────────────────────────────────────────┐
浏览器 ── 前端静态资源 ──▶│ ESA 站点 beargod.cool（*.beargod.cool）   │
                         └──────────────────┬───────────────────────┘
                                            ▼
                                   OSS Web 桶 <WEB_BUCKET>（公共读）

浏览器 ── JSON API ──────▶ hs-api.beargod.cool（DNS A → ECS）
                                   │ HTTPS 443
                                   ▼
                         ECS 宿主机 nginx（同时服务 dr.beargod.cool）
                                   │ http://127.0.0.1:8080
                                   ▼
                         Docker 容器 app（Rust，SQLite 在 /data/home-storage）

浏览器 ── 直传 ─────────▶ OSS 私有桶 media-home-storage（PostObject / STS 分片）

浏览器 ── 媒体读取 ──────▶ ESA 媒体域 media-home-storage.beargod.cool
                         （边缘函数 Type A 鉴权 → 私有 OSS 回源）
```

## 2. 域名与证书

| 域名 | 用途 | 指向 | 证书 | 续期 |
|---|---|---|---|---|
| `hs.beargod.cool` | 前端静态站点 | 复用 ESA 站点 `beargod.cool`（回源 OSS Web 桶） | ESA 免费边缘证书 `*.beargod.cool`（覆盖一级子域名） | ESA 在到期前 30 天自动续签 |
| `hs-api.beargod.cool` | 后端 API | ECS 公网 IP（A 记录），宿主 nginx 终结 TLS | `/opt/home-storage/certs/api/{fullchain,privkey}.pem`（阿里云免费证书） | **手工续期**（90 天有效）；`scripts/check-cert-expiry.sh` 检查 |
| `media-home-storage.beargod.cool` | 媒体读路径 | ESA 边缘函数 `media-auth-a` → 私有 OSS | ESA 证书（`*.beargod.cool` 通配） | ESA 自动续期 |

说明：`*.beargod.cool` 不覆盖根域名 `beargod.cool`，也不覆盖二级子域名（如 `a.b.beargod.cool`）；
`hs.beargod.cool` 是一级子域名，直接复用即可，**不需要**再单独上传 `hs.beargod.cool` 证书。

## 3. 对象存储（OSS）

| 桶 | 用途 | 权限 | 关键配置 |
|---|---|---|---|
| `media-home-storage`（cn-chengdu） | 媒体原件、缩略图、数据库备份 | 私有 | CORS 允许 `https://hs.beargod.cool`、Expose `ETag`、返回 `Vary: Origin`；生命周期建议配置 `AbortIncompleteMultipartUpload` 与 `backups/db/` 保留策略；媒体读经 ESA 边缘函数鉴权 |
| `<WEB_BUCKET>`（cn-chengdu） | 前端静态站点（`index.html` + `assets/`） | 公共读 | 静态页面：默认首页与默认 404 均 `index.html`；不存放任何私有数据 |

对象 key 约定：

- 原件：`originals/YYYY/MM/<ULID>`
- 缩略图/封面：`thumbs/YYYY/MM/<ULID>/<variant>.<format>`
- 备份快照：`backups/db/db-YYYYMMDD.sqlite`（日期为 **UTC**）
- 媒体域验收探针：`probes/cdn-probe.jpg`（与 `scripts/verify_media_domain.py` 默认值一致）

## 4. ECS 与后端

- 操作系统：Arch Linux（ECS 上也已有宿主 nginx，在为 `dr.beargod.cool` 等服务）。
- 后端：`/opt/home-storage` 下的 Docker Compose；实际只运行 **app** 容器。
  - `docker-compose.override.yml` 由 `deploy/docker-compose.host-nginx.override.yml` 复制而来：
    禁用 `caddy` 服务，并把 app 端口绑定为 `127.0.0.1:8080:8080`。
  - `deploy/Caddyfile` 与 compose 里的 `caddy` 服务仅作备选，**生产未使用**。
  - API 的 TLS 与反代由宿主 nginx 配置 `/etc/nginx/conf.d/hs-api.conf`（模板 `deploy/nginx-hs-api.conf`）负责。
- 数据目录：宿主 `/data/home-storage`（属主 `10001:10001`）挂载到容器 `/var/lib/home-storage`；
  SQLite 数据库为 `home_storage.db`（WAL 模式）。
- 容器内监听 `0.0.0.0:8080`；宿主机只暴露给 nginx 的 `127.0.0.1:8080`。
- Docker daemon `/etc/docker/daemon.json`：`json-file` 日志轮转（`max-size 10m`、`max-file 3`）+ ACR 专属镜像加速器 `registry-mirrors`。
- 事件时间线/清理任务与上传状态机都在后端进程内；没有额外 worker 或缓存服务。

## 5. 镜像与构建

- 镜像仓库：阿里云 ACR 个人版，仓库名 `home-storage`（私有）。
- 构建方式：ACR 仓库绑定 GitHub `bear-god/home_storage`，构建规则为 `Branch main`、
  构建上下文根目录、`Dockerfile`、镜像版本 **`latest`**，开启**海外机器构建**
  （国内构建机无法稳定访问 Docker Hub 的基础镜像）。
- 镜像地址：`<ACR实例域名>/<命名空间>/home-storage:latest`。
- ECS 上通过 `docker login --username=<ACR登录名> <ACR实例域名>` 拉取。
- GitHub Actions CI 只做 fmt/clippy/test/冒烟、前端 typecheck/test/build 与镜像构建验证，
  **不自动推送 ACR**。
- ACR 个人版构建规则只支持固定镜像 tag（不支持 commit SHA/变量）；当前发布用 `:latest`。
  升级前需把当前镜像固定成 `rollback-*` 版本 tag 并推回 ACR；回滚办法见 [operations.md](operations.md#升级与回滚)。

## 6. 配置与安全边界

- 后端环境变量位于 `/opt/home-storage/deploy/home-storage.env`（`600` 权限，不进仓库）；
  compose 变量位于 `/opt/home-storage/.env`（`HS_IMAGE`、`HS_HOST_DATA_DIR`、`HS_CERT_DIR`）。
  变量全集与说明见 [deploy.md](deploy.md#4-环境变量参考)。
- `HS_WEB_ORIGIN=https://hs.beargod.cool`：后端 CORS 只允许这个精确 Origin 携带 Cookie 访问 API。
- 登录态是 `hs-api.beargod.cool` 的 host-only `HttpOnly; Secure; SameSite=Lax` Cookie；
  前端域名拿不到 Cookie。
- 登录限流：每个客户端 key 每 60 秒最多 10 次尝试；连续失败 5 次后按 `2^(n-5)` 秒退避（上限 30 秒），成功后清零；
  429 统一返回 `{"error":{"code":"rate_limited","message":"尝试过于频繁，请 N 秒后再试"}}`。
  已知注意点：后端取 `X-Forwarded-For` 的**第一项**作为 key，而当前 nginx 模板使用
  `$proxy_add_x_forwarded_for`（会在客户端自带值后追加），存在伪造 XFF 影响限流 key 的可能；
  加固建议见 [operations.md](operations.md#客户端-ip-与限流)。
- 媒体直传 CORS 在 `media-home-storage` 桶上配置：Origin `https://hs.beargod.cool`，
  Methods `GET/POST/PUT/DELETE/HEAD`，Headers `*`，Expose `ETag`，`Vary: Origin`，缓存时间 600s。
- 浏览器上传：≤100 MiB 走 PostObject policy；>100 MiB 走 STS 临时凭证 + `ali-oss` 分片；
  续传状态在浏览器 IndexedDB；STS 凭证过期前由前端调用 `/api/uploads/{id}/credentials` 续签。
- 备份命令：`docker compose run --rm app backup`（`VACUUM INTO` → 上传 OSS `backups/db/` → 清理本地快照）。
  2026-12-16 实测已上传 `backups/db/db-20261216.sqlite`。

## 7. 当前待核对/待办

- 前端 Web 桶的实际桶名（本文用 `<WEB_BUCKET>` 占位）。
- OSS 媒体桶的生命周期规则（`AbortIncompleteMultipartUpload`、`backups/db/` 保留份数）与 CORS 是否已在控制台固化。
- 证书到期前检查 cron 与备份 cron 是否已配置在 ECS（见 [operations.md](operations.md#定时任务)）。
- 镜像 tag 从 `:latest` 升级为不可变版本（CI 推 `sha-<短sha>` 或 Git tag + ACR 固定 tag 规则）属于后续改进。
