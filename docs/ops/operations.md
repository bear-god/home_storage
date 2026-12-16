# 日常运维

## 备份与保留

```bash
cd /opt/home-storage
docker compose run --rm app backup
# 输出：备份已上传：backups/db/db-20261216.sqlite
```

做的事件：在数据目录用 `VACUUM INTO` 生成一致性快照 → 上传到 OSS `<MEDIA_BUCKET>` 的
`backups/db/db-YYYYMMDD.sqlite` → 无论上传成功失败都删掉本地临时快照。

注意：

- 文件名中的日期是 **UTC** 日期（例如北京时间 00:55 跑出来是 `db-20261216.sqlite`）。
- 同一天（UTC）重复运行会覆盖同一个 OSS key；建议每天只跑一次。
- 应用不做保留清理；请在 OSS 控制台为 `backups/db/` 配置生命周期规则（例如保留 14 份/14 天）。
  也建议为整个桶配置 `AbortIncompleteMultipartUpload` 清理中断分片。
- 备份依赖 `deploy/home-storage.env` 里的 6 个必填环境变量与 OSS 凭证；
  RAM 身份的权限需覆盖 `backups/db/*` 的 `PutObject`（这与 STS 角色策略无关，备份用应用 AccessKey 直连 OSS）。
- **风险**：`backup` 启动时会打开（必要时创建）`HS_DATA_DIR/home_storage.db` 并跑迁移；
  如果 compose 的 `HS_HOST_DATA_DIR` 挂错或为空，它会「成功」上传一个空库。恢复演练时务必核对对象大小/数据。
- 并发运行两次备份会争用同一个本地临时文件 `db-<UTC日期>.sqlite`，不要并发执行。
- 每次大升级/改配置前手动跑一次；恢复演练至少每季度一次。

## 恢复

前提：数据目录 `/data/home-storage`（容器内 `/var/lib/home-storage`），app 容器名可通过
`docker compose ps` 确认。恢复会丢失快照时间点之后的所有改动，操作前告知家人。

1. **停 app**（nginx 可继续运行，期间 API 返回 502）：
   ```bash
   cd /opt/home-storage
   docker compose stop app
   ```
2. **取快照**（二选一）：
   - 用 ossutil：
     ```bash
     ossutil cp oss://<MEDIA_BUCKET>/backups/db/db-YYYYMMDD.sqlite /tmp/restore.sqlite
     ```
   - 或在 OSS 控制台下载，再 `scp` 到 ECS 的 `/tmp/restore.sqlite`。
3. **保留现状 DB 作为后悔药**：
   ```bash
   sudo cp -a /data/home-storage/home_storage.db /data/home-storage/home_storage.db.pre-restore-$(date +%Y%m%d-%H%M%S)
   ```
4. **清理旧 WAL/SHM**（app 已停时操作；旧 WAL 不能和新快照混用）：
   ```bash
   sudo rm -f /data/home-storage/home_storage.db-wal /data/home-storage/home_storage.db-shm
   ```
5. **放回快照并设权限**（容器内用户 UID/GID 为 `10001`）：
   ```bash
   sudo install -o 10001 -g 10001 -m 600 /tmp/restore.sqlite /data/home-storage/home_storage.db
   rm -f /tmp/restore.sqlite
   ```
6. **完整性检查**（宿主机没装 sqlite3 时先 `sudo pacman -S --needed sqlite`）：
   ```bash
   sudo sqlite3 /data/home-storage/home_storage.db 'PRAGMA integrity_check;'
   # 期望输出 ok
   ```
   然后修正属主，避免 root 运行 sqlite3 产生 root 属主的 `-wal`/`-shm`：
   ```bash
   sudo chown -R 10001:10001 /data/home-storage
   ```
7. **启 app 并验证**：
   ```bash
   cd /opt/home-storage
   docker compose up -d app
   docker compose logs --tail=50 app
   curl -sS http://127.0.0.1:8080/api/healthz
   curl -sS https://hs-api.beargod.cool/api/healthz
   ```
   然后**务必**浏览器登录、检查时间线/回收站与最近一条记录——`/api/healthz` 不查库、容器 healthcheck 只看 TCP 端口，
   它们不能证明数据库可用。

说明：
- 启动时 sqlx 会自动跑缺失的迁移（向前）；旧快照恢复到新版本上会自动补齐迁移，不要反向用旧二进制打开更新版本的库。
- 恢复完成后记录日期与快照名，季度演练可写在团队记录里。

## 升级与回滚

### 升级后端

1. 代码合入 main 后，在 ACR 仓库点「立即构建」（或等自动构建），确认构建日志里的 commit 是目标提交且成功。
2. 升级前备份：
   ```bash
   cd /opt/home-storage
   docker compose run --rm app backup
   ```
