# 排错手册

按「现象 → 原因 → 排查命令 → 解决」组织，优先收录 2026-12-17 真实部署中遇到的报错关键字。
报错关键字用反引号列出，方便直接搜索。

## ACR 构建与镜像

### 构建失败：`dial tcp ...:443: i/o timeout` / `Head "https://registry-1.docker.io/v2/docker/dockerfile/manifests/1"`

- **原因**：Dockerfile 第一行 `# syntax=docker/dockerfile:1` 会让构建器从 Docker Hub 拉 dockerfile 前端镜像，
  ACR 国内构建机访问 Docker Hub 超时（在真正编译 Rust 前就失败）。
- **排查/解决**：
  1. 确认 main 分支 Dockerfile 没有 `# syntax=` 行（已在提交 `5905aca` 移除）。
  2. 在 ACR 仓库 → 构建 → 构建设置中开启**海外机器构建**并重新点「立即构建」。
  3. 如果日志显示拉 `rust:1-bookworm`、`debian:bookworm-slim` 超时，同样先开海外构建；
     仍不行就把基础镜像拉到自己的 ACR 再改 Dockerfile 的 `FROM`。
- ACR 个人版单次构建超时 30 分钟；日志顶部会打印 fetch 到的 commit，确认是目标 main 提交。

### ECS 拉取镜像失败：`Get "https://registry-1.docker.io/v2/": context deadline exceeded` / `connection refused`

- **现象**：`docker compose pull` 拉取 `app` 镜像失败，或拉取其他 Docker Hub 镜像失败。
- **原因**：`.env` 的 `HS_IMAGE` 未指向 ACR 镜像，或 ECS 直连 Docker Hub 不稳定/不可达。
- **解决**：确认 `HS_IMAGE` 是 ACR 镜像完整地址（见 [deploy.md](deploy.md)）；如需拉取 Docker Hub 公开镜像，
  在 ACR 控制台 → 镜像工具 → 镜像加速器 复制专属地址，写入 ECS
  `/etc/docker/daemon.json` 的 `registry-mirrors`（与日志轮转合并），`sudo systemctl restart docker`，
  `docker info | grep -A3 'Registry Mirrors'` 确认后重新 `docker compose pull`。
  示例见 [deploy.md](deploy.md)。

### Docker 服务启动失败（Arch）：`Job for docker.service failed`

- **排查**：
  ```bash
  sudo systemctl status docker.service --no-pager -l
  sudo journalctl -xeu docker.service --no-pager | tail -80
  cat /etc/docker/daemon.json 2>/dev/null
  ```
- **常见原因**：
  - `daemon.json` JSON 写错（缺逗号/括号）→ 改正后 `sudo systemctl restart docker`
  - `iptables not found` / 创建 NAT 链失败 → `sudo pacman -S --needed iptables-nft` 后重启
  - 内核模块/overlay 问题 → 按日志提示安装/加载

## OSS、STS 与直传

### 真桶测试 `403 Forbidden` / `SecondLevelDomainForbidden`

- **原始含义**：`The bucket you are attempting to access must be addressed using OSS third level domain.`
- **原因**：服务端用了 path-style URL（`https://oss-cn-chengdu.aliyuncs.com/<bucket>/<key>`），真桶拒绝；
  必须用虚拟主机风格 `https://<bucket>.oss-cn-chengdu.aliyuncs.com/<key>`。
- **关键**：请求 URL 是虚拟主机风格，但 V4 签名的 canonical URI **仍要包含 bucket**（`/<bucket>/<key>`），
  两者概念不同；见 `backend/src/objects/oss.rs` 注释与测试 `request_url_is_virtual_host_style`。
- **验证**：`HS_TEST_OSS=1 cargo test --locked objects::oss::tests::talks_to_a_real_bucket_without_touching_data -- --ignored`

### `SignatureDoesNotMatch`

- **常见原因**：
  1. canonical URI 少了 bucket（虚拟主机风格下容易误写）
  2. canonical request 换行数不对（Canonical Headers 自身末尾带 `\n`，再加 Additional Headers 空行）
  3. key 路径编码不一致（保留 `/`、非 ASCII 百分号编码）
  4. 写入对象时 `content-type` 参与签名但请求头没带/不一致
  5. 时间戳/region/派生前缀错：`aliyun_v4` 前缀是拼在 **Secret** 前面，不是日期前面
