# 使用 Docker 部署后端

本页说明如何用仓库的 `Dockerfile` 与 `docker-compose.yml` 配置并启动后端容器。对象存储、媒体域名与反向代理由部署环境提供；本页只覆盖容器侧的配置字段与操作。

## 前置条件

- Docker 与 Docker Compose v2。
- 一个对象存储桶；媒体读域名与 STS 角色按需准备。
- 容器以 UID/GID `10001` 运行，宿主机数据目录必须对该属主可写。

## 准备配置

`docker-compose.yml` 使用 `deploy/` 下的两个运行时文件，二者均已列入 `.gitignore`：

```bash
cp deploy/home-storage.toml.example deploy/home-storage.toml
cp deploy/home-storage.env.example deploy/home-storage.env
chmod 600 deploy/home-storage.env
```

编辑 `deploy/home-storage.toml`，字段如下：

| 字段 | 必填 | 说明 |
|---|---|---|
| `[server].bind` | 否 | 容器内监听地址，默认 `0.0.0.0:8080` |
| `[server].data_dir` | 否 | 容器内数据目录；Docker 部署必须设为 `/var/lib/home-storage` |
| `[server].log_level` | 否 | tracing 日志过滤表达式，默认 `info` |
| `[oss].bucket` | 是 | 媒体桶名 |
| `[oss].endpoint` | 是 | 浏览器直传用的桶域名，形如 `https://<bucket>.oss-<region>.aliyuncs.com` |
| `[oss].region` | 是 | 标准地域 ID，例如 `cn-chengdu` |
| `[oss].api_endpoint` | 否 | 服务端访问 OSS REST API 的地址，默认由 `region` 推导 |
| `[media].host` | 否 | 拼接媒体签名 URL 的裸主机名，例如 `media.example.com` |
| `[http].web_origin` | 否 | 前端站点 Origin，例如 `https://web.example.com`；空值校验失败 |
| `[sts].role_arn` | 否 | 分片上传角色 ARN；省略整段 `[sts]` 时禁用分片上传，写了但为空时校验失败 |
| `[sts].endpoint` | 否 | STS endpoint，默认 `https://sts.aliyuncs.com` |
| `[sts].session_name` | 否 | STS 会话名，默认 `home-storage` |

配置文件解析拒绝未知字段。`docker-compose.yml` 把 `deploy/home-storage.toml` 只读挂载到容器内 `/etc/home-storage/config.toml`，把宿主目录 `${HS_HOST_DATA_DIR:-./data}` 挂载到容器 `/var/lib/home-storage`；模板默认的 `data_dir = "data"` 相对容器工作目录 `/app`，不落在持久卷内，Docker 部署必须改为 `/var/lib/home-storage`。

编辑 `deploy/home-storage.env`，填写三个必填变量：

| 变量 | 说明 |
|---|---|
| `HS_OSS_ACCESS_KEY_ID` | 对象存储 AccessKey ID |
| `HS_OSS_ACCESS_KEY_SECRET` | 对象存储 AccessKey Secret |
| `HS_CDN_AUTH_KEY` | 媒体读 URL 的签名密钥，与边缘鉴权配置一致 |
| `HS_ROOT_PASSWORD` | 可选：仅首次启动创建 `root` 账号时的初始密码，创建后可删除 |

三个必填变量缺失或为空时，启动与 `config check` 会一次性列出并返回非 0。首次启动前可取消 `deploy/home-storage.env` 中 `HS_ROOT_PASSWORD` 的注释并填写初始密码；`root` 创建后可删除该行。

## 构建镜像与准备数据目录

```bash
docker build -t home-storage:local .
export HS_IMAGE=home-storage:local
export HS_HOST_DATA_DIR=./data
mkdir -p "$HS_HOST_DATA_DIR"
sudo chown -R 10001:10001 "$HS_HOST_DATA_DIR"
```

`HS_IMAGE` 必填，也可指向已有镜像；`HS_HOST_DATA_DIR` 可选，默认 `./data`。宿主目录挂载到容器 `/var/lib/home-storage`，容器内用于 SQLite 与临时快照；目录权限必须允许 UID/GID `10001` 写入。

## 校验与启动

```bash
docker compose run --rm -T app config check
docker compose up -d
docker compose ps
docker compose logs --tail=50 app
curl -sS http://127.0.0.1:8080/api/healthz
```

`config check` 校验配置文件与三个环境变量，不修改任何状态；失败时列出全部问题。`curl` 的期望输出为 `{"ok":true}`；容器健康检查只探测 `8080` 端口，`/api/healthz` 不检查数据库。

`docker-compose.yml` 只把容器 `8080` 发布到宿主机 `127.0.0.1:8080`。对外提供服务时，由部署环境在前面配置 HTTPS 反向代理，并把真实客户端地址写入 `X-Forwarded-For`。

## root 账号初始化与密码重置

数据库中没有 `root` 账号时，首次启动会创建超级管理员账号 `root`：优先使用 `HS_ROOT_PASSWORD`，未设置且标准输入是终端时提示隐藏输入两次；既没有环境变量也不是终端时启动失败并提示设置 `HS_ROOT_PASSWORD`。服务完成 `root` 初始化后才监听端口。`root` 创建后启动时忽略该环境变量，可从 `deploy/home-storage.env` 删除。

忘记 `root` 密码时，在服务器上重置：

```bash
# 交互输入两次新密码
docker compose run --rm -i app root passwd

# 或从标准输入读取一行
docker compose run --rm -T app root passwd --password-stdin < /path/to/password.txt
```

`root passwd` 只加载基础配置，不要求对象存储与 CDN 密钥；成功后更新密码、清除 `root` 的禁用状态并撤销其全部现有会话。`root` 也可登录后在设置页通过当前密码修改自己的密码。

## 更新镜像

重新构建或拉取镜像后，更新 `HS_IMAGE` 并重建容器：

```bash
docker compose up -d
```