3. **先给当前镜像留一个本地回滚 tag**（当前发布用 `:latest`，不保留就无法简单回滚）：
   ```bash
   old=$(docker compose ps -q app)
   ver=rollback-$(date +%Y%m%d-%H%M%S)
   docker tag "$(docker inspect -f '{{.Image}}' "$old")" \
     <ACR实例域名>/<命名空间>/home-storage:$ver
   docker push <ACR实例域名>/<命名空间>/home-storage:$ver
   echo "回滚镜像: <ACR实例域名>/<命名空间>/home-storage:$ver"
   # 同时在部署记录里写下当前 git commit 与该 tag 的对应关系
   ```
   **为什么必须推回 ACR**：ACR 个人版的构建规则只支持固定 tag（不支持 commit SHA/变量），
   且 2026-09-19 起无 Tag 引用的镜像层/manifest 不可访问；把当前镜像固定成一个版本 tag 并 push，
   才能保证它之后仍可按 tag 拉回。只做本地 tag 只能防本地还没清理镜像的情况。
4. 拉取并重启：
   ```bash
   docker compose pull app
   docker compose up -d app
   docker compose ps
   docker compose logs --tail=50 app
   curl -sS https://hs-api.beargod.cool/api/healthz
   ```
5. 浏览器冒烟：登录、时间线、上传一张小图。

### 回滚后端

- **优先：切到 ACR 里已有的固定版本 tag（升级前 push 的 rollback/版本 tag）**：
  ```bash
  cd /opt/home-storage
  # 编辑 .env，把 HS_IMAGE 改成上一步记下的 :rollback-YYYYMMDD-HHMMSS（或其他版本 tag）
  $EDITOR .env
  docker compose pull app
  docker compose up -d app
  docker compose logs --tail=50 app
  curl -sS https://hs-api.beargod.cool/api/healthz
  ```
  确认正常后，等新版本修好，再把 `.env` 改回 `:latest`。
- **旧镜像还在 ECS 本地但没 push 过 ACR**：
  ```bash
  docker images --digests | grep home-storage   # 找到旧镜像 ID（可能是 <none>）
  ver=rollback-$(date +%Y%m%d-%H%M%S)
  docker tag <旧镜像ID> <ACR实例域名>/<命名空间>/home-storage:$ver
  docker push <ACR实例域名>/<命名空间>/home-storage:$ver
  # 然后把 .env 的 HS_IMAGE 改成该 $ver，docker compose pull app && docker compose up -d app
  ```
- **本地和 ACR 都没有旧 tag（升级前忘了留）**：只能重建旧代码。先用 Git 给旧提交打 tag 并推送：
  ```bash
  git tag rollback-<旧短sha> <旧commit>
  git push origin rollback-<旧短sha>
  ```
  在 ACR 控制台为 `home-storage` 添加一条临时构建规则：类型 `Tag`、Branch/Tag `rollback-<旧短sha>`、
  上下文根目录 `/`、Dockerfile `Dockerfile`、镜像版本填一个**新的固定 tag**（如 `rollback-<日期>`，不要填 `latest`），
  点「立即构建」；构建完成后把 `.env` 的 HS_IMAGE 切到该 tag 并 `docker compose pull app && docker compose up -d app`。
  也可以本地 `git checkout <旧commit>` 后用 `docker build` 推 ACR。回滚验证完记得删除/停用临时构建规则。
- **不要做**：
  - 不要依赖 `docker pull ...@sha256:<旧digest>` 作为回滚（个人版无 tag 的 manifest/layer 不可访问，2026-09-19 公告）
  - 不要把构建规则的镜像版本改成旧 tag 再点「立即构建」——它构建的仍是规则指向的 Branch/Tag 当前 HEAD
  - 在确认不再需要回滚前不要 `docker image prune` / 删除 ACR tag（删除的 tag 无法恢复）
