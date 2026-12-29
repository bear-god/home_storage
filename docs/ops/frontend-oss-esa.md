# 前端部署：OSS 静态站点 + ESA

前端是独立的静态产物（Vite 构建的 `index.html` + `assets/`），**不打进后端镜像、也不放 ECS**。
线上做法：上传到独立的 OSS Web 桶，经已有的 ESA 站点 `beargod.cool` 加速并终结 HTTPS。

> 不要把前端放进媒体桶 `media-home-storage`：那是私有桶且走 Type A 鉴权，混用会破坏私有性与缓存策略。

## 1. 构建前端

`VITE_API_BASE` 是**构建时**注入的；生产必须是 API 域名：

```bash
cd web
npm ci
VITE_API_BASE=https://hs-api.beargod.cool npm run build
```

注意：`VITE_API_BASE` 不能带结尾斜杠；CI 的 `web` job 不注入它，CI 构建产物不能直接当生产前端上传，
生产发布必须在本地（或带该变量的构建步骤）重新构建。

产物在 `web/dist/`：
- `index.html`（入口，文件名固定，不应被长期缓存）
- `assets/index-<hash>.js`、`assets/index-<hash>.css`、`assets/aliyun-oss-sdk-<hash>.js`（文件名带内容哈希，可长期缓存）

当前前端使用 hash 路由（`#/timeline`、`#/trash`、`#/uploads`、`#/members`、`#/settings`），
浏览器仍然只会请求 `/` 与 `assets/*`，因此静态站点不需要额外配置 SPA 路径重写；
把 404 也指向 `index.html` 仍可作为兜底。

## 2. 创建 OSS Web 桶

在 OSS 控制台新建一个**独立**桶 `<WEB_BUCKET>`（地域 `cn-chengdu`）：

- 读写权限：**公共读**
- 静态页面：默认首页 `index.html`，默认 404 页 `index.html`
- 不存放任何私有数据或密钥

上传 `web/dist/` 的内容到桶根目录（`index.html` 与 `assets/`）。
可选安装 ossutil 后：

```bash
ossutil cp -r web/dist/ oss://<WEB_BUCKET>/ --update
```

用 OSS 控制台上传也可以：保证 `index.html` 在根目录，`assets/` 是同级目录。
发布多个文件时建议**先传 `assets/`、最后传 `index.html`**，避免浏览器拿到引用不存在哈希资源的入口文件。

## 3. 复用 ESA 站点 `beargod.cool`

ESA 一个站点管理主域名及其子域名；免费版（Entrance）仅支持 1 个站点，且不能把子域名单独作为站点接入，
所以直接复用已有的 `beargod.cool` 站点。

### 3.1 DNS 记录 / 子域名

在 ESA 控制台进入站点 `beargod.cool`：

- 如果站点是 **NS 接入**：在站点的 **DNS → 记录** 里添加 `hs` 主机记录（对应 `hs.beargod.cool`），开启代理加速
- 如果是 **CNAME 接入**：按 ESA 提示在原 DNS 服务商为 `hs` 添加 CNAME 记录到 ESA 分配的地址
- **不要**把 `hs.beargod.cool` 解析到 ECS

### 3.2 回源规则（不要影响已有站点）

在站点 `beargod.cool` 的 **规则 → 回源规则** 中新增一条：

- 规则名称（推荐）：`hs-web-oss-origin`
- 匹配条件：`主机名 等于 hs.beargod.cool`
- 源站：类型 OSS / 桶 `<WEB_BUCKET>`（控制台会自动处理 OSS 源站回源 Host；如果用自定义源站域名，回源 Host 必须设为 `<WEB_BUCKET>.oss-cn-chengdu.aliyuncs.com`）

规则条件务必带 `Host = hs.beargod.cool`，避免把 `beargod.cool` 或其他子域名的流量也指到这个前端桶。

### 3.3 证书

站点已有免费的 ESA 通配符边缘证书 `*.beargod.cool`，覆盖一级子域名 `hs.beargod.cool`，**不需要**再单独上传证书。
ESA 会在证书到期前 30 天自动续签；若续签失败会短信/邮件通知，此时再上传自定义证书兜底
（你为 `hs.beargod.cool` 申请的阿里云免费证书可作备选）。

另外，`*.beargod.cool` 不覆盖根域名 `beargod.cool` 本身，也不覆盖二级子域名。

### 3.4 缓存规则

路径：ESA 控制台 → 站点 `beargod.cool` → **规则 → 缓存规则** → 新增规则。
条件都带 `主机名 等于 hs.beargod.cool`，避免影响其他子域名。

**规则 1：静态资源长缓存**

