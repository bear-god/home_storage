# 首次部署（从零到上线）

按本仓库当前的生产主路径：**阿里云 ACR 个人版构建镜像 + Arch Linux ECS + 宿主机 nginx + OSS/ESA 前端**。
前端静态站点单独见 [frontend-oss-esa.md](frontend-oss-esa.md)；上线后的当前状态见 [production.md](production.md)。

> 假设你会基本的 Linux/SSH 操作，但不熟悉阿里云控制台。涉及控制台的地方写中文菜单路径与参数，
> 能命令行的给命令；每步后附验证。真实值请替换 `<>` 占位符（约定见 [README.md](README.md#占位符约定)）。

## 0. 准备清单

- [ ] 一台 ECS（建议 Arch Linux，至少 1 核 2G；有公网 IP；安全组入方向放行 `22`（限自己 IP）、`80`、`443`，**不要**放行 `8080`）
- [ ] 域名在阿里云解析 DNS（本文示例用 `beargod.cool` 及子域 `hs`、`hs-api`；有中国内地 ESA 加速时需要 ICP 备案）
- [ ] 一个可用的阿里云 ACR 个人版实例（或企业版仓库，命令相同但登录方式按控制台）
- [ ] 对象存储 OSS 媒体桶（`<MEDIA_BUCKET>`，建议与 ECS 同地域 `cn-chengdu`，私有）
- [ ] 阿里云 ESA（`beargod.cool` 站点已接入；免费版只允许 1 个站点，不能单独接入子域名站点）
- [ ] 可申请免费 SSL 证书（阿里云数字证书管理服务）
- [ ] 一个用于程序的 RAM 用户及其 AccessKey（不要用主账号 AccessKey）

## 1. 一次性云资源准备

### 1.1 域名解析与 API 证书

- `hs-api.beargod.cool` → A 记录指向 ECS 公网 IP `<ECS-IP>`
- `hs.beargod.cool` → 复用 ESA 站点 `beargod.cool`，在站点内添加 `hs` 记录并开启代理（详见 [frontend-oss-esa.md](frontend-oss-esa.md)）

在阿里云证书管理服务为 `hs-api.beargod.cool` 申请免费 DV 证书：
- 下载 Nginx 格式，把 `.pem` 重命名为 `fullchain.pem`，`.key` 重命名为 `privkey.pem`
- 后面放到 ECS `/opt/home-storage/certs/api/fullchain.pem` 与 `privkey.pem`
- 免费证书 **90 天有效**，到期前手工续期（见 [operations.md](operations.md#证书续期)）

> `hs.beargod.cool` 的前端证书使用 ESA 的 `*.beargod.cool` 免费边缘证书即可，不用另外申请/上传。

### 1.2 媒体 OSS 桶与 ESA 媒体域

如果桶和媒体域已经存在（生产环境已存在），跳到下一步；从零创建时要点：

- OSS 桶 `<MEDIA_BUCKET>`：地域 `cn-chengdu`，**私有**，不要开公共读
- 桶 CORS 规则（浏览器直传必需）：
  - 来源：`https://hs.beargod.cool`（本地联调再加 `http://localhost:5173`、`http://127.0.0.1:5173`）
  - Methods：`GET`、`POST`、`PUT`、`DELETE`、`HEAD`
  - 允许 Headers：`*`（或至少 `Content-Type`、`x-oss-*`）
  - **暴露 Headers：`ETag`**（必须）
  - 返回 `Vary: Origin`：勾选
  - 缓存时间：600 秒
- 生命周期规则：配置 `AbortIncompleteMultipartUpload`（清理中断分片），并按需配置 `backups/db/` 保留（例如 14 份）
- 媒体读链路（完整决定性说明见 [ADR-0005](../adr/0005-媒体读链路改由-esa-边缘函数实现.md)）：
  - 在 ESA 站点 `beargod.cool` 下添加 `media-home-storage.beargod.cool` 记录，源站选私有 OSS（STS 临时令牌回源），走 HTTPS
  - 缓存规则 `media-cache-30d`：30 天、忽略源站缓存策略；边缘函数剥掉 `auth_key` 后回源，签名参数不进缓存键
  - 边缘函数路由 `media-auth-media` 绑定边缘函数 `media-auth-a`，实现 Type A：
    `md5(URI-ts-rand-uid-PrivateKey)`，URI 取编码后的 pathname，`uid=0`，`TTL=43200` 秒；
    校验通过后**剥掉 `auth_key` 并转发原请求头（含 `Range`）**
  - 验收：
    ```bash
    python3 scripts/verify_media_domain.py selftest
    CDN_AUTH_KEY=<HS_CDN_AUTH_KEY> python3 scripts/verify_media_domain.py check --object probes/cdn-probe.jpg
    ```
    说明：脚本只读不改云端配置；`CDN_AUTH_KEY` 与边缘函数里的 `PRIVATE_KEY` 是同一份（即 `HS_CDN_AUTH_KEY`）。
    详细参数见 `scripts/verify_media_domain.py` 文件头注释。

### 1.3 RAM 用户与 STS 角色

使用主账号在 RAM 控制台创建：

1. **RAM 用户** `home-storage-app`（只勾选「使用永久 AccessKey 访问」），保存 AccessKey ID/Secret（只显示一次）。给它挂自定义策略：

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

2. **RAM 角色** `home-storage-uploader`（只用于 >100 MiB 分片上传的浏览器临时凭证）：
   - 信任策略允许 `home-storage-app` 用户扮演：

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

3. 把角色 ARN（`acs:ram::<账号ID>:role/home-storage-uploader`）填入服务端 `HS_STS_ROLE_ARN`。
   不配置 STS 时 ≤100 MiB 的 PostObject 上传仍然可用，但 >100 MiB 分片上传不可用。

> 注：当前后端 `config.rs` 对 `HS_STS_ROLE_ARN` 的判断是「环境变量存在即已配置」，
> 留空字符串会被当成已配置并导致分片请求报内部错误；不需要分片上传时请**删除整行**（不要留空值）。

## 2. ACR 镜像仓库与构建

1. 进入阿里云 **容器镜像服务 ACR 控制台** → **实例列表** → 页面上的**个人版**区域 → 创建个人版实例（地域选 `cn-chengdu`）。
   - 个人版限制：仅个人实名认证的主账号可建；同一账号所有地域最多 1 个个人版实例；无 OpenAPI。
   - 企业实名账号只能用企业版，或有别的镜像仓库/本机构建方案代替。
2. 个人版实例内：**仓库管理 → 命名空间** 创建 `<命名空间>`；**镜像仓库** 创建私有仓库 `home-storage`。
3. 在仓库创建向导 / 代码源里绑定 GitHub 账号与 `bear-god/home_storage` 仓库；设置构建设置：
   - **代码变更自动构建镜像**：建议开
   - **海外机器构建**：**开启**（本 Dockerfile 需要从 Docker Hub 拉 `rust:1-bookworm`、`debian:bookworm-slim`，内地构建机常超时）
   - **不使用缓存**：默认关闭
4. **构建规则**：类型 `Branch`、分支 `main`、构建上下文目录 `/`、Dockerfile 文件名 `Dockerfile`、镜像版本 `latest`。
5. 点击「立即构建」，在日志确认 commit 为最新 main 且成功；然后到 **镜像版本** 复制镜像地址：
   `<ACR实例域名>/<命名空间>/home-storage:latest`
6. 在 ECS 上登录（密码为 ACR 控制台「访问凭证 → 设置固定密码」，不是阿里云账号密码）：
   ```bash
   docker login --username=<ACR登录名> <ACR实例域名>
   ```
   （后面 `docker compose pull` 会用到。）

> 说明：仓库曾因 Dockerfile 第一行 `# syntax=docker/dockerfile:1` 触发构建机拉取 `docker/dockerfile:1`；
> 该行已移除（当前 Dockerfile 无此依赖）。CI 的 `docker` job 只构建验证、不推 ACR，线上镜像由 ACR 构建规则产出。

## 3. ECS 初始化（Arch Linux）

### 3.1 Docker 与 compose

```bash
sudo pacman -Syu --noconfirm
sudo pacman -S --needed --noconfirm docker docker-compose
sudo systemctl enable --now docker
sudo usermod -aG docker beargod   # 换成你的登录用户
```

重新登录 SSH（或 `newgrp docker`）后：

```bash
docker --version
docker compose version
docker info >/dev/null && echo docker-ok
```

### 3.2 日志轮转 + 镜像加速（合并成一个 `daemon.json`）

在 ACR 控制台 **镜像工具 → 镜像加速器** 复制专属加速地址（形如 `https://xxxx.mirror.aliyuncs.com`），然后：

```bash
sudo mkdir -p /etc/docker
sudo tee /etc/docker/daemon.json >/dev/null <<'EOF'
{
  "log-driver": "json-file",
  "log-opts": { "max-size": "10m", "max-file": "3" },
  "registry-mirrors": ["https://<你的专属加速器>.mirror.aliyuncs.com"]
}
EOF
sudo systemctl restart docker
docker info | grep -A3 'Registry Mirrors'
```

> 如果 `/etc/docker/daemon.json` 已有内容，先 `cat` 后合并字段，不要直接覆盖。
> 镜像加速器用于拉取 Docker Hub 的公开镜像（例如 `caddy:2-alpine`，如果使用 Caddy 备选方案时需要）；
> 不配时 `caddy:2-alpine` 拉取会 `context deadline exceeded`。

### 3.3 数据目录与部署目录

```bash
sudo mkdir -p /data/home-storage
sudo chown -R 10001:10001 /data/home-storage

sudo mkdir -p /opt/home-storage
sudo chown -R beargod:beargod /opt/home-storage
```

把仓库部署文件放到 `/opt/home-storage`（`git clone https://github.com/bear-god/home_storage.git /opt/home-storage`
或只拷贝 `docker-compose.yml`、`deploy/`、`scripts/`）。

API 证书放到：

```
/opt/home-storage/certs/api/fullchain.pem
/opt/home-storage/certs/api/privkey.pem
```

权限：

```bash
sudo chown -R beargod:beargod /opt/home-storage/certs
chmod 600 /opt/home-storage/certs/api/privkey.pem
```

## 4. 环境变量参考

### 4.1 服务端环境变量（`deploy/home-storage.env`）

从模板复制后填写（`deploy/home-storage.env` 不进仓库）：

```bash
cd /opt/home-storage
cp deploy/home-storage.env.example deploy/home-storage.env
chmod 600 deploy/home-storage.env
$EDITOR deploy/home-storage.env
```

| 变量 | 必填 | 默认值 | 作用 / 易错点 |
|---|---|---|---|
| `HS_BIND` | 否 | `0.0.0.0:8080` | 服务监听地址；容器内保持 `0.0.0.0:8080` |
| `HS_DATA_DIR` | 否 | `data` | SQLite 与临时快照目录；compose 模板设为 `/var/lib/home-storage`（挂载到宿主 `/data/home-storage`） |
| `HS_OSS_BUCKET` | **是** | — | 媒体 OSS 桶名（线上 `media-home-storage`） |
| `HS_OSS_ENDPOINT` | **是** | — | 浏览器直传用的桶域名，形如 `https://<bucket>.oss-<region>.aliyuncs.com` |
| `HS_OSS_API_ENDPOINT` | 否 | `https://oss-<region>.aliyuncs.com` | 服务端调用 OSS REST API 的区域级 endpoint |
| `HS_OSS_REGION` | **是** | — | 标准地域 ID（如 `cn-chengdu`）；签名 scope 用这个；前端会换算成 `oss-cn-chengdu` 给 ali-oss |
| `HS_OSS_ACCESS_KEY_ID` | **是** | — | RAM 用户 AccessKey ID |
| `HS_OSS_ACCESS_KEY_SECRET` | **是** | — | RAM 用户 AccessKey Secret |
| `HS_CDN_AUTH_KEY` | **是** | — | 媒体域 Type A 鉴权 Key，必须与 ESA 边缘函数里的 `PRIVATE_KEY` 一致；换它要两边一起改 |
| `HS_MEDIA_HOST` | 否 | `media-home-storage.beargod.cool` | 拼媒体签名 URL 的域名 |
| `HS_WEB_ORIGIN` | 否 | `https://hs.beargod.cool` | API CORS 白名单（精确 Origin、不带结尾斜杠）；换前端域名时改这里 |
| `HS_STS_ROLE_ARN` | 否 | 未设置 | 分片上传角色 ARN；**留空字符串会被当成已配置**，不需要时删除整行 |
| `HS_STS_ENDPOINT` | 否 | `https://sts.aliyuncs.com` | STS 区域/全局 endpoint |
| `HS_STS_SESSION_NAME` | 否 | `home-storage` | STS 会话名 |
| `RUST_LOG` | 否 | `info` | tracing 日志级别（`debug` 可排查签名/请求） |

模板里带 `=空值` 的密钥项在启动时会被判定缺失并退出；6 个必填变量是上面标 **是** 的那几项（另加启动时的可选 STS 陷阱说明见上）。
可选变量只有**完全未设置**时才回退默认值：写成 `HS_WEB_ORIGIN=`、`HS_OSS_API_ENDPOINT=` 这类空串会得到空值而不是默认值
（`HS_WEB_ORIGIN` 为空会让所有浏览器跨源请求匹配不到 CORS）。

### 4.2 Compose 变量（`/opt/home-storage/.env`）

```bash
cat > /opt/home-storage/.env <<'EOF'
HS_IMAGE=<ACR实例域名>/<命名空间>/home-storage:latest
HS_HOST_DATA_DIR=/data/home-storage
HS_CERT_DIR=/opt/home-storage/certs
EOF
chmod 600 /opt/home-storage/.env
```

| 变量 | 作用 |
|---|---|
| `HS_IMAGE` | 必填；ACR 镜像完整地址（当前 tag 为 `latest`） |
| `HS_HOST_DATA_DIR` | 宿主数据目录挂到容器 `/var/lib/home-storage`，即 `/data/home-storage` |
| `HS_CERT_DIR` | 证书目录挂到容器 `/certs`（宿主 nginx 方案下 caddy 已禁用，但 compose 变量保留） |

### 4.3 前端构建变量

- `VITE_API_BASE=https://hs-api.beargod.cool`：**构建时**注入前端产物（`npm run build` 时传入），不是服务端环境变量。
  本地开发留空走 Vite `/api` 代理；详见 [frontend-oss-esa.md](frontend-oss-esa.md)。

### 4.4 测试与验收脚本变量

- `HS_TEST_OSS=1 cargo test -- --ignored`：真桶无害连通测试（需要 `HS_OSS_BUCKET`、`HS_OSS_REGION`、`HS_OSS_ACCESS_KEY_ID`、`HS_OSS_ACCESS_KEY_SECRET`）
- `CDN_AUTH_KEY=<HS_CDN_AUTH_KEY> python3 scripts/verify_media_domain.py check --object probes/cdn-probe.jpg`：媒体域验收（可选 `CDN_MEDIA_HOST`、`CDN_TEST_OBJECT`、`CDN_AUTH_TTL`）

## 5. 配置宿主 nginx（生产主路径）

生产 ECS 上已有 nginx 在服务其他站点（例如 `dr.beargod.cool`），不要停它；也不启动 compose 里的 caddy 容器。

1. 如果 ECS 没有 nginx，先安装：`sudo pacman -S --needed nginx && sudo systemctl enable --now nginx`
2. 复制 compose override（禁用 caddy 服务，把 app 端口仅绑定到本机）：
   ```bash
   cd /opt/home-storage
   cp deploy/docker-compose.host-nginx.override.yml docker-compose.override.yml
   ```
   不要给 `docker compose` 加 `--profile disabled`，否则 caddy 服务会被重新启用并占用 80/443。
3. 放置 nginx 配置：
   ```bash
   sudo cp deploy/nginx-hs-api.conf /etc/nginx/conf.d/hs-api.conf
   ```
   确认 `/etc/nginx/nginx.conf` 的 `http { ... }` 里有：
   ```nginx
   include /etc/nginx/conf.d/*.conf;
   ```
   没有的话在 `http {` 下一行插入该句。
4. 检查并重载：
   ```bash
   sudo nginx -t
   sudo systemctl reload nginx
   ```
   `nginx -t` 必须成功再 reload。此配置只监听 `hs-api.beargod.cool`，不会影响同机其他 nginx 站点。

> Caddy 备选：`deploy/Caddyfile` 与 compose 默认的 `caddy` 服务仅作不使用宿主 nginx 的环境参考；
> 两者不要同时占用 80/443。线上采用上面的宿主 nginx 方案。

## 6. 启动后端

```bash
cd /opt/home-storage
docker login --username=<ACR登录名> <ACR实例域名>
docker compose pull
docker compose up -d
docker compose ps
docker compose logs --tail=50 app
curl -sS http://127.0.0.1:8080/api/healthz
curl -sS https://hs-api.beargod.cool/api/healthz
```

期望：

- `docker compose ps` 只有 `app` 容器（`healthy` 或 `health: starting`）
- 两个 healthz 都返回 `{"ok":true}`
- 如出现 `caddy` 容器或 80 端口冲突，检查 `docker-compose.override.yml` 是否放置正确

创建第一个管理员（库里已有成员时会拒绝）：

```bash
cd /opt/home-storage
docker compose run --rm -i app admin create --username <用户名> --password-stdin
# 输入密码后回车；密码不回显
```

## 7. 上线验收

部署完前端（见 [frontend-oss-esa.md](frontend-oss-esa.md)）后逐项验证：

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
HS_TEST_OSS=1 cargo test --locked -- --ignored

# 备份
cd /opt/home-storage
docker compose run --rm app backup

# API 证书剩余天数
./scripts/check-cert-expiry.sh ./certs/api/fullchain.pem
```

浏览器验收：

- [ ] 打开 `https://hs.beargod.cool`，无混合内容/证书错误
- [ ] 登录成功；刷新后保持会话；退出后 `/api/auth/me` 返回 401
- [ ] 上传一张小照片，OSS 桶能看到对象，时间线能看到图片和缩略图
- [ ] 上传一个 >100 MiB 文件走 STS 分片（若配置了 STS 角色）能完成
- [ ] 时间线按月分组、点击看详情、删除/回收站恢复/管理员彻底删除可用

## 8. 常见问题

遇到报错先查 [troubleshooting.md](troubleshooting.md)；与本次验收相关的真实错误关键字都已收录。
后续运维、备份恢复、证书续期、回滚见 [operations.md](operations.md)。
