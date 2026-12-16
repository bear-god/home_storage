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

## 5. 构建前端与起服务

前端是独立的静态产物，`VITE_API_BASE` 在构建时注入，所以要在部署机本地（或 CI）构建后把 `dist` 放到 ECS：

```bash
cd web
npm ci
VITE_API_BASE=https://hs-api.beargod.cool npm run build
# 把 web/dist 同步到 ECS
rsync -a --delete web/dist/ <user>@<ECS-IP>:/opt/home-storage/web-dist/
```

ECS 上的 `/opt/home-storage/.env`（给 compose 替换变量用）：

```bash
cat > .env <<'EOF'
HS_IMAGE=<ACR实例域名>/<命名空间>/home-storage:<git sha>
HS_HOST_DATA_DIR=/data/home-storage
HS_CERT_DIR=/opt/home-storage/certs
HS_WEB_DIR=/opt/home-storage/web-dist
EOF
chmod 600 .env
```

`HS_WEB_DIR` 会只读挂到 Caddy 的 `/srv/web`，由 `hs.beargod.cool` 提供；见 `deploy/Caddyfile`。

后端默认只允许 `HS_WEB_ORIGIN=https://hs.beargod.cool` 跨源带凭证访问 API；如果前端域名不同，改 `deploy/home-storage.env` 里的 `HS_WEB_ORIGIN`（精确 Origin，不带结尾斜杠）。

```bash
docker compose pull
docker compose up -d
docker compose ps
docker compose logs -f app
```

验证：`curl -sS https://hs-api.beargod.cool/api/healthz` 应返回 `{"ok":true}`。

## 6. 第一个管理员

库里没有任何成员时，登录页是进不去的。用子命令建：

```bash
docker compose run --rm -i app admin create --username <名字> --password-stdin
# 回车后粘贴密码
```

**密码从 stdin 读**，不进 shell 历史、不进进程列表。库里已有成员时命令会拒绝执行。

## 7. 证书

阿里云免费证书签发后，把两份证书分别放进 `./certs/api/`（API 域）与 `./certs/web/`（前端域）：

```bash
sudo mkdir -p /opt/home-storage/certs/{api,web} && sudo chmod 700 /opt/home-storage/certs
# 每个目录上传 fullchain.pem 与 privkey.pem 后
docker compose restart caddy
```

检查有效期：

```bash
./scripts/check-cert-expiry.sh ./certs/api/fullchain.pem
./scripts/check-cert-expiry.sh ./certs/web/fullchain.pem
```

**每 90 天要做一次。** 建议挂 cron：

```bash
0 9 * * * cd /opt/home-storage && (./scripts/check-cert-expiry.sh ./certs/api/fullchain.pem && \
  ./scripts/check-cert-expiry.sh ./certs/web/fullchain.pem) || \
  echo "home_storage 证书即将过期" | mail -s "证书告警" you@example.com
```

想彻底摆脱手工续期：把 `deploy/Caddyfile` 两个站点里的 `tls /certs/...` 换成 `tls you@example.com`，重启 caddy，改用 ACME 自动签发。

## 8. 备份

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

## 9. 恢复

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

## 10. 回滚

```bash
export HS_IMAGE=.../home-storage:<上一个 sha>
docker compose pull
docker compose up -d
```

数据不需要回滚（迁移是向前兼容的）；如果迁移本身有问题，用第 9 步的备份恢复。

## 11. 排错

| 现象 | 先查 |
|---|---|
| 启动即退出 | `docker compose logs app`，多半是环境变量缺项 |
| 上传 403 | 浏览器直传的 policy 过期或 content-type 不符；看后端日志里的 `magic_mismatch` |
| 图片 403 | CDN 签名或 `HS_CDN_AUTH_KEY` 与边缘函数不一致 |
| 视频卡顿/整文件下载 | CDN 的 Range 是否设为「跟随客户端」 |
| 磁盘满 | `docker system df`；镜像层 + 日志；`docker image prune` |
| 备份失败 | OSS 权限；`backups/db/` 前缀是否在角色策略里 |

## 已知缺口

- **镜像尚未推送到 ACR**：CI 目前只构建验证（`docker` job），推送需要配置仓库凭据。
- **未在真机跑过**：本 runbook 由开发机撰写，首次部署时要边跑边补。
