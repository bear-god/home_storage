# 后端日常运维

本页是后端维护入口：配置维护、备份恢复、升级回滚、管理员密码重置、证书、限流、定时任务、密钥轮换、日志磁盘与巡检。前端静态站点维护见 [frontend-oss-esa.md](./frontend-oss-esa.md)，生产事实见 [production.md](./production.md)。

## 配置维护

运行时文件位于 `/opt/home-storage`：

| 文件 | 用途 | 权限 |
|---|---|---|
| `.env` | Compose 变量：`HS_IMAGE`、`HS_HOST_DATA_DIR` | `600` |
| `docker-compose.yml` | 后端容器定义；只包含 `app` 服务 | `644` |
| `deploy/home-storage.toml` | 非敏感配置；只读挂载到容器内 `/etc/home-storage/config.toml` | `644` |
| `deploy/home-storage.env` | 3 个敏感环境变量：`HS_OSS_ACCESS_KEY_ID`、`HS_OSS_ACCESS_KEY_SECRET`、`HS_CDN_AUTH_KEY` | `600` |

修改配置后先校验再重建容器：

```bash
cd /opt/home-storage
docker compose run --rm -T app config check
docker compose up -d app
```

`deploy/home-storage.toml` 禁止写入密钥；`deploy/home-storage.env` 禁止提交仓库或粘贴到 issue、聊天记录。字段全集见 [deploy.md](./deploy.md#配置文件与环境变量)。

## 备份与保留

```bash
cd /opt/home-storage
docker compose run --rm -T app backup
# 输出：Backup uploaded: backups/db/db-20261216.sqlite
```

`backup` 在数据目录用 `VACUUM INTO` 生成一致性快照，上传到 OSS `<MEDIA_BUCKET>` 的 `backups/db/db-YYYYMMDD.sqlite`，无论上传成功与否都删除本地临时快照。

- 文件名中的日期为 UTC 日期（北京时间 00:55 运行产出 `db-20261216.sqlite`）。
- 同一天（UTC）重复运行会覆盖同一个 OSS key；每天运行一次。
- 应用不清理历史备份；在 OSS 控制台为 `backups/db/` 配置生命周期规则（例如保留 14 份或 14 天），并为整个桶配置 `AbortIncompleteMultipartUpload`。
- 备份依赖 `deploy/home-storage.toml` 与 `deploy/home-storage.env` 中的 OSS 凭证；RAM 权限必须覆盖 `backups/db/*` 的 `PutObject`。备份使用应用 AccessKey 直连 OSS，与 STS 角色策略无关。
- `backup` 启动时会打开（必要时创建）`server.data_dir` 下的 `home_storage.db` 并执行迁移；`HS_HOST_DATA_DIR` 挂错或为空时会「成功」上传一个空库，恢复演练必须核对对象大小与数据。
- 同一时间禁止并发运行两次备份，避免争用本地临时文件 `db-<UTC日期>.sqlite`。
- 每次大升级或改配置前执行一次备份；恢复演练每季度至少一次。

## 恢复

前提：数据目录 `/data/home-storage`（容器内 `/var/lib/home-storage`），容器名通过 `docker compose ps` 确认。恢复会丢失快照时间点之后的所有改动，操作前通知家人。

1. 停止 app 容器；宿主机反向代理继续运行，期间 API 返回 502。

   ```bash
   cd /opt/home-storage
   docker compose stop app
   ```

2. 取回快照，二选一：
   - 使用 ossutil：

     ```bash
     ossutil cp oss://<MEDIA_BUCKET>/backups/db/db-YYYYMMDD.sqlite /tmp/restore.sqlite
     ```

   - 在 OSS 控制台下载，再 `scp` 到 ECS 的 `/tmp/restore.sqlite`。

3. 保留现状数据库文件，作为恢复前的回退副本：

   ```bash
   sudo cp -a /data/home-storage/home_storage.db /data/home-storage/home_storage.db.pre-restore-$(date +%Y%m%d-%H%M%S)
   ```

4. 清理旧 WAL 与 SHM 文件；app 停止后操作，旧 WAL 不能与新快照混用：

   ```bash
   sudo rm -f /data/home-storage/home_storage.db-wal /data/home-storage/home_storage.db-shm
   ```

5. 放回快照并设置权限，容器内用户 UID/GID 为 `10001`：

   ```bash
   sudo install -o 10001 -g 10001 -m 600 /tmp/restore.sqlite /data/home-storage/home_storage.db
   rm -f /tmp/restore.sqlite
   ```

6. 完整性检查；宿主机未安装 sqlite3 时先执行 `sudo pacman -S --needed sqlite`：

   ```bash
   sudo sqlite3 /data/home-storage/home_storage.db 'PRAGMA integrity_check;'
   # 期望输出 ok
   ```

   然后修正属主，避免 root 运行 sqlite3 产生 root 属主的 WAL 与 SHM 文件：

   ```bash
   sudo chown -R 10001:10001 /data/home-storage
   ```

7. 启动 app 并验证：

   ```bash
   cd /opt/home-storage
   docker compose up -d app
   docker compose logs --tail=50 app
   curl -sS http://127.0.0.1:8080/api/healthz
   curl -sS https://hs-api.beargod.cool/api/healthz
   ```

   随后通过浏览器登录，检查时间线、回收站与最近一条记录；`/api/healthz` 不查库、容器 healthcheck 只探测 TCP 端口，二者不能证明数据库可用。

说明：

- 启动时 sqlx 自动执行缺失的迁移（向前）；旧快照恢复到新版本会自动补齐迁移，禁止用旧二进制打开更新版本的数据库。
- 恢复完成后记录日期与快照名，作为季度演练记录。

## 管理员密码重置

当前版本不提供修改密码子命令。数据库为空或允许清空数据时，按以下步骤重建管理员：

1. 停止 `app`：

   ```bash
   cd /opt/home-storage
   docker compose stop app
   ```

2. 删除宿主 `/data/home-storage` 下的 `home_storage.db`、`home_storage.db-wal`、`home_storage.db-shm`。该操作删除全部成员与媒体元数据；需要保留数据时禁止执行本流程。

3. 创建管理员并按提示输入密码：

   ```bash
   cd /opt/home-storage
   docker compose run --rm -i app admin create --username <用户名> --password-stdin
   ```

4. 启动并验证：

   ```bash
   cd /opt/home-storage
   docker compose start app
   docker compose ps
   curl -sS http://127.0.0.1:8080/api/healthz
   ```

## 升级与回滚

### 升级后端

1. 代码合入 `main` 后，在 ACR 仓库点击「立即构建」或等待自动构建，确认构建日志中的 commit 是目标提交且构建成功。
2. 升级前备份：

   ```bash
   cd /opt/home-storage
   docker compose run --rm -T app backup
   ```

3. 为当前镜像创建回滚 tag（当前发布使用 `:latest`，不留 tag 就无法简单回滚）：

   ```bash
   old=$(docker compose ps -q app)
   ver=rollback-$(date +%Y%m%d-%H%M%S)
   docker tag "$(docker inspect -f '{{.Image}}' "$old")" \
     <ACR实例域名>/<命名空间>/home-storage:$ver
   docker push <ACR实例域名>/<命名空间>/home-storage:$ver
   echo "回滚镜像: <ACR实例域名>/<命名空间>/home-storage:$ver"
   # 同时在部署记录中写下当前 git commit 与该 tag 的对应关系
   ```

   回滚 tag 必须推回 ACR：ACR 个人版的构建规则只支持固定 tag，且自 2026-09-19 起无 tag 引用的镜像层与 manifest 不可访问；只做本地 tag 无法在镜像清理后恢复。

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

- 优先：切换到 ACR 中已有的固定版本 tag（升级前 push 的 rollback 或版本 tag）：

  ```bash
  cd /opt/home-storage
  # 编辑 .env，把 HS_IMAGE 改成上一步记下的 :rollback-YYYYMMDD-HHMMSS 或其他版本 tag
  $EDITOR .env
  docker compose pull app
  docker compose up -d app
  docker compose logs --tail=50 app
  curl -sS https://hs-api.beargod.cool/api/healthz
  ```

  确认正常后，等新版本修好再把 `.env` 改回 `:latest`。

- 旧镜像仍在 ECS 本地但未 push 到 ACR 时：

  ```bash
  docker images --digests | grep home-storage   # 找到旧镜像 ID（可能显示为 <none>）
  ver=rollback-$(date +%Y%m%d-%H%M%S)
  docker tag <旧镜像ID> <ACR实例域名>/<命名空间>/home-storage:$ver
  docker push <ACR实例域名>/<命名空间>/home-storage:$ver
  # 然后把 .env 的 HS_IMAGE 改成该 $ver，执行 docker compose pull app && docker compose up -d app
  ```

- 本地与 ACR 都没有旧 tag 时，只能重建旧代码。先用 Git 给旧提交打 tag 并推送：

  ```bash
  git tag rollback-<旧短sha> <旧commit>
  git push origin rollback-<旧短sha>
  ```

  在 ACR 控制台为 `home-storage` 添加临时构建规则：类型 `Tag`、Branch/Tag `rollback-<旧短sha>`、上下文根目录 `/`、Dockerfile `Dockerfile`、镜像版本填新的固定 tag（如 `rollback-<日期>`），点击「立即构建」；完成后把 `.env` 的 `HS_IMAGE` 切到该 tag 并执行 `docker compose pull app && docker compose up -d app`。或在本地 `git checkout <旧commit>` 后用 `docker build` 推送到 ACR。回滚验证完成后删除或停用临时构建规则。

- 禁止事项：
  - 依赖 `docker pull ...@sha256:<旧digest>` 回滚：个人版无 tag 的 manifest 与 layer 不可访问（2026-09-19 公告）。
  - 把构建规则的镜像版本改成旧 tag 后点击「立即构建」：构建的仍是规则指向的 Branch/Tag 当前 HEAD。
  - 在确认不再需要回滚前执行 `docker image prune` 或删除 ACR tag；删除的 tag 无法恢复。
- 新版本迁移数据库导致旧二进制不兼容时，按[恢复](#恢复)回到升级前备份。
- 前端回滚见 [frontend-oss-esa.md](./frontend-oss-esa.md#发布与回滚)；前端静态资源与后端镜像独立发布。

### 后续改进

当前 `:latest` 发布方式不利于追溯。ACR 个人版构建规则只能产出固定 tag，无 tag 的历史镜像不可用，也没有标签保留策略。后续可选方案：

- 在 GitHub Actions CI 增加推送 ACR 的 job，为每个 commit 推送不可变 tag（如 `sha-<短sha>`）与 `latest`；ECS 的 `HS_IMAGE` 固定指向具体版本 tag。
- 继续使用 ACR 控制台：发布前给 Git 打 `vYYYY.MM.DD` tag，另建 Type=Tag 的构建规则，镜像版本填相同固定版本。
- 长期生产化考虑 ACR 企业版（支持 Commit ID 与时间变量 tag、版本不可变、保留策略与 OpenAPI）。

## 证书

前端 `hs.beargod.cool` 与媒体域 `media-home-storage.beargod.cool` 复用 ESA 的 `*.beargod.cool` 免费边缘证书，正常情况下无需操作。收到 ESA 自动续签失败通知时，在 ESA 站点证书管理上传自定义证书，或为 `*.beargod.cool` 重新申请并上传。通配符不覆盖 `beargod.cool` 根域名与二级子域名。

API 域名 `hs-api.beargod.cool` 的 TLS 证书与私钥位于 `/opt/home-storage/certs/api/`（`fullchain.pem`、`privkey.pem`），由宿主机 nginx 引用；证书续期由宿主机侧负责。替换证书后执行校验与重载：

```bash
sudo nginx -t
sudo systemctl reload nginx
```

## 客户端 IP 与限流

后端登录接口的限流规则（实现在 `backend/src/auth/rate_limit.rs` 与 `backend/src/api/auth.rs`）：

- 滑动窗口：同一 key 每 60 秒最多 10 次登录尝试。
- 指数退避：连续失败 5 次后，每次失败把下一次允许尝试推后 `2^(n-5)` 秒，上限 30 秒；登录成功清零。
- 不锁账户，避免共用出口 IP 的家人连带受限。
- 被拒返回 HTTP 429：`{"error":{"code":"rate_limited","message":"too many attempts, retry in N seconds"}}`。
- 429 响应没有 `Retry-After` 头；消息中的 `N` 为 `ceil(retry_after_ms/1000)`。
- 窗口内允许的尝试包含成功登录；退避从第 6 次请求起拦截（第 5 次失败仍返回 401）；连续失败状态在距上次失败 1 小时后重置。
- 仅 `POST /api/auth/login` 受限；限流状态保存在进程内存，重启 app 清零。
- key 取请求头 `X-Forwarded-For` 的第一项；缺少该头时全部归入 `unknown`（直连时共享同一个桶）。

已知加固项：后端取 `X-Forwarded-For` 第一项作为限流 key。宿主机反向代理必须把该头覆盖为真实客户端地址，不能在客户端自带值后追加；具体配置写法取决于宿主机选择的反向代理工具。前置 CDN 或负载均衡时，必须按可信代理链解析真实客户端 IP，禁止直接信任任意 XFF。修改反向代理配置后按所选工具的方式校验并重载。

家人共用同一公网出口 IP 时，每 60 秒 10 次的窗口可能误伤；可让成员错开登录，或在代码中调整 `LOGIN_LIMIT`（当前未环境变量化）。

## 定时任务

在 ECS 上执行 `crontab -e` 添加：

```cron
# 每天 03:00（ECS 本地时区）备份数据库到 OSS；UTC 日期决定备份文件名
0 3 * * * cd /opt/home-storage && docker compose run --rm -T app backup >> $HOME/home-storage-backup.log 2>&1
```

- 运行 cron 的用户必须位于 `docker` 组，并能读取 `/opt/home-storage`。
- 备份日志写入 `$HOME/home-storage-backup.log`，定期检查并配置 logrotate。
- cron 时区通过 `timedatectl` 查看；ECS 为 UTC 时上述本地时间按 UTC 执行。
- ESA 证书自动续期，无需在 ECS 增加检查；定期在 ESA 控制台确认状态。

## 密钥与凭据轮换

原则：先创建新凭据并验证，再停用旧凭据；任何密钥禁止写入配置文件、仓库、issue 与聊天记录；`deploy/home-storage.env` 权限保持 `600`。

- OSS AccessKey：RAM 控制台为 `home-storage-app` 创建新 AccessKey → 更新 `/opt/home-storage/deploy/home-storage.env` 的 `HS_OSS_ACCESS_KEY_ID` 与 `HS_OSS_ACCESS_KEY_SECRET` → `cd /opt/home-storage && docker compose up -d app`（环境变量变更需要重建容器）→ `docker compose run --rm -T app config check` → 验证上传、备份与媒体读取 → 在 RAM 控制台停用旧 AccessKey。
- `HS_CDN_AUTH_KEY`（媒体 Type A 密钥）：必须与 ESA 边缘函数 `media-auth-a` 中的 `PRIVATE_KEY` 一致。轮换会立即让未过期的旧签名 URL 失效（最长 12 小时），选家人不浏览的时段操作：
  1. 在 ESA 控制台修改 `media-auth-a` 的 `PRIVATE_KEY` 并发布。
  2. 更新 `deploy/home-storage.env` 的 `HS_CDN_AUTH_KEY`，执行 `docker compose up -d app`。
  3. 执行 `CDN_AUTH_KEY=<新Key> python3 scripts/verify_media_domain.py check --object probes/cdn-probe.jpg` 验证，先跑 `selftest`。
- STS 角色：需要轮换信任或权限策略时在 RAM 控制台修改；`deploy/home-storage.toml` 的 `[sts].role_arn` 保持不变。
- ACR 登录密码：在 ACR 控制台「访问凭证」重置固定密码后，在 ECS 重新 `docker login`。
- API TLS 证书与私钥由宿主机侧管理，不在仓库密钥轮换范围内。

## 日志与磁盘

```bash
cd /opt/home-storage

# 应用日志（Docker json-file 已按 10MB×3 轮转）
docker compose logs --tail=100 app
docker compose logs -f app

# 磁盘与 Docker 空间
df -h
docker system df
du -sh /data/home-storage
```

- 镜像更新后旧镜像会堆积：确认没有 rollback 需要的旧 tag 后执行 `docker image prune`。
- SQLite 数据在 `/data/home-storage`，备份快照上传后本地删除；磁盘异常增长时先检查 Docker 日志与镜像。宿主机反向代理日志由宿主机侧管理。
- 容器重启策略为 `restart: unless-stopped`；`docker compose ps` 应显示 `Up (healthy)`。

## 运维巡检清单

- [ ] `curl -sS http://127.0.0.1:8080/api/healthz` 与 `https://hs-api.beargod.cool/api/healthz` 返回 `{"ok":true}`。
- [ ] `docker compose ps` 中 app 为 running 或 healthy；`docker compose logs --tail=50 app` 无异常。
- [ ] `https://hs.beargod.cool` 可打开，静态资源缓存 `HIT`、入口 `BYPASS`、压缩生效。
- [ ] 最近的 `backups/db/db-YYYYMMDD.sqlite` 已在 OSS 出现且大小非零。
- [ ] ESA 证书在有效期内，自动续期正常。
- [ ] 宿主机 nginx 配置校验通过（`sudo nginx -t`），API 证书在有效期内。
- [ ] `df -h` 与 `docker system df` 无异常增长。
- [ ] 每季度按[恢复](#恢复)执行一次恢复演练；按需执行 `verify_media_domain.py check`。
- [ ] 升级前已执行备份并保留旧镜像 rollback tag。