- **排查**：对照 `backend/src/sign/v4.rs`、`sign/request.rs` 的官方向量测试；用 `--log-level debug`
  或配置文件 `[server].log_level = "debug"` 看请求；检查 `[oss].region` 是标准地域 ID（如 `cn-chengdu`）。

### STS 报 `NoPermission` / 申请临时凭证失败

- **原因**：RAM 用户 `home-storage-app` 没有 `sts:AssumeRole` 权限，或角色 `home-storage-uploader` 的信任策略
  没允许该用户，或角色 ARN 写错。
- **排查**：确认用户有自定义策略 `Action: sts:AssumeRole`、`Resource: acs:ram::<账号ID>:role/home-storage-uploader`；
  角色信任策略 `Principal.RAM` 含 `acs:ram::<账号ID>:user/home-storage-app`；角色权限策略允许
  `originals/*` 与 `thumbs/*` 的 `PutObject/AbortMultipartUpload/ListParts`。
- **配置问题**：`[sts]` 整段可选；不需要 STS 时删除整段。如果保留 `[sts]` 但 `role_arn` 为空，
  `config check` 与启动都会明确报错。

### 浏览器上传失败：`Failed to fetch`（直传 PostObject 阶段）

- **原因**：媒体桶未开启 CORS，或没暴露 `ETag`，或 Origin 不在允许列表。
- **排查**：
  ```bash
  curl -sS -i -X OPTIONS 'https://media-home-storage.oss-cn-chengdu.aliyuncs.com/' \
    -H 'Origin: https://hs.beargod.cool' -H 'Access-Control-Request-Method: POST'
  # 看 Access-Control-Allow-Origin / Access-Control-Expose-Headers: ETag
  ```
  报 `CORSResponse: CORS is not enabled for this bucket` 就是 CORS 未配置。
- **解决**：媒体桶 CORS 加来源 `https://hs.beargod.cool`、Methods `GET/POST/PUT/DELETE/HEAD`、
  Headers `*`、Expose `ETag`、勾选返回 `Vary: Origin`。本地联调端口也要加进来源。
- 上传中途暂停/恢复或刷新续传失败：确认镜像包含提交 `28dda63` 之后的代码（修复了 checkpoint 缺字段/旧回调覆盖），
  并确认浏览器不是禁用 IndexedDB 的隐私模式。

### 浏览器上传被拒：`magic_mismatch` 或 `content_type_mismatch` / `size_mismatch`

- 服务端在 `/complete` 会 `HeadObject` 复核大小、content-type 并用前 16 字节检查 magic bytes。
- `magic_mismatch`：文件真实内容与申报类型不符（例如把 HTML 改名成 `.jpg`）。重新选择正确扩展名/类型的原文件。
- 400/409 的结构都是 `{"error":{"code":...,"message":...}}`；前端展示 message。

## API、CORS 与浏览器

### 浏览器报跨域 / 预检失败 / Cookie 不发送

- 后端 CORS 只允许精确的 `[http].web_origin`（默认 `https://hs.beargod.cool`，**不要带结尾斜杠**）并允许 credentials。
- **验证**：
  ```bash
  curl -sS -i -X OPTIONS https://hs-api.beargod.cool/api/auth/login \
    -H 'Origin: https://hs.beargod.cool' \
    -H 'Access-Control-Request-Method: POST' \
    -H 'Access-Control-Request-Headers: content-type'
  ```
  期望 `200`，`Access-Control-Allow-Origin: https://hs.beargod.cool`、`Access-Control-Allow-Credentials: true`。
- 若前端域名不同：改 `deploy/home-storage.toml` 的 `[http].web_origin`，先跑
  `docker compose run --rm app config check`，再 `docker compose up -d app` 重建容器；
  同时把新 Origin 加入媒体桶 CORS；前端重新用对应 `VITE_API_BASE` 构建。
- 前端域名若从 `*.beargod.cool` 改到不同注册域，Cookie `SameSite=Lax` 会失效，需要重新评估（见 ADR-0003）。
- 前端必须带 `credentials: 'include'`（代码已处理）；`VITE_API_BASE` 是构建时注入，改完要重新 build 并上传。

### 登录返回 429 `rate_limited`

