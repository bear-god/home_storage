# 排错手册

本页按「现象 → 原因 → 排查 → 处理」组织，收录 2026-12-17 真实部署中遇到的报错与关键字。报错关键字用反引号列出，便于搜索。

## ACR 构建与镜像

### 构建失败：`dial tcp ...:443: i/o timeout` 或 `Head "https://registry-1.docker.io/v2/docker/dockerfile/manifests/1"`

- 原因：Dockerfile 第一行 `# syntax=docker/dockerfile:1` 会让构建器从 Docker Hub 拉取 dockerfile 前端镜像，ACR 国内构建机访问 Docker Hub 超时。
- 处理：
  1. 确认 `main` 分支 Dockerfile 不包含 `# syntax=` 行（提交 `5905aca` 已移除）。
  2. 在 ACR 仓库 → 构建 → 构建设置中开启海外机器构建，重新点击「立即构建」。
  3. 日志显示拉取 `rust:1-bookworm`、`debian:bookworm-slim` 超时时，先开启海外构建；仍超时则把基础镜像拉到自有 ACR 并修改 Dockerfile 的 `FROM`。
- ACR 个人版单次构建超时 30 分钟；日志顶部打印 fetch 到的 commit，核对是否为目标 `main` 提交。

### ECS 拉取镜像失败：`Get "https://registry-1.docker.io/v2/": context deadline exceeded` 或 `connection refused`