- **如果新版本迁移了数据库导致旧二进制不兼容**：用「恢复」章节回到升级前备份（升级前的备份已覆盖）。
- 前端回滚见 [frontend-oss-esa.md](frontend-oss-esa.md#5-发布与回滚)；前端静态资源与后端镜像独立发布。

### 后续改进

当前 `:latest` 的发布方式不利于追溯。ACR 个人版构建规则只能产出固定 tag（没有 commit SHA/变量；
无 tag 历史镜像不可用，也没有标签保留策略），后续可选：
- 在现有 GitHub Actions CI 增加推 ACR 的 job，为每个 commit 推送不可变 tag（如 `sha-<短sha>`）与 `latest`；
  ECS 的 `HS_IMAGE` 固定指向具体版本 tag；
- 或继续用 ACR 控制台：发布前给 Git 打 `vYYYY.MM.DD` tag，另建 Type=Tag 的构建规则，镜像版本填相同固定版本；
- 长期生产化可考虑 ACR 企业版（支持 Commit ID/时间变量 tag、版本不可变、保留策略与 OpenAPI）。

## 证书续期

### 类型与归属

| 证书 | 位置 | 有效期/续期 |
|---|---|---|
| `hs-api.beargod.cool`（阿里云免费证书） | ECS `/opt/home-storage/certs/api/fullchain.pem` + `privkey.pem` | 90 天，**手工续期** |
| `*.beargod.cool`（ESA 免费边缘证书） | ESA 站点证书管理 | 约 3 个月，ESA 到期前 30 天**自动续签**；失败会短信/邮件通知 |

前端 `hs.beargod.cool` 与媒体域 `media-home-storage.beargod.cool` 都复用 `*.beargod.cool`，
不需要在 ECS 上传前端证书。

### API 证书续期

1. 在阿里云证书控制台为 `hs-api.beargod.cool` 申请新免费证书，下载 Nginx 格式。
2. 替换 ECS 上两个文件（保留权限 `600`）：
   ```bash
   sudo install -o beargod -g beargod -m 644 fullchain.pem /opt/home-storage/certs/api/fullchain.pem
   sudo install -o beargod -g beargod -m 600 privkey.pem /opt/home-storage/certs/api/privkey.pem
   ```
3. 先测后重载（**不要** `docker compose restart caddy`，生产 caddy 已禁用，TLS 由宿主 nginx 终结）：
   ```bash
   sudo nginx -t && sudo systemctl reload nginx
   curl -sS https://hs-api.beargod.cool/api/healthz
   ```
4. 检查剩余天数：
   ```bash
   cd /opt/home-storage
   ./scripts/check-cert-expiry.sh ./certs/api/fullchain.pem
   # 退出码 0 正常；1 剩余 <30 天或已过期；2 文件/openssl 问题
   ```

### ESA 证书

正常情况下无需操作。若收到 ESA 自动续签失败通知，可在 ESA 站点证书管理里上传你申请的
`hs.beargod.cool` 自定义证书（`.tmp/hs-web-cert/fullchain.pem` 与 `privkey.pem` 这类文件），
或为 `*.beargod.cool` 重新申请并上传。注意通配符不覆盖 `beargod.cool` 根域名和二级子域名。

## 客户端 IP 与限流

后端登录接口的限流规则（实现见 `backend/src/auth/rate_limit.rs`、`api/auth.rs`）：

- 滑动窗口：同一 key 每 60 秒最多 10 次登录尝试。
- 指数退避：连续失败 5 次后，每次失败把下一次允许尝试推后 `2^(n-5)` 秒，上限 30 秒；登录成功清零。
- **不锁账户**（避免共用出口 IP 的家人连坐）。
- 被拒返回 HTTP 429：`{"error":{"code":"rate_limited","message":"尝试过于频繁，请 N 秒后再试"}}`。
- 429 **没有** `Retry-After` 响应头；消息里的 `N` 为 `ceil(retry_after_ms/1000)`。
- 窗口内允许的尝试包含成功登录；退避从第 6 次请求起拦截（第 5 次失败仍返回 401）；连续失败状态在距上次失败 1 小时后重置。
- 仅 `POST /api/auth/login` 受限；限流状态在进程内存里，重启 app 会清零。
- key 取请求头 `X-Forwarded-For` 的**第一项**；没有该头时全部归入 `unknown`（直连时共享一个桶）。

**已知加固项**：当前 `deploy/nginx-hs-api.conf` 里是

```nginx
proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
```

它会把客户端自带的 `X-Forwarded-For` 放在前面，而后端取第一项，因此客户端可以伪造该头影响限流 key
（绕过按 IP 限流）。建议在单独的 nginx 边缘上改成：

```nginx
proxy_set_header X-Forwarded-For $remote_addr;
```

改 `/etc/nginx/conf.d/hs-api.conf` 后 `sudo nginx -t && sudo systemctl reload nginx`。
（若前面还有 CDN/负载均衡，需要按可信代理链配置 `real_ip` / 解析真实客户端 IP；不要直接信任任意 XFF。）

家人共用同一公网出口 IP 时，10 次/60 秒的窗口可能误伤；可以让成员错开登录，或在代码中调整 `LOGIN_LIMIT`
（当前未做环境变量化）。

## 定时任务

在 ECS 的 `beargod` 用户下 `crontab -e` 添加（按需替换 `<MAIL>`；需要系统有 `mail` 命令，否则把告警改成写日志/Webhook）：

```cron
# 每天 03:00（ECS 本地时区）备份数据库到 OSS；UTC 日期决定备份文件名
0 3 * * * cd /opt/home-storage && docker compose run --rm app backup >> $HOME/home-storage-backup.log 2>&1

# 每天 09:00 检查 API 证书（剩余 <30 天退出码 1）
0 9 * * * cd /opt/home-storage && ./scripts/check-cert-expiry.sh ./certs/api/fullchain.pem || echo "home_storage API 证书即将过期" | mail -s "证书告警" <MAIL>
```

注意：
- 运行 cron 的用户需要能执行 `docker`（在 `docker` 组）并能读取 `/opt/home-storage`；脚本已有可执行位。
- 备份日志写到 `$HOME/home-storage-backup.log`，定期看一眼或配 logrotate。
- cron 默认时区查看 `timedatectl`；若 ECS 是 UTC，上面的本地时间按 UTC 执行。
- ESA 证书自动续期，无需在 ECS 加检查；可定期在 ESA 控制台确认状态。

## 密钥与凭据轮换

原则：先创建新凭据并验证，再停用旧凭据；任何密钥不写进仓库、issue、聊天记录；`deploy/home-storage.env` 权限保持 `600`。

- **OSS AccessKey**：RAM 控制台为 `home-storage-app` 创建新 AccessKey → 更新
  `/opt/home-storage/deploy/home-storage.env` 的 `HS_OSS_ACCESS_KEY_ID/SECRET` →
  `cd /opt/home-storage && docker compose up -d app`（env 变更需重建容器）→ 验证上传/备份/媒体读取 →
  在 RAM 控制台停用旧 AccessKey。
- **HS_CDN_AUTH_KEY**（媒体 Type A 密钥）：必须与 ESA 边缘函数 `media-auth-a` 里的 `PRIVATE_KEY` 一致。
  轮换会立刻让未过期的旧签名 URL 失效（最多 12 小时），选家人不浏览时操作：
  1. 在 ESA 控制台修改 `media-auth-a` 的 `PRIVATE_KEY` 并发布；
  2. 更新 `deploy/home-storage.env` 的 `HS_CDN_AUTH_KEY`，`docker compose up -d app`；
  3. 用 `CDN_AUTH_KEY=<新Key> python3 scripts/verify_media_domain.py check --object probes/cdn-probe.jpg` 验证（先跑 `selftest`）。
- **STS 角色**：如需轮换信任/权限策略，在 RAM 控制台修改；`HS_STS_ROLE_ARN` 无需变化（ARN 不变）。
- **ACR 登录密码**：ACR 控制台「访问凭证」重置固定密码后，ECS 上重新 `docker login` 才会更新本地凭据。
- **TLS 私钥**：证书续期时替换；旧私钥立即失效。

## 日志与磁盘

```bash
cd /opt/home-storage

# 应用日志（Docker json-file 已按 10MB×3 轮转）
docker compose logs --tail=100 app
docker compose logs -f app

# nginx 日志（宿主 nginx）
sudo tail -n 100 /var/log/nginx/error.log
sudo tail -n 100 /var/log/nginx/access.log

# 磁盘与 Docker 空间
df -h
docker system df
du -sh /data/home-storage
```

- 镜像更新后旧镜像会堆积：确认无 rollback 需要的旧 tag 后 `docker image prune`（注意保留本地 rollback tag）。
- SQLite 数据在 `/data/home-storage`，备份快照上传后本地会删除；若磁盘异常增长先查 Docker 日志/镜像与 nginx 日志。
- 应用进程退出/容器重启策略为 `restart: unless-stopped`；`docker compose ps` 应保持 `Up (healthy)`。

## 运维巡检清单

每日/每周按需勾选：

- [ ] `curl -sS http://127.0.0.1:8080/api/healthz` 与 `https://hs-api.beargod.cool/api/healthz` 返回 `{"ok":true}`
- [ ] `docker compose ps` 中 app 为 running/healthy；`docker compose logs --tail=50 app` 无异常
- [ ] `https://hs.beargod.cool` 可打开，静态资源缓存 `HIT`、入口 `BYPASS`、压缩生效
- [ ] 最近的 `backups/db/db-YYYYMMDD.sqlite` 已在 OSS 出现且大小非零
- [ ] API 证书剩余 >30 天（`./scripts/check-cert-expiry.sh ./certs/api/fullchain.pem` 退出码 0）
- [ ] ESA 证书在有效期内（控制台/自动续期正常）
- [ ] `df -h` 与 `docker system df` 无异常增长
- [ ] 每季度：按「恢复」章节做一次恢复演练；按需跑 `verify_media_domain.py check`
- [ ] 升级前：已执行备份并保留了旧镜像 rollback tag