- 规则名称：`hs-assets-cache`
- 匹配：`主机名 等于 hs.beargod.cool` 并且 `URI 路径 前缀匹配 /assets/`
- 缓存资格：不绕过缓存
- 边缘缓存过期时间：**忽略源站缓存策略，使用自定义缓存 TTL**，建议 **30 天**（资产文件名带内容哈希）

**规则 2：HTML 不缓存**

- 规则名称：`hs-index-no-cache`
- 匹配：`主机名 等于 hs.beargod.cool`，并且 `URI 路径 等于 /` 或 `URI 路径 等于 /index.html`
  （控制台不方便配「或」就建两条规则）
- 边缘缓存过期时间：**不缓存**

> 线上实测：`/assets/*` 第二次请求 `X-Site-Cache-Status: HIT`；`/index.html` 为 `BYPASS`。

### 3.5 压缩

路径：站点 `beargod.cool` → **速度和网络 → 速度监测 → 速度优化**：

- 开启 **Gzip**
- 开启 **Brotli**
- Zstd 可选（客户端不支持会自动降级）

说明：ESA 只压缩约 1 KB–10 MB 的文本类资源（JS/CSS/HTML/JSON 等）；如果源站已带 `Content-Encoding` 或
`cache-control: no-transform`，压缩规则不会生效。HTML 入口很小（406 字节）不压缩无妨。
该开关是站点级，对 `beargod.cool` 下所有子域名生效；如果想只对 `hs` 生效，可在规则功能里用
`Host = hs.beargod.cool` 的压缩规则限定。

## 4. 验证

DNS/ESA 生效后：

```bash
# 入口页面
curl -sS -I https://hs.beargod.cool/
curl -sS -I https://hs.beargod.cool/index.html    # 关注 X-Site-Cache-Status: BYPASS

# 静态资源压缩与缓存（把文件名换成实际构建产物）
curl -sS -I -H 'Accept-Encoding: gzip, br' https://hs.beargod.cool/assets/index-<hash>.js
# 第一次 X-Site-Cache-Status: MISS，第二次应为 HIT；Content-Encoding 为 gzip 或 br

# 业务接口跨源预检（后端 CORS）
curl -sS -i -X OPTIONS https://hs-api.beargod.cool/api/auth/login \
  -H 'Origin: https://hs.beargod.cool' \
  -H 'Access-Control-Request-Method: POST' \
  -H 'Access-Control-Request-Headers: content-type'
```

预期：
- 入口 HTML 正常返回，引用实际存在的 `assets/index-<hash>.js`
- 资源返回 `Content-Encoding: gzip`/`br`，第二次请求缓存 `HIT`
- 预检返回 `Access-Control-Allow-Origin: https://hs.beargod.cool`、`Access-Control-Allow-Credentials: true`
- 浏览器打开 `https://hs.beargod.cool` 能登录、上传照片并在时间线看到缩略图（真实上传还需媒体桶 CORS 与媒体域可用）

## 5. 发布与回滚

**发布新前端：**

```bash
cd web
git checkout main && git pull
npm ci
VITE_API_BASE=https://hs-api.beargod.cool npm run build
ossutil cp -r web/dist/ oss://<WEB_BUCKET>/ --update
```

- 每次先上传新哈希的 `assets/`，最后覆盖 `index.html`
- 入口 HTML 规则为不缓存，不需要手动刷新；若控制台规则没配好导致入口被缓存，可在 ESA 控制台刷新缓存
- 资源文件名带哈希，新旧版本可共存，不会出现旧页面加载新资源 404

**回滚前端：**
1. 在本地 `git checkout <旧提交>`（或保留旧构建目录）
2. 用同样的 `VITE_API_BASE` 重新 `npm ci && npm run build`
3. 上传旧 `assets/`，最后覆盖 `index.html`；旧 `assets/` 仍在桶里可直接复用

若 HTML 被误缓存，到 ESA 控制台清理 `hs.beargod.cool` 的 `/` 与 `/index.html` 缓存即可。

## 6. 验收清单

- [ ] `npm ci && VITE_API_BASE=https://hs-api.beargod.cool npm run build` 成功
- [ ] OSS Web 桶 `<WEB_BUCKET>` 公共读、静态页面 index/404 均 `index.html`
- [ ] `https://hs.beargod.cool/` 返回 200，`index.html` 引用同名哈希资源
- [ ] `X-Site-Cache-Status`：入口 `BYPASS`，资源首访 `MISS`→复访 `HIT`
- [ ] 资源的 `Content-Encoding` 为 `gzip` 或 `br`
- [ ] ESA 证书为 `*.beargod.cool` 且未过期（自动续期开启/正常）
- [ ] 浏览器登录、上传照片、时间线看到缩略图
- [ ] 回源规则只匹配 `hs.beargod.cool`，未改动 `beargod.cool` 根站点其他业务
