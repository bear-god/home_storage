# 部署与运维文档

本目录是 home_storage 的生产部署与日常运维文档。2026-12-17 起以实际线上拓扑为准
（见 [production.md](production.md)）；原来的一体化 `runbook.md` 已拆分为下面几篇。

## 文档地图

| 文档 | 用途 |
|---|---|
| [production.md](production.md) | **生产事实的单一来源**：拓扑、域名、桶、ECS、镜像、数据目录、CORS/限流与当前待核对项 |
| [deploy.md](deploy.md) | 从零到上线的首次部署：阿里云资源、ACR 构建、ECS、容器启动、宿主机反向代理对接、首个管理员与验收，以及完整配置文件与密钥参考 |
| [frontend-oss-esa.md](frontend-oss-esa.md) | 前端静态构建、OSS Web 桶、复用 ESA 站点、回源/证书/缓存/压缩规则、发布与验收 |
| [operations.md](operations.md) | 备份与保留、恢复、升级与回滚、ESA 证书、登录限流、密钥轮换、日志磁盘与定时任务 |
| [troubleshooting.md](troubleshooting.md) | 按「现象 → 原因 → 排查命令 → 解决」组织的真实报错与处理 |

相关文档：

- [项目 README](../../README.md)
- [本地开发](../dev/local-setup.md)
- [2026-12-17 验收记录](../handoff/2026-12-17-验收完成.md)
- 架构决策（ADR）：[0001 浏览器直传](../adr/0001-浏览器直传-oss.md)、
  [0002 读路径 CDN Type A](../adr/0002-读路径走-cdn-鉴权-url.md)、
  [0003 Cookie 会话](../adr/0003-登录态用-httpOnly-cookie.md)、
  [0005 ESA 媒体读链路](../adr/0005-媒体读链路改由-esa-边缘函数实现.md)、
  [0006 生产部署拓扑](../adr/0006-生产部署拓扑.md)、
  [0007 反向代理与 TLS 由宿主机负责](../adr/0007-反向代理与-tls-由宿主机负责.md)

## 占位符约定

本目录的文档会提交到公开仓库，**不得出现真实密钥、证书私钥、账号 ID 或 ECS 公网 IP**。
域名沿用仓库中已有的示例域名；部署时替换为你的实际值。

| 占位符 | 含义 |
|---|---|
| `<ACR实例域名>` | 阿里云 ACR 实例域名，以控制台显示为准（可能是 `crpi-xxxx.cn-chengdu.personal.cr.aliyuncs.com` 或 `registry.cn-chengdu.aliyuncs.com`） |
| `<命名空间>` | ACR 命名空间 |
| `<ECS-IP>` | ECS 公网 IP |
| `<账号ID>` | 阿里云账号 ID（用于 RAM 角色 ARN） |
| `<WEB_BUCKET>` | 前端静态站点 OSS 桶名（线上是独立于媒体桶的 Web 桶） |
| `<MEDIA_BUCKET>` | 媒体 OSS 私有桶名（当前线上 `media-home-storage`） |
| `<ACR登录名>` / `<ACR密码>` | ACR 控制台「访问凭证」里的登录名与**固定密码**（不是阿里云账号密码） |
| `<用户名>` / `<密码>` | 应用成员的用户名与密码（密码只通过 stdin 输入） |

## 模板与脚本索引

仓库里可直接引用的部署模板与脚本：

| 文件 | 作用 |
|---|---|
| `deploy/home-storage.toml.example` | 服务端配置文件模板；复制成 `deploy/home-storage.toml` 后按需修改，或由 `home_storage config init` 生成 |
| `deploy/home-storage.env.example` | 敏感环境变量模板（OSS AccessKey 与 `HS_CDN_AUTH_KEY`）；复制成 `deploy/home-storage.env` 后填写，绝不进仓库 |
| `scripts/verify_media_domain.py` | 验收媒体域读链路：签名、ESA 缓存头、缓存命中、尾参不进缓存键、Range、HEAD；用法见 [deploy.md](deploy.md) |
| `docker-compose.yml` | 只运行后端 `app` 容器；挂载 `deploy/home-storage.toml` 到容器内默认配置路径，默认发布到宿主机 `127.0.0.1:8080`，反向代理与 TLS 由宿主机自行负责 |

## 安全约定

- 密钥、令牌、私钥只放本机/服务器的 `deploy/home-storage.env`（或系统凭据），绝不写进配置文件、仓库、issue 或聊天记录。
- `deploy/home-storage.env` 与 `deploy/home-storage.toml` 均已被 `.gitignore` 忽略；提交前检查 `git status`。
- 反向代理配置、TLS 证书与私钥由宿主机侧管理，不得提交进本仓库。