- 现象：`docker compose pull` 拉取 `app` 镜像失败，或拉取其他 Docker Hub 镜像失败。
- 原因：`.env` 的 `HS_IMAGE` 未指向 ACR 镜像，或 ECS 直连 Docker Hub 不稳定。
- 处理：确认 `HS_IMAGE` 是 ACR 镜像完整地址（见 [deploy.md](./deploy.md#compose-变量)）。需要拉取 Docker Hub 公开镜像时，在 ACR 控制台 → 镜像工具 → 镜像加速器复制专属地址，写入 ECS `/etc/docker/daemon.json` 的 `registry-mirrors`（与日志轮转合并），执行 `sudo systemctl restart docker`，用 `docker info | grep -A3 'Registry Mirrors'` 确认后重新 `docker compose pull`。

### Docker 服务启动失败（Arch）：`Job for docker.service failed`

- 排查：

  ```bash
  sudo systemctl status docker.service --no-pager -l
  sudo journalctl -xeu docker.service --no-pager | tail -80
  cat /etc/docker/daemon.json 2>/dev/null
  ```

- 常见原因：
  - `daemon.json` JSON 写错（缺逗号或括号）：改正后执行 `sudo systemctl restart docker`。
  - `iptables not found` 或创建 NAT 链失败：执行 `sudo pacman -S --needed iptables-nft` 后重启。
  - 内核模块或 overlay 问题：按日志提示安装或加载。

## OSS、STS 与直传

### 真桶测试 `403 Forbidden` 或 `SecondLevelDomainForbidden`

- 原始含义：`The bucket you are attempting to access must be addressed using OSS third level domain.`
- 原因：服务端使用了 path-style URL（`https://oss-cn-chengdu.aliyuncs.com/<bucket>/<key>`），真桶拒绝该形式；必须使用虚拟主机风格 `https://<bucket>.oss-cn-chengdu.aliyuncs.com/<key>`。
- 关键：请求 URL 为虚拟主机风格，但 V4 签名的 canonical URI 仍要包含 bucket（`/<bucket>/<key>`）。实现与测试见 `backend/src/objects/oss.rs` 的 `request_url_is_virtual_host_style`。
- 验证：`HS_TEST_OSS=1 cargo test --locked objects::oss::tests::talks_to_a_real_bucket_without_touching_data -- --ignored`。

### `SignatureDoesNotMatch`

- 常见原因：
  1. canonical URI 缺少 bucket。
  2. canonical request 换行数错误（Canonical Headers 末尾带 `\n`，再加 Additional Headers 空行）。
  3. key 路径编码不一致（保留 `/`，非 ASCII 字符百分号编码）。
  4. 写入对象时 `content-type` 参与签名，但请求头缺失或值不一致。
  5. 时间戳、region 或派生前缀错误：`aliyun_v4` 前缀拼在 Secret 前面，不拼在日期前面。
- 排查：对照 `backend/src/sign/v4.rs` 与 `backend/src/sign/request.rs` 的官方向量测试；用 `--log-level debug` 或配置文件 `[server].log_level = "debug"` 查看请求；确认 `[oss].region` 是标准地域 ID（如 `cn-chengdu`）。

### STS 报 `NoPermission` 或申请临时凭证失败

- 原因：RAM 用户 `home-storage-app` 缺少 `sts:AssumeRole` 权限，或角色 `home-storage-uploader` 的信任策略未允许该用户，或角色 ARN 写错。
- 排查：确认用户自定义策略包含 `Action: sts:AssumeRole` 与 `Resource: acs:ram::<账号ID>:role/home-storage-uploader`；角色信任策略的 `Principal.RAM` 包含 `acs:ram::<账号ID>:user/home-storage-app`；角色权限策略允许 `originals/*` 与 `thumbs/*` 的 `PutObject`、`AbortMultipartUpload`、`ListParts`。
- 配置：`[sts]` 整段可选，不需要 STS 时删除整段。保留 `[sts]` 但 `role_arn` 为空时，`config check` 与启动均明确报错。

### 浏览器上传失败：`Failed to fetch`（PostObject 阶段）

- 原因：媒体桶未开启 CORS、未暴露 `ETag`，或 Origin 不在允许列表。
- 排查：

  ```bash
  curl -sS -i -X OPTIONS 'https://media-home-storage.oss-cn-chengdu.aliyuncs.com/' \
    -H 'Origin: https://hs.beargod.cool' -H 'Access-Control-Request-Method: POST'
  # 检查 Access-Control-Allow-Origin 与 Access-Control-Expose-Headers: ETag
  ```

  报 `CORSResponse: CORS is not enabled for this bucket` 表示未配置 CORS。
- 处理：媒体桶 CORS 加入来源 `https://hs.beargod.cool`，Methods 为 `GET`、`POST`、`PUT`、`DELETE`、`HEAD`，Headers 为 `*`，Expose `ETag`，开启返回 `Vary: Origin`。本地联调端口同时加入来源。
- 上传中途暂停、恢复或刷新续传失败时，确认镜像包含提交 `28dda63` 之后的代码，并确认浏览器未禁用 IndexedDB（隐私模式）。

### 浏览器上传被拒：`magic_mismatch`、`content_type_mismatch` 或 `size_mismatch`

- 服务端在 `/complete` 用 `HeadObject` 复核大小与 content-type，并用前 16 字节检查 magic bytes。
- `magic_mismatch`：文件真实内容与申报类型不符（例如把 HTML 改名为 `.jpg`）。重新选择扩展名与类型一致的原文件。
- 400 与 409 响应结构为 `{"error":{"code":...,"message":...}}`；`message` 为英文，前端按 `code` 映射中文提示。

## API、CORS 与浏览器

### 浏览器报跨域、预检失败或 Cookie 不发送

- 后端 CORS 只允许精确的 `[http].web_origin`（默认 `https://hs.beargod.cool`，不带结尾斜杠），并允许 credentials。
- 验证：

  ```bash
  curl -sS -i -X OPTIONS https://hs-api.beargod.cool/api/auth/login \
    -H 'Origin: https://hs.beargod.cool' \
    -H 'Access-Control-Request-Method: POST' \
    -H 'Access-Control-Request-Headers: content-type'
  ```

  期望状态码 200，返回 `Access-Control-Allow-Origin: https://hs.beargod.cool` 与 `Access-Control-Allow-Credentials: true`。
- 前端域名变更：修改 `deploy/home-storage.toml` 的 `[http].web_origin`，先执行 `docker compose run --rm -T app config check`，再执行 `docker compose up -d app` 重建容器；同时把新 Origin 加入媒体桶 CORS；前端使用对应的 `VITE_API_BASE` 重新构建。
- 前端域名从 `*.beargod.cool` 改到不同注册域时，Cookie 的 `SameSite=Lax` 失效，必须重新评估会话方案。
- 前端请求必须带 `credentials: 'include'`（代码已处理）；`VITE_API_BASE` 是构建时注入变量，修改后重新构建并上传。

### 登录返回 429 `rate_limited`

- 同一客户端 key 每 60 秒最多 10 次登录；连续失败 5 次后指数退避（1 秒起，上限 30 秒），成功登录清零；不锁账户。响应 `message` 为英文 `too many attempts, retry in N seconds`，前端显示中文提示。
- 家人共用同一出口 IP 时可能触发；稍后重试。限流状态保存在进程内存，重启 app 清空。
- key 取 `X-Forwarded-For` 第一项；宿主机反向代理在客户端自带值后追加（未覆盖）时，客户端伪造 XFF 即可绕过限流，见 [operations.md](./operations.md#客户端-ip-与限流)。

### 前端 404、白屏或资源加载失败

- `index.html` 引用的 `assets/index-<hash>.js` 必须位于 OSS Web 桶根目录的 `assets/` 下；发布顺序为先传 `assets/`，再传 `index.html`。
- 浏览器拿到旧入口时，确认 `/` 与 `/index.html` 的缓存规则为不缓存，必要时在 ESA 刷新缓存。
- 打开 DevTools 检查 `VITE_API_BASE` 是否指向 `https://hs-api.beargod.cool`；本地开发误用的 base 会导致请求 404。
- 证书错误：`*.beargod.cool` 不覆盖根 `beargod.cool` 与二级子域；确认访问的域名是 `hs.beargod.cool`。
- 无压缩：ESA 只压缩约 1 KB–10 MB 的文本类文件，`index.html` 约 406 字节不压缩；确认资源类型为 JS 或 CSS，且源站未返回 `Content-Encoding` 或 `cache-control: no-transform`。

## ECS、宿主机反向代理与 Docker

### `config check` 或启动时报配置错误

- 先执行校验：`cd /opt/home-storage && docker compose run --rm -T app config check`（或 `home_storage --config <路径> config check`），一次性列出配置文件与环境变量的全部问题。
- `failed to read config file`：确认 `/opt/home-storage/deploy/home-storage.toml` 已从模板复制；compose 把它挂载到容器内 `/etc/home-storage/config.toml`；手动指定路径时检查 `--config`。
- `failed to parse config file`：TOML 语法错误或写入未知字段（拼错键也会报错）；按 [deploy.md](./deploy.md#配置文件) 的字段表核对。
- `missing required environment variables`：`deploy/home-storage.env` 缺少 `HS_OSS_ACCESS_KEY_ID`、`HS_OSS_ACCESS_KEY_SECRET` 或 `HS_CDN_AUTH_KEY`（空值视为缺失）。
- `server.bind is not a valid listen address` 等字段校验失败：按报错中的字段名修改配置文件，或临时用 `--bind`、`--data-dir`、`--log-level` 覆盖排查。

### `docker compose up -d` 后 API 公网地址不通或返回 502

- 原因：宿主机未配置反向代理，未把 `https://hs-api.beargod.cool` 转发到 `127.0.0.1:8080`，或 app 未启动。
- 排查：

  ```bash
  cd /opt/home-storage
  docker compose ps
  docker compose logs --tail=100 app
  curl -sS http://127.0.0.1:8080/api/healthz   # 期望 {"ok":true}
  sudo ss -ltnp | grep -E ':(443|8080)\b'      # 查看反向代理监听与容器映射
  ```

- 处理：先确认容器健康且 ECS 本机 `127.0.0.1:8080` 可达；再按宿主机所选反向代理工具的文档配置 `hs-api.beargod.cool → 127.0.0.1:8080` 并重载。反向代理与 TLS 配置不在本仓库范围。
- 502 Bad Gateway：app 未启动或上游不是 `127.0.0.1:8080`；检查 `docker compose ps`、`docker compose logs --tail=100 app` 与宿主机反向代理错误日志。
- `docker compose up -d` 报端口冲突：当前仓库只使用 `docker-compose.yml`；检查 `/opt/home-storage` 是否残留旧的 `docker-compose.override.yml`，或宿主机上是否有其他进程占用 8080。

### 宿主机 HTTPS 证书错误或续期后未生效

- API 域名的证书申请、替换、校验与重载由宿主机侧负责；本仓库不提供证书文件与续期脚本。
- 先确认 `curl -sS http://127.0.0.1:8080/api/healthz` 正常，再按宿主机反向代理与 TLS 工具的方式检查证书链与重载；用 `openssl s_client -connect hs-api.beargod.cool:443 -servername hs-api.beargod.cool` 辅助排查。

### SSH 报 `Permission denied (publickey,password)`

- 公钥未写入目标用户的 `~/.ssh/authorized_keys`，或目录与文件权限不是 `700` 与 `600`。
- 在本机可登录的账号下追加公钥并修正权限；该问题与应用无关。

## 备份、恢复与媒体域验收

### `backup` 失败

- 检查 `docker compose logs` 或 `docker compose run --rm -T app backup` 的输出。
- 常见原因：`deploy/home-storage.toml` 缺少 OSS 桶配置或路径错误；`deploy/home-storage.env` 缺少 OSS 凭证；RAM 用户缺少 `backups/db/` 的 `PutObject`；数据目录权限或空间不足（需可写 `/var/lib/home-storage`，宿主属主 `10001:10001`）。
- 先执行 `docker compose run --rm -T app config check` 排除配置与密钥问题。
- 成功后确认 OSS 的 `backups/db/db-YYYYMMDD.sqlite` 存在且大小非零；文件名按 UTC 日期。

### 恢复后启动失败或数据异常

- 确认恢复前已执行 `docker compose stop app`；旧 `home_storage.db-wal` 与 `home_storage.db-shm` 已删除，旧 WAL 会与新快照不一致。
- 文件属主与权限为 `10001:10001` 与 `600`；用 `sudo sqlite3 ... 'PRAGMA integrity_check;'` 验证输出为 `ok`。
- 恢复更老版本快照时，启动自动执行缺失迁移；新二进制与旧库异常时，用升级前备份重新恢复。

### `verify_media_domain.py` 检查失败

| 失败项 | 常见原因 | 处理 |
|---|---|---|
| `signed-get` 403 | `CDN_AUTH_KEY` 与 ESA 边缘函数 `PRIVATE_KEY` 不一致；URI 编码或 TTL 错误 | 同步密钥，确认 `HS_CDN_AUTH_KEY` 与函数一致；先执行 `selftest` |
| `edge-header` 缺少 `X-Site-Cache-Status` | DNS 未走 ESA 或记录未开启代理加速 | 检查 `media-home-storage.beargod.cool` 记录与 ESA 代理开关 |
| `edge-header` 缓存时长小于 1 天 | 缓存规则 `media-cache-30d` 未命中该主机 | 检查规则条件与优先级 |
| `cache-hit` 四次均非 HIT | 规则未生效，或源站返回不缓存标头 | 检查缓存规则与 `Cache-Control` |
| `cache-key` 更换签名后未 HIT | 签名参数进入缓存键（函数未剥掉 `auth_key`） | 修改边缘函数剥掉 `auth_key` 后回源 |
| `range` 返回 200 而非 206 | 边缘函数 `fetch(cleanUrl)` 丢失原请求头 | 转发 `request.headers`（含 `Range`） |

### 媒体链接受 `HS_CDN_AUTH_KEY` 轮换影响

- 更换密钥会使所有已签发 URL 立即失效（最长 12 小时窗口）；按 [operations.md](./operations.md#密钥与凭据轮换) 同时更新 ESA 函数与环境变量，再执行 `verify_media_domain.py check` 复验。

## 旧镜像已修复问题

ACR `latest` 镜像早于以下提交时，重新构建并拉取即可：

| 现象 | 修复提交 | 说明 |
|---|---|---|
| 时间线一直显示「正在加载…」 | `0703bab` | StrictMode 或切换标签时旧请求把 loading 卡死 |
| 页面没有入口进入多选批量操作 | `2d988ff` | 增加「多选」按钮 |
| 暂停后继续或刷新续传失败 | `28dda63` | checkpoint 缺少 `file`、`name` 与后端上传 id；旧取消回调覆盖新状态 |
| 真桶 403 或分片拉取 host 错误 | `7ced374` | OSS 改为虚拟主机风格；ali-oss region 加 `oss-` 前缀 |
| 浏览器 CORS 调用 API 失败 | `b2e2d97` | 后端新增 CORS 白名单 |
| ACR 构建拉取 dockerfile 前端超时 | `5905aca` | 移除 Dockerfile `# syntax` 指令 |
| 执行 `config check` 直接启动服务 | `94aa490` | 旧镜像没有 clap 子命令且配置来自环境变量；升级后使用 TOML 配置 |
