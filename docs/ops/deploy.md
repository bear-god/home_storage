# 首次部署

本页描述从零到上线的部署步骤，对应生产主路径：阿里云 ACR 个人版构建镜像、Arch Linux ECS 上的 Docker 容器、OSS 与 ESA 前端。反向代理与 TLS 由宿主机负责。前端静态站点见 [frontend-oss-esa.md](./frontend-oss-esa.md)；上线后的生产事实见 [production.md](./production.md)。

涉及控制台的操作给出中文菜单路径与参数；真实值替换 `<>` 占位符，约定见 [README.md](./README.md#占位符约定)。

## 准备清单

- 一台 ECS：Arch Linux，至少 1 核 2G，有公网 IP；安全组入方向放行 `22`（限制为管理 IP）、`80`、`443`，禁止放行 `8080`。
- 域名在阿里云解析 DNS（本页示例域名 `beargod.cool` 及子域 `hs`、`hs-api`；中国内地 ESA 加速需要 ICP 备案）。
- 一个可用的阿里云 ACR 个人版实例。
- 一个 OSS 私有桶作为媒体桶（`<MEDIA_BUCKET>`，与 ECS 同地域 `cn-chengdu`）。
- 阿里云 ESA 站点 `beargod.cool` 已接入。免费版只允许 1 个站点，不支持单独接入子域名站点。
- 宿主机侧的反向代理与 HTTPS 方案（工具、证书与续期由宿主机决定）。
- 一个 RAM 用户的 AccessKey，不使用主账号 AccessKey。

## 云资源准备

### 域名解析

- `hs-api.beargod.cool` → A 记录指向 ECS 公网 IP `<ECS-IP>`。
- `hs.beargod.cool` → 复用 ESA 站点 `beargod.cool`，在站点内添加 `hs` 记录并开启代理，见 [frontend-oss-esa.md](./frontend-oss-esa.md#复用-esa-站点)。

`hs-api.beargod.cool` 的反向代理与 TLS 由宿主机负责；宿主机必须把 `https://hs-api.beargod.cool` 转发到 `127.0.0.1:8080`，并正确传递客户端 IP。

`hs.beargod.cool` 使用 ESA 的 `*.beargod.cool` 免费边缘证书，无需单独申请或上传。

### 媒体桶与 ESA 媒体域

桶与媒体域已存在时跳过本步。从零创建时：

- OSS 桶 `<MEDIA_BUCKET>`：地域 `cn-chengdu`，权限**私有**，禁止开启公共读。
- 桶 CORS 规则（浏览器直传必需）：
  - 来源：`https://hs.beargod.cool`；本地联调额外加入 `http://localhost:5173`、`http://127.0.0.1:5173`
  - Methods：`GET`、`POST`、`PUT`、`DELETE`、`HEAD`
  - 允许 Headers：`*`，或至少 `Content-Type`、`x-oss-*`
  - 暴露 Headers：`ETag`（必须）
  - 返回 `Vary: Origin`：开启
  - 缓存时间：600 秒
- 生命周期规则：配置 `AbortIncompleteMultipartUpload` 清理中断分片；按需配置 `backups/db/` 保留策略（例如保留 14 份）。
- 媒体读链路由 ESA 边缘函数实现 Type A 鉴权：
  - 在 ESA 站点 `beargod.cool` 下添加 `media-home-storage.beargod.cool` 记录，源站选择私有 OSS（STS 临时令牌回源），走 HTTPS。
  - 缓存规则 `media-cache-30d`：缓存 30 天，忽略源站缓存策略；边缘函数剥掉 `auth_key` 后回源，签名参数不进缓存键。
  - 边缘函数路由 `media-auth-media` 绑定边缘函数 `media-auth-a`，算法为 `md5(URI-ts-rand-uid-PrivateKey)`；URI 取编码后的 pathname，`uid=0`，`TTL=43200` 秒；校验通过后剥掉 `auth_key` 并转发原请求头（含 `Range`）。
  - 验收脚本见[媒体域验收](#媒体域验收)。

### RAM 用户与 STS 角色

使用主账号在 RAM 控制台创建：

1. RAM 用户 `home-storage-app`（勾选「使用永久 AccessKey 访问」），保存 AccessKey ID 与 Secret（只显示一次），挂载自定义策略：

   ```json
   {
     "Version": "1",
     "Statement": [
       {
         "Effect": "Allow",
         "Action": [
           "oss:ListObjects",
           "oss:GetObject",
           "oss:PutObject",
           "oss:DeleteObject",
           "oss:AbortMultipartUpload",
           "oss:ListParts"
         ],
         "Resource": [
           "acs:oss:*:*:<MEDIA_BUCKET>",
           "acs:oss:*:*:<MEDIA_BUCKET>/*"
         ]
       },
       {
         "Effect": "Allow",
         "Action": "sts:AssumeRole",
         "Resource": "acs:ram::<账号ID>:role/home-storage-uploader"
       }
     ]
   }
   ```

2. RAM 角色 `home-storage-uploader`（只用于 >100 MiB 分片上传的浏览器临时凭证）：
   - 信任策略允许 `home-storage-app` 扮演：

     ```json
     {
       "Version": "1",
       "Statement": [
         {
           "Effect": "Allow",
           "Principal": {
             "RAM": ["acs:ram::<账号ID>:user/home-storage-app"]
           },
           "Action": "sts:AssumeRole"
         }
       ]
     }
     ```

   - 权限策略只允许写 `originals/*` 与 `thumbs/*`：

     ```json
     {
       "Version": "1",
       "Statement": [
         {
           "Effect": "Allow",
           "Action": [
             "oss:PutObject",
             "oss:AbortMultipartUpload",
             "oss:ListParts"
           ],
           "Resource": [
             "acs:oss:*:*:<MEDIA_BUCKET>/originals/*",
             "acs:oss:*:*:<MEDIA_BUCKET>/thumbs/*"
           ]
         }
       ]
     }
     ```

3. 把角色 ARN（`acs:ram::<账号ID>:role/home-storage-uploader`）填入 `deploy/home-storage.toml` 的 `[sts].role_arn`。`[sts]` 整段可选；不配置 STS 时 ≤100 MiB 的 PostObject 上传可用，>100 MiB 分片上传不可用。写了 `[sts]` 但 `role_arn` 为空时，启动与 `config check` 明确报错。

## ACR 镜像仓库与构建

1. 进入阿里云**容器镜像服务 ACR 控制台** → **实例列表** → **个人版**，创建个人版实例，地域选 `cn-chengdu`。个人版仅个人实名认证的主账号可建，同一账号所有地域最多 1 个个人版实例，无 OpenAPI；企业实名账号必须使用企业版或改用其他镜像仓库与本地构建方案。
2. 个人版实例内：**仓库管理 → 命名空间** 创建 `<命名空间>`；**镜像仓库** 创建私有仓库 `home-storage`。
3. 在仓库创建向导或代码源里绑定 GitHub 账号与 `bear-god/home_storage` 仓库，设置：
   - 代码变更自动构建镜像：开启。
   - 海外机器构建：开启；Dockerfile 从 Docker Hub 拉取 `rust:1-bookworm` 与 `debian:bookworm-slim`，内地构建机常超时。
   - 不使用缓存：默认关闭。
4. 构建规则：类型 `Branch`、分支 `main`、构建上下文目录 `/`、Dockerfile 文件名 `Dockerfile`、镜像版本 `latest`。
5. 点击「立即构建」，在日志确认 commit 为最新 `main` 且构建成功；到**镜像版本**复制镜像地址 `<ACR实例域名>/<命名空间>/home-storage:latest`。
6. 在 ECS 上登录，密码为 ACR 控制台「访问凭证 → 设置固定密码」：

   ```bash
   docker login --username=<ACR登录名> <ACR实例域名>
   ```

当前 Dockerfile 不含 `# syntax=` 指令；CI 的 `docker` job 只构建验证，不推送 ACR，线上镜像由 ACR 构建规则产出。

## ECS 初始化

### Docker 与 compose

```bash
sudo pacman -Syu --noconfirm
sudo pacman -S --needed --noconfirm docker docker-compose
sudo systemctl enable --now docker
sudo usermod -aG docker beargod   # 替换为实际登录用户
```

重新登录 SSH 或执行 `newgrp docker` 后验证：

```bash
docker --version
docker compose version
docker info >/dev/null && echo docker-ok
```

### 日志轮转与镜像加速

在 ACR 控制台**镜像工具 → 镜像加速器**复制专属加速地址（形如 `https://xxxx.mirror.aliyuncs.com`），写入 `/etc/docker/daemon.json`：

```bash
sudo mkdir -p /etc/docker
sudo tee /etc/docker/daemon.json >/dev/null <<'EOF'
{
  "log-driver": "json-file",
  "log-opts": { "max-size": "10m", "max-file": "3" },
  "registry-mirrors": ["https://<专属加速器>.mirror.aliyuncs.com"]
}
EOF
sudo systemctl restart docker
docker info | grep -A3 'Registry Mirrors'
```

`/etc/docker/daemon.json` 已有内容时，先查看并合并字段后写入。ECS 只从 ACR 拉取 `app` 镜像；拉取 Docker Hub 公开镜像需要镜像加速器，否则可能出现 `context deadline exceeded`。

### 数据目录与部署目录

```bash
sudo mkdir -p /data/home-storage
sudo chown -R 10001:10001 /data/home-storage

sudo mkdir -p /opt/home-storage
sudo chown -R beargod:beargod /opt/home-storage
```

把仓库部署文件放到 `/opt/home-storage`（`git clone https://github.com/bear-god/home_storage.git /opt/home-storage`，或只复制 `docker-compose.yml`、`deploy/`、`scripts/`）。仓库文件与运行时配置分离：`deploy/home-storage.toml`、`deploy/home-storage.env`、`.env` 与 `certs/` 只存在于服务器本地，禁止写入仓库。反向代理配置、TLS 证书与私钥由宿主机侧管理，禁止放进仓库目录。

## 配置文件与环境变量

配置分两层：非敏感配置放在 TOML 配置文件，密钥只通过环境变量提供。配置文件默认位置为 `/etc/home-storage/config.toml`，全局参数 `--config <路径>`（或 `-c`）可指定其他路径；容器内由 compose 把 `deploy/home-storage.toml` 只读挂载到默认位置。

### 配置文件

从模板复制后修改；或在有二进制文件的机器上执行 `home_storage config init --config <路径> --env <路径>` 生成默认配置与环境变量模板（`--env` 可省略；目标文件已存在时拒绝写入，`--force` 才覆盖；Unix 下环境变量文件权限为 `0600`）：

```bash
cd /opt/home-storage
cp deploy/home-storage.toml.example deploy/home-storage.toml
$EDITOR deploy/home-storage.toml
```

`deploy/home-storage.toml` 已列入 `.gitignore`；文件内禁止写入任何密钥。

| 配置项 | 必填 | 默认值 | 作用 / 易错点 |
|---|---|---|---|
| `[server].bind` | 否 | `0.0.0.0:8080` | 服务监听地址；容器内保持 `0.0.0.0:8080` |
| `[server].data_dir` | 否 | `data`（容器部署需改为 `/var/lib/home-storage`） | SQLite 与临时快照目录；对应挂载到宿主 `/data/home-storage` |
| `[server].log_level` | 否 | `info` | tracing 日志过滤表达式（`debug` 排查签名与请求） |
| `[oss].bucket` | 是 | — | 媒体 OSS 桶名（线上 `media-home-storage`） |
| `[oss].endpoint` | 是 | — | 浏览器直传用的桶域名，形如 `https://<bucket>.oss-<region>.aliyuncs.com` |
| `[oss].api_endpoint` | 否 | `https://oss-<region>.aliyuncs.com` | 服务端调用 OSS REST API 的区域级 endpoint |
| `[oss].region` | 是 | — | 标准地域 ID（如 `cn-chengdu`）；签名 scope 使用该值，前端换算成 `oss-cn-chengdu` 传给 ali-oss |
| `[media].host` | 否 | `media-home-storage.beargod.cool` | 拼接媒体签名 URL 的域名 |
| `[http].web_origin` | 否 | `https://hs.beargod.cool` | API CORS 白名单（精确 Origin，不带结尾斜杠）；更换前端域名时修改此处 |
| `[sts].role_arn` | 否 | 未设置 | 分片上传角色 ARN；不需要时删除整个 `[sts]` 段，写了但为空会校验失败 |
| `[sts].endpoint` | 否 | `https://sts.aliyuncs.com` | STS endpoint |
| `[sts].session_name` | 否 | `home-storage` | STS 会话名 |

配置文件解析拒绝未知字段；空的 `[http].web_origin` 会被校验拒绝，不回退默认值。

### 命令行覆盖与配置检查

易变的运行参数通过全局命令行参数覆盖配置文件，参数放在子命令前后均可：

| 命令行参数 | 覆盖项 |
|---|---|
| `--config <PATH>` / `-c <PATH>` | 配置文件路径（默认 `/etc/home-storage/config.toml`） |
| `--bind <ADDR>` | `[server].bind` |
| `--data-dir <DIR>` | `[server].data_dir` |
| `--log-level <LEVEL>` | `[server].log_level` |

`config check` 检查配置文件与必需环境变量，类似 `nginx -t`，不修改任何状态；通过返回 0，失败返回 1 并列出全部问题：

```bash
# 在 ECS 上（compose 注入 env_file 并挂载配置）
docker compose run --rm -T app config check

# 或直接指定配置文件
home_storage --config /opt/home-storage/deploy/home-storage.toml config check
```

### 敏感环境变量

从模板复制后填写，或由 `home_storage config init --env <路径>` 生成空白模板后填写；`deploy/home-storage.env` 不进仓库：

```bash
cd /opt/home-storage
cp deploy/home-storage.env.example deploy/home-storage.env
chmod 600 deploy/home-storage.env
$EDITOR deploy/home-storage.env
```

| 变量 | 必填 | 作用 / 易错点 |
|---|---|---|
| `HS_OSS_ACCESS_KEY_ID` | 是 | RAM 用户 AccessKey ID |
| `HS_OSS_ACCESS_KEY_SECRET` | 是 | RAM 用户 AccessKey Secret |
| `HS_CDN_AUTH_KEY` | 是 | 媒体域 Type A 鉴权 Key，与 ESA 边缘函数里的 `PRIVATE_KEY` 保持一致；轮换时两边同时修改 |

三项缺失或为空时，启动与 `config check` 一次性列出并退出；其他非敏感配置从配置文件读取。

### Compose 变量

```bash
cat > /opt/home-storage/.env <<'EOF'
HS_IMAGE=<ACR实例域名>/<命名空间>/home-storage:latest
HS_HOST_DATA_DIR=/data/home-storage
EOF
chmod 600 /opt/home-storage/.env
```

| 变量 | 作用 |
|---|---|
| `HS_IMAGE` | 必填；ACR 镜像完整地址（当前 tag 为 `latest`） |
| `HS_HOST_DATA_DIR` | 宿主数据目录挂载到容器 `/var/lib/home-storage`，即 `/data/home-storage` |

### 前端构建变量

- `VITE_API_BASE=https://hs-api.beargod.cool`：构建时注入前端产物，在 `npm run build` 时传入，属于构建变量。本地开发留空，走 Vite `/api` 代理；详见 [frontend-oss-esa.md](./frontend-oss-esa.md)。

### 测试与验收脚本变量

- `HS_TEST_OSS=1 HS_TEST_CONFIG=/opt/home-storage/deploy/home-storage.toml cargo test -- --ignored`：真桶无害连通测试；需要有效配置文件与 `HS_OSS_ACCESS_KEY_ID`、`HS_OSS_ACCESS_KEY_SECRET`，`HS_TEST_CONFIG` 未设置时使用默认配置路径。
- `CDN_AUTH_KEY=<HS_CDN_AUTH_KEY> python3 scripts/verify_media_domain.py check --object probes/cdn-probe.jpg`：媒体域验收（可选 `CDN_MEDIA_HOST`、`CDN_TEST_OBJECT`、`CDN_AUTH_TTL`）。

## 宿主机反向代理与 HTTPS

本仓库不提供反向代理配置，也不管理 TLS 证书。宿主机选择的任意反向代理与 TLS 工具必须满足：

- 对外提供 `https://hs-api.beargod.cool`，并把请求转发到 `127.0.0.1:8080`。
- 保留原始 `Host`，把真实客户端 IP **覆盖**写入 `X-Forwarded-For`；追加写法会让客户端伪造限流 key，见 [operations.md](./operations.md#客户端-ip-与限流)。
- 不对外放行 8080；TLS 证书的申请、续期、配置校验与重载由宿主机侧负责。

验证转发：

```bash
curl -sS http://127.0.0.1:8080/api/healthz
curl -sS https://hs-api.beargod.cool/api/healthz
```

`/opt/home-storage` 下遗留的旧 `docker-compose.override.yml` 必须删除；当前 compose 只使用 `docker-compose.yml`。

## 启动后端

```bash
cd /opt/home-storage
docker login --username=<ACR登录名> <ACR实例域名>
docker compose pull
docker compose run --rm -T app config check
docker compose up -d
docker compose ps
docker compose logs --tail=50 app
curl -sS http://127.0.0.1:8080/api/healthz
curl -sS https://hs-api.beargod.cool/api/healthz
```

期望结果：

- `docker compose run --rm -T app config check` 输出 `Config check passed: ...`。
- `docker compose ps` 只有 `app` 容器，状态为 `healthy` 或 `health: starting`。
- 两个 healthz 均返回 `{"ok":true}`（公网地址需要先完成[宿主机反向代理与 HTTPS](#宿主机反向代理与-https)）。

创建第一个管理员（库里已有成员时拒绝）：

```bash
cd /opt/home-storage
docker compose run --rm -i app admin create --username <用户名> --password-stdin
# 输入密码后回车；密码不回显
```

## 媒体域验收

```bash
python3 scripts/verify_media_domain.py selftest
CDN_AUTH_KEY=<HS_CDN_AUTH_KEY> python3 scripts/verify_media_domain.py check --object probes/cdn-probe.jpg
```

脚本只读，不修改云端配置；`CDN_AUTH_KEY` 与边缘函数里的 `PRIVATE_KEY` 是同一份值（即 `HS_CDN_AUTH_KEY`）。详细参数见 `scripts/verify_media_domain.py` 文件头注释。

## 上线验收

部署前端（见 [frontend-oss-esa.md](./frontend-oss-esa.md)）后逐项验证：

```bash
# API 健康检查
curl -sS https://hs-api.beargod.cool/api/healthz

# CORS 预检
curl -sS -i -X OPTIONS https://hs-api.beargod.cool/api/auth/login \
  -H 'Origin: https://hs.beargod.cool' \
  -H 'Access-Control-Request-Method: POST' \
  -H 'Access-Control-Request-Headers: content-type' | grep -i 'access-control'

# 真实桶无害连通测试（在仓库目录）
set -a; . /opt/home-storage/deploy/home-storage.env; set +a
HS_TEST_OSS=1 HS_TEST_CONFIG=/opt/home-storage/deploy/home-storage.toml cargo test --locked -- --ignored

# 备份
cd /opt/home-storage
docker compose run --rm -T app backup
```

浏览器验收：

- [ ] 打开 `https://hs.beargod.cool`，无混合内容或证书错误。
- [ ] 登录成功；刷新后保持会话；退出后 `/api/auth/me` 返回 401。
- [ ] 上传一张小照片，OSS 桶出现对象，时间线显示图片与缩略图。
- [ ] 配置了 STS 角色时，上传 >100 MiB 文件走 STS 分片并完成。
- [ ] 时间线按月分组、点击查看详情、删除、回收站恢复、管理员彻底删除均可用。

## 常见问题

报错处理见 [troubleshooting.md](./troubleshooting.md)；后续运维、备份恢复、ESA 证书与回滚见 [operations.md](./operations.md)。
