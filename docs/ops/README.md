# 部署与运维文档

本目录记录 home_storage 的生产部署与日常运维。生产事实以 [production.md](./production.md) 为准。

## 维护入口

| 范围 | 入口 |
|---|---|
| 后端维护 | [operations.md](./operations.md)：配置维护、备份恢复、升级回滚、管理员密码重置、证书、限流、定时任务、密钥轮换、日志磁盘与巡检 |
| 前端维护 | [frontend-oss-esa.md](./frontend-oss-esa.md)：静态构建、OSS Web 桶上传、ESA 回源/证书/缓存/压缩、发布回滚与验收 |

## 文档地图

| 文档 | 用途 |
|---|---|
| [production.md](./production.md) | 生产事实的单一来源：拓扑、域名、桶、ECS、镜像、数据目录、配置与安全边界、待核对项 |
| [deploy.md](./deploy.md) | 首次部署：云资源、ACR 构建、ECS、容器启动、宿主机反向代理对接、首个管理员与上线验收 |
| [frontend-oss-esa.md](./frontend-oss-esa.md) | 前端构建、OSS Web 桶、ESA 回源/证书/缓存/压缩、发布回滚与验收 |
| [operations.md](./operations.md) | 后端日常维护：配置维护、备份恢复、升级回滚、管理员密码重置、证书、限流、定时任务、密钥轮换、日志磁盘与巡检 |
| [troubleshooting.md](./troubleshooting.md) | 按「现象 → 原因 → 排查 → 处理」组织的真实报错 |

相关文档：

- [项目 README](../../README.md)
- [术语表](../../GLOSSARY.md)
- [文档索引](../README.md)

## 占位符约定

本目录的文档会提交到公开仓库，禁止出现真实密钥、证书私钥、账号 ID 或 ECS 公网 IP。域名沿用仓库已有示例，部署时替换为实际值。

| 占位符 | 含义 |
|---|---|
| `<ACR实例域名>` | 阿里云 ACR 实例域名，以控制台显示为准（例如 `crpi-xxxx.cn-chengdu.personal.cr.aliyuncs.com` 或 `registry.cn-chengdu.aliyuncs.com`） |
| `<命名空间>` | ACR 命名空间 |
| `<ECS-IP>` | ECS 公网 IP |
| `<账号ID>` | 阿里云账号 ID，用于 RAM 角色 ARN |
| `<WEB_BUCKET>` | 前端静态站点 OSS 桶名，线上使用独立于媒体桶的 Web 桶 |
| `<MEDIA_BUCKET>` | 媒体 OSS 私有桶名，当前线上为 `media-home-storage` |
| `<ACR登录名>` / `<ACR密码>` | ACR 控制台「访问凭证」里的登录名与固定密码 |
| `<用户名>` / `<密码>` | 应用成员的用户名与密码，密码只通过 stdin 输入 |

## 模板与脚本索引

| 文件 | 作用 |
|---|---|
| `deploy/home-storage.toml.example` | 服务端配置文件模板；复制为 `deploy/home-storage.toml` 后修改，或由 `home_storage config init` 生成 |
| `deploy/home-storage.env.example` | 敏感环境变量模板（OSS AccessKey 与 `HS_CDN_AUTH_KEY`）；复制为 `deploy/home-storage.env` 后填写，或由 `home_storage config init --env <路径>` 生成 |
| `scripts/verify_media_domain.py` | 验收媒体域读链路：签名、ESA 缓存头、缓存命中、尾参不进缓存键、Range、HEAD；用法见 [deploy.md](./deploy.md#媒体域验收) |
| `docker-compose.yml` | 只运行后端 `app` 容器；挂载 `deploy/home-storage.toml` 到容器默认配置路径，默认发布到宿主机 `127.0.0.1:8080` |

## 安全约定

- 密钥、令牌与私钥只放在本机或服务器的 `deploy/home-storage.env`（或系统凭据），禁止写进配置文件、仓库、issue 或聊天记录。
- `deploy/home-storage.env` 与 `deploy/home-storage.toml` 均已列入 `.gitignore`；提交前核对 `git status`。
- 反向代理配置、TLS 证书与私钥由宿主机侧管理，禁止提交进本仓库。