- 同一客户端 key 每 60 秒最多 10 次登录；连续失败 5 次后指数退避（1s 起，上限 30s），成功登录清零；
  **不锁账户**。消息里会给出等待秒数。
- 家人共用同一出口 IP 可能触发；稍等或重新登录即可。限流状态在进程内存，重启 app 会清空。
- key 取 `X-Forwarded-For` 第一项；若宿主机反向代理在客户端自带值后追加（而不是覆盖），客户端可伪造 XFF
  绕过限流，见 [operations.md](operations.md#客户端-ip-与限流) 的加固建议。

### 前端 404 / 白屏 / 资源加载失败

- `index.html` 引用的 `assets/index-<hash>.js` 必须已在 OSS Web 桶根 `assets/` 下；
  发布顺序应为先传 `assets/` 再传 `index.html`。
- 如果浏览器拿到旧入口：确认 `/` 与 `/index.html` 缓存规则为不缓存/短缓存，必要时在 ESA 刷新缓存。
- 打开 DevTools 检查 `VITE_API_BASE` 是否指向 `https://hs-api.beargod.cool`；本地开发用于构建的错误 base 会导致请求 404。
- 证书错误：`*.beargod.cool` 不覆盖根 `beargod.cool` 或二级子域；确认访问的是 `hs.beargod.cool`。
- `Content-Encoding` 没有压缩：ESA 只压缩约 1 KB–10 MB 的文本类文件，`index.html` 仅 406 字节不会压缩；
  确认资源类型是 JS/CSS，且源站没有返回 `Content-Encoding` / `cache-control: no-transform`。

## ECS、宿主机反向代理与 Docker

### `config check` 或启动时报配置错误

- **先跑校验**：`cd /opt/home-storage && docker compose run --rm app config check`
  （或 `home_storage --config <路径> config check`），它会一次性列出配置文件与环境变量的全部问题。
- `读取配置文件失败`：确认 `/opt/home-storage/deploy/home-storage.toml` 已从模板复制，
  compose 会把它挂载到容器内 `/etc/home-storage/config.toml`；手动指定路径时检查 `--config`。
- `解析配置文件失败`：TOML 语法错误或写了未知字段（拼错键也会报错），按 [deploy.md](deploy.md#4-配置文件与环境变量) 的字段表核对。
- `缺少必需的环境变量`：`deploy/home-storage.env` 缺 `HS_OSS_ACCESS_KEY_ID`、
  `HS_OSS_ACCESS_KEY_SECRET` 或 `HS_CDN_AUTH_KEY`（空值也算缺失）。
- `server.bind 不是合法的监听地址` 等字段校验失败：按报错里的字段名改配置文件，
  或临时用 `--bind` / `--data-dir` / `--log-level` 覆盖排查。

### `docker compose up -d` 后 API 公网地址不通 / 502

- **原因**：宿主机尚未配置反向代理，或没有把 `https://hs-api.beargod.cool` 转发到 `127.0.0.1:8080`，
  或 app 未启动。
- **排查**：
  ```bash
  cd /opt/home-storage
  docker compose ps
  docker compose logs --tail=100 app
  curl -sS http://127.0.0.1:8080/api/healthz   # 期望 {"ok":true}
  sudo ss -ltnp | grep -E ':(443|8080)\b'      # 看反向代理监听与容器映射
  ```
- **解决**：先确保容器健康且 ECS 本机 `127.0.0.1:8080` 可达；再按宿主机所选反向代理工具的文档配置
  `hs-api.beargod.cool → 127.0.0.1:8080` 并重载。反向代理与 TLS 配置不在本仓库范围（见 [ADR-0007](../adr/0007-反向代理与-tls-由宿主机负责.md)）。
- 502 Bad Gateway：app 未启动或上游不是 `127.0.0.1:8080`，查 `docker compose ps`、
  `docker compose logs --tail=100 app`，以及宿主机反向代理自己的错误日志。
- 若 `docker compose up -d` 报端口冲突：当前仓库只需要 `docker-compose.yml`；检查 `/opt/home-storage`
  下是否残留旧的 `docker-compose.override.yml`，或宿主机上已有其他进程占用 8080。

### 宿主机 HTTPS 证书错误 / 续期后未生效

- API 域名的证书申请、替换、校验与重载全部由宿主机侧负责；本仓库不提供证书文件与续期脚本。
- 先确认 `curl -sS http://127.0.0.1:8080/api/healthz` 正常，再按宿主机所选反向代理/TLS 工具的方式检查证书链与重载；
  可用 `openssl s_client -connect hs-api.beargod.cool:443 -servername hs-api.beargod.cool` 辅助排查。

### SSH `Permission denied (publickey,password)`

- 公钥没有写到目标用户的 `~/.ssh/authorized_keys`，或目录/文件权限不是 `700/600`。
- 需要在本机终端能登录的账号下追加公钥并修正权限；这不是本应用的问题。

## 备份、恢复与媒体域验收

### `backup` 失败

- 检查 `docker compose logs` 或直接看 `docker compose run --rm app backup` 输出。
- 常见：`deploy/home-storage.toml` 缺 OSS 桶配置或路径错；`deploy/home-storage.env` 缺 OSS 凭证；
  RAM 用户无 `backups/db/` 的 `PutObject`；
  数据目录权限/空间不足（需可写 `/var/lib/home-storage`，宿主属主 `10001:10001`）。
- 先跑 `docker compose run --rm app config check` 排除配置与密钥问题。
- 成功后确认 OSS `backups/db/db-YYYYMMDD.sqlite` 存在且非零；文件名按 UTC 日期。

### 恢复后启动失败或数据异常

- 确认恢复前已 `docker compose stop app`；旧 `home_storage.db-wal`、`home_storage.db-shm` 已删除
  （否则旧 WAL 会和新快照不一致）。
- 文件属主/权限应为 `10001:10001`、`600`；用 `sudo sqlite3 ... 'PRAGMA integrity_check;'` 验证为 `ok`。
- 恢复的是更老版本快照时，启动会自动跑缺失迁移；若新二进制与旧库出问题，用升级前备份再恢复。

### `verify_media_domain.py` 检查失败

| 失败项 | 常见原因 | 处理 |
|---|---|---|
| `signed-get` 403 | `CDN_AUTH_KEY` 与 ESA 边缘函数 `PRIVATE_KEY` 不一致；URI 编码/TTL 错误 | 同步密钥；确认 `HS_CDN_AUTH_KEY` 与函数一致；先跑 `selftest` |
| `edge-header` 没有 `X-Site-Cache-Status` | DNS 没走 ESA 或记录未开代理加速 | 检查 `media-home-storage.beargod.cool` 记录与 ESA 代理开关 |
| `edge-header` 缓存时长 <1 天 | 缓存规则 `media-cache-30d` 未命中该主机 | 检查规则条件与优先级 |
| `cache-hit` 四次都不是 HIT | 规则没生效，或源站返回不缓存标头 | 检查缓存规则和 `Cache-Control` |
| `cache-key` 换签名后不 HIT | 签名参数进了缓存键（函数没剥 `auth_key`） | 按 ADR-0005 修改函数剥参后再回源 |
| `range` 返回 200 而非 206 | 边缘函数 `fetch(cleanUrl)` 丢了原请求头 | 必须转发 `request.headers`（含 Range） |

### 媒体链接受 `HS_CDN_AUTH_KEY` 轮换影响

- 改密钥会使所有已签发 URL 立即失效（最长 12 小时窗口）；按 [operations.md](operations.md#密钥与凭据轮换)
  同时更新 ESA 函数与环境变量，再用 `verify_media_domain.py check` 复验。

## 旧版本已修复的历史问题（排查旧镜像时参考）

如果 ACR `latest` 镜像早于以下提交，重新构建/拉取即可：

| 现象 | 修复提交 | 说明 |
|---|---|---|
| 时间线一直显示「正在加载…」 | `0703bab` | StrictMode/切换标签时旧请求把 loading 卡死 |
| 页面没有入口进入多选批量操作 | `2d988ff` | 增加「多选」按钮 |
| 暂停后继续/刷新续传失败 | `28dda63` | checkpoint 缺 `file`/`name`/后端上传 id；旧取消回调覆盖新状态 |
| 真桶 403 / 分片拉取 host 错 | `7ced374` | OSS 改虚拟主机风格；ali-oss region 加 `oss-` 前缀 |
| 浏览器 CORS 调用 API 失败 | `b2e2d97` | 后端新增 `HS_WEB_ORIGIN` CORS 白名单 |
| ACR 构建拉 dockerfile 前端超时 | `5905aca` | 移除 Dockerfile `# syntax` 指令 |
