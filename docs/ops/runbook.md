# 部署与运维 Runbook

从一台空 ECS 到「开机自启、能上传、能备份」。决策依据见
[#13](https://github.com/bear-god/home_storage/issues/13)。

> **先说两条硬约束**
> 1. 阿里云免费证书 **90 天有效、每实名主体每年 20 张、不能自动续期**。到期忘了换，整站 HTTPS 会失效。
> 2. ECS 只做 JSON API 与签发；**文件字节从不经过它**。若发现流量异常，先查是不是配置漏了导致走了后端。

---

## 1. 安装 Docker 与 compose 插件

Alibaba Cloud Linux 3/4 用阿里云镜像源：

```bash
sudo dnf install -y dnf-utils device-mapper-persistent-data lvm2
sudo dnf config-manager --add-repo https://mirrors.aliyun.com/docker-ce/linux/centos/docker-ce.repo
sudo dnf install -y docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
sudo systemctl enable --now docker
docker compose version
```

Arch Linux：

```bash
sudo pacman -Syu --noconfirm
sudo pacman -S --needed --noconfirm docker docker-compose
sudo systemctl enable --now docker
sudo usermod -aG docker <你的用户>   # 重新登录后生效
docker compose version
```

Docker Hub 官方镜像（`caddy:2-alpine`）在 ECS 上可能拉不动，需要在 `/etc/docker/daemon.json` 配 ACR 控制台「镜像工具 → 镜像加速器」给出的专属 `registry-mirrors` 地址。

## 2. 日志轮转（**不做会写满磁盘**）

Docker 默认的 `json-file` 驱动**不轮转**。写 `/etc/docker/daemon.json`：

```json
{
  "log-driver": "json-file",
  "log-opts": { "max-size": "10m", "max-file": "3" }
}
```

然后 `sudo systemctl restart docker`。

## 3. 数据盘

SQLite 与备份快照都放数据盘，**不要放系统盘**（40 GiB 默认系统盘会被镜像层 + 数据库一起挤爆）。

```bash
sudo mkdir -p /data/home-storage
sudo chown 10001:10001 /data/home-storage   # 容器内的 home_storage 用户
```

`docker-compose.yml` 里通过 `HS_HOST_DATA_DIR=/data/home-storage` 指过去。

## 4. 环境变量

```bash
cd /opt/home-storage
cp deploy/home-storage.env.example deploy/home-storage.env
chmod 600 deploy/home-storage.env
$EDITOR deploy/home-storage.env
```

必填：`HS_OSS_ACCESS_KEY_ID`、`HS_OSS_ACCESS_KEY_SECRET`、`HS_CDN_AUTH_KEY`。
不填 `HS_STS_ROLE_ARN` 时服务照常启动，但 **>100 MiB 的分片上传不可用**。

启动时会校验，缺项直接报错退出——不会跑到一半才 500。

## 5. 前端静态站点（OSS + ESA）

前端是独立静态产物，**不打进后端镜像、不放 ECS**：上传到单独的 OSS 桶做静态网站，ESA 加速并终结 HTTPS。不要复用 `media-home-storage`（那是私有媒体桶，带 Type A 鉴权，混用会破坏私有性）。

1. 在 OSS 控制台新建一个 Web 桶（例如 `home-storage-web`，地域选 `cn-chengdu`），读写权限设为**公共读**；进入「静态页面」设置默认首页和默认 404 页都为 `index.html`。
2. 本地构建并上传（`VITE_API_BASE` 是构建时注入的）：

```bash
cd web
npm ci
VITE_API_BASE=https://hs-api.beargod.cool npm run build
# 用 OSS 控制台上传，或安装 ossutil 后：
ossutil cp -r web/dist/ oss://home-storage-web/ --update
```

3. 复用已有的 ESA 站点 `beargod.cool`（一个站点管理主域名及其子域名；免费版只允许 1 个站点，且不能把子域名单独作为站点接入）：在站点内添加 `hs` 主机记录并开启代理加速；用一条匹配 `Host = hs.beargod.cool` 的回源规则把源站指向该 OSS 桶（回源 Host 用桶域名 `<桶>.oss-cn-chengdu.aliyuncs.com`），避免影响 `beargod.cool` 其他子域名。在 ESA 上传 `hs.beargod.cool` 的证书并开启强制 HTTPS。建议用匹配 Host 的缓存规则：`/assets/*` 长缓存（文件名带哈希），`/` 与 `/index.html` 短缓存/不缓存，开启压缩。
4. 后端默认允许 `HS_WEB_ORIGIN=https://hs.beargod.cool` 带凭证跨源访问 API；媒体桶的 CORS 也要允许 `https://hs.beargod.cool` 并暴露 `ETag`（已配置则无需重复）。前端域名变化时两处都要同步改。

## 6. 起后端服务

ECS 上的 `/opt/home-storage/.env`（给 compose 替换变量用）：

```bash
cat > .env <<'EOF'
HS_IMAGE=<ACR实例域名>/<命名空间>/home-storage:<git sha>
HS_HOST_DATA_DIR=/data/home-storage
HS_CERT_DIR=/opt/home-storage/certs
EOF
chmod 600 .env
```

后端默认只允许 `HS_WEB_ORIGIN=https://hs.beargod.cool` 跨源带凭证访问 API；如果前端域名不同，改 `deploy/home-storage.env` 里的 `HS_WEB_ORIGIN`（精确 Origin，不带结尾斜杠）。

如果 ECS 上已有 nginx 占用 80/443（例如本部署环境里它还在服务 `dr.beargod.cool`）：不要停它，改用宿主机 nginx 反代：

```bash
cp deploy/docker-compose.host-nginx.override.yml /opt/home-storage/docker-compose.override.yml
sudo cp deploy/nginx-hs-api.conf /etc/nginx/conf.d/hs-api.conf
sudo nginx -t && sudo systemctl reload nginx
```

（`docker-compose.override.yml` 会禁用 caddy 服务并把 app 只绑定 `127.0.0.1:8080`。）

```bash
docker compose pull
docker compose up -d
docker compose ps
docker compose logs -f app
```

验证：`curl -sS https://hs-api.beargod.cool/api/healthz` 应返回 `{"ok":true}`。

## 7. 第一个管理员

库里没有任何成员时，登录页是进不去的。用子命令建：

```bash
docker compose run --rm -i app admin create --username <名字> --password-stdin
# 回车后粘贴密码
```

**密码从 stdin 读**，不进 shell 历史、不进进程列表。库里已有成员时命令会拒绝执行。

## 8. 证书

阿里云免费证书签发后：

- `hs-api.beargod.cool` 的证书放到 ECS 的 `./certs/api/fullchain.pem` 与 `./certs/api/privkey.pem`
- `hs.beargod.cool` 的证书上传到 ESA 控制台（HTTPS 证书），不要放 ECS

```bash
sudo mkdir -p /opt/home-storage/certs/api && chmod 700 /opt/home-storage/certs
# 上传 API 证书后
docker compose restart caddy
```

检查有效期：

```bash
./scripts/check-cert-expiry.sh ./certs/api/fullchain.pem
```

**每 90 天要做一次。** 建议挂 cron：

```bash
0 9 * * * cd /opt/home-storage && ./scripts/check-cert-expiry.sh ./certs/api/fullchain.pem || \
  echo "home_storage 证书即将过期" | mail -s "证书告警" you@example.com
```

**ESA 上的 `hs.beargod.cool` 证书也要同步检查续期。**

想彻底摆脱手工续期：把 `deploy/Caddyfile` 里的 `tls /certs/api/...` 换成 `tls you@example.com`，重启 caddy，改用 ACME 自动签发。

## 9. 备份

```bash
docker compose run --rm app backup
# 输出：备份已上传：backups/db/db-20261207.sqlite
```

它做的事：`VACUUM INTO` 出一致性快照 → 传 OSS `backups/db/` → 清掉本地快照。
（直接拷正在写的 SQLite 文件会得到半截状态，所以必须用 `VACUUM INTO`。）

每天一次：

```bash
0 3 * * * cd /opt/home-storage && docker compose run --rm app backup >> /var/log/home-storage-backup.log 2>&1
```

保留策略由 OSS 生命周期规则控制（建议 14 份），不在应用里做。

## 10. 恢复

```bash
# 1. 停服务
docker compose stop app

# 2. 取最新快照
docker run --rm -v /opt/home-storage/certs:/certs:ro ...   # 用任意能访问 OSS 的工具下载
# 也可以直接把 backups/db/db-<日期>.sqlite 下到 /data/home-storage/home_storage.db

# 3. 校验完整性
sqlite3 /data/home-storage/home_storage.db 'PRAGMA integrity_check;'   # 期望 ok

# 4. 启服务
docker compose start app
```

**恢复演练每季度做一次**：备份没验证过等于没有备份。

## 11. 回滚

```bash
export HS_IMAGE=.../home-storage:<上一个 sha>
docker compose pull
docker compose up -d
```

数据不需要回滚（迁移是向前兼容的）；如果迁移本身有问题，用第 10 步的备份恢复。

## 12. 排错

| 现象 | 先查 |
|---|---|
| 启动即退出 | `docker compose logs app`，多半是环境变量缺项 |
| 上传 403 | 浏览器直传的 policy 过期或 content-type 不符；看后端日志里的 `magic_mismatch` |
| 图片 403 | CDN 签名或 `HS_CDN_AUTH_KEY` 与边缘函数不一致 |
| 视频卡顿/整文件下载 | CDN 的 Range 是否设为「跟随客户端」 |
| 磁盘满 | `docker system df`；镜像层 + 日志；`docker image prune` |
| 备份失败 | OSS 权限；`backups/db/` 前缀是否在角色策略里 |

## 已知缺口

- **CI 不自动推送 ACR**：GitHub CI 只构建验证（`docker` job），线上镜像由 ACR 绑定 GitHub 的构建规则产出。
- **已在真机部署**：2026-12-17 于 Arch Linux ECS 上完成部署（宿主 nginx + Docker app，前端 OSS + ESA），首次部署暴露的问题已写进本 runbook。
