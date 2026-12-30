# 前端部署：OSS 静态站点与 ESA

前端是独立的静态产物（Vite 构建的 `index.html` 与 `assets/`），不打进后端镜像，也不放到 ECS。线上做法：产物上传到独立的 OSS Web 桶，经已有的 ESA 站点 `beargod.cool` 加速并终结 HTTPS。本页是前端发布与维护入口；后端维护见 [operations.md](./operations.md)。生产域名与桶的事实见 [production.md](./production.md#域名与证书)。

前端产物必须放在独立的 Web 桶 `<WEB_BUCKET>`；媒体桶 `media-home-storage` 是私有桶且走 Type A 鉴权，禁止与前端产物混用。

## 构建前端

`VITE_API_BASE` 是构建时注入的变量；生产构建必须指向 API 域名：

```bash
cd web
npm ci
npm run typecheck
npm test
VITE_API_BASE=https://hs-api.beargod.cool npm run build
```

`VITE_API_BASE` 不能带结尾斜杠。CI 的 `web` job 不注入该变量，CI 构建产物不能作为生产前端上传；生产发布必须在本地或带该变量的构建步骤中重新构建。

产物位于 `web/dist/`：

- `index.html`：入口文件，文件名固定，禁止长期缓存。
- `assets/index-<hash>.js`、`assets/index-<hash>.css`、`assets/aliyun-oss-sdk-<hash>.js`：文件名带内容哈希，可长期缓存。

前端使用 hash 路由（`#/timeline`、`#/trash`、`#/uploads`、`#/members`、`#/settings`），浏览器只请求 `/` 与 `assets/*`，静态站点无需配置 SPA 路径重写；默认 404 页指向 `index.html` 作为后备。

## 创建 OSS Web 桶

在 OSS 控制台新建独立桶 `<WEB_BUCKET>`（地域 `cn-chengdu`）：

- 读写权限：公共读。
- 静态页面：默认首页 `index.html`，默认 404 页 `index.html`。
- 不存放私有数据或密钥。

把 `web/dist/` 的内容上传到桶根目录（`index.html` 与 `assets/`）。安装 ossutil 后先传 `assets/`，最后覆盖 `index.html`：

```bash
cd web
ossutil cp -r dist/assets/ oss://<WEB_BUCKET>/assets/ --update
ossutil cp -f dist/index.html oss://<WEB_BUCKET>/index.html
```

使用 OSS 控制台上传时，先在桶根目录进入 `assets/` 上传 `dist/assets/` 下全部文件，再上传 `dist/index.html` 覆盖桶根目录的 `index.html`。桶内对象必须为根目录的 `index.html` 与同级的 `assets/`；禁止出现 `dist/` 前缀或 `assets/assets/` 嵌套。发布多个文件时先传 `assets/`、最后传 `index.html`，避免浏览器拿到引用不存在哈希资源的入口文件。

## 复用 ESA 站点

ESA 一个站点管理主域名及其子域名；免费版（Entrance）只支持 1 个站点，且不支持把子域名单独作为站点接入，因此复用已有的 `beargod.cool` 站点。

### DNS 记录

在 ESA 控制台进入站点 `beargod.cool`：

- NS 接入：在站点的 **DNS → 记录** 添加 `hs` 主机记录（对应 `hs.beargod.cool`），开启代理加速。
- CNAME 接入：按 ESA 提示在原 DNS 服务商为 `hs` 添加 CNAME 记录到 ESA 分配的地址。
- `hs.beargod.cool` 禁止解析到 ECS。

### 回源规则

在站点 `beargod.cool` 的 **规则 → 回源规则** 新增一条：

- 规则名称：`hs-web-oss-origin`。
- 匹配条件：`主机名 等于 hs.beargod.cool`。
- 源站：类型 OSS，桶 `<WEB_BUCKET>`。控制台会自动处理 OSS 源站回源 Host；使用自定义源站域名时，回源 Host 必须设为 `<WEB_BUCKET>.oss-cn-chengdu.aliyuncs.com`。

规则条件必须带 `主机名 等于 hs.beargod.cool`，避免 `beargod.cool` 或其他子域名的流量被指向该前端桶。

### 证书

站点已有免费的 ESA 通配符边缘证书 `*.beargod.cool`，覆盖一级子域名 `hs.beargod.cool`，无需单独上传证书。ESA 在证书到期前 30 天自动续签；续签失败会短信与邮件通知，此时上传自定义证书作为后备（例如为 `hs.beargod.cool` 申请的阿里云免费证书）。

`*.beargod.cool` 不覆盖根域名 `beargod.cool` 本身，也不覆盖二级子域名。

### 缓存规则

路径：ESA 控制台 → 站点 `beargod.cool` → **规则 → 缓存规则**。条件都必须带 `主机名 等于 hs.beargod.cool`。

规则 1：静态资源长缓存

- 规则名称：`hs-assets-cache`。
- 匹配：`主机名 等于 hs.beargod.cool` 并且 `URI 路径 前缀匹配 /assets/`。
- 缓存资格：不绕过缓存。
- 边缘缓存过期时间：忽略源站缓存策略，使用自定义缓存 TTL，取值 30 天（资产文件名带内容哈希）。

规则 2：HTML 不缓存

- 规则名称：`hs-index-no-cache`。
- 匹配：`主机名 等于 hs.beargod.cool`，并且 `URI 路径 等于 /` 或 `URI 路径 等于 /index.html`；控制台不支持「或」时建两条规则。
- 边缘缓存过期时间：不缓存。

线上实测：`/assets/*` 第二次请求返回 `X-Site-Cache-Status: HIT`；`/index.html` 返回 `BYPASS`。

### 压缩

路径：站点 `beargod.cool` → **速度和网络 → 速度监测 → 速度优化**：

- 开启 Gzip。
- 开启 Brotli。
- Zstd 可选（客户端不支持时自动降级）。

ESA 只压缩约 1 KB–10 MB 的文本类资源（JS、CSS、HTML、JSON 等）；源站已带 `Content-Encoding` 或 `cache-control: no-transform` 时压缩规则不生效。HTML 入口约 406 字节，不压缩不影响访问。该开关是站点级，对 `beargod.cool` 下所有子域名生效；只对 `hs` 生效时，在规则功能中用 `Host = hs.beargod.cool` 的压缩规则限定。

## 验证

DNS 与 ESA 生效后执行：

```bash
# 入口页面
curl -sS -I https://hs.beargod.cool/
curl -sS -I https://hs.beargod.cool/index.html    # 关注 X-Site-Cache-Status: BYPASS

# 静态资源压缩与缓存（把文件名换成实际构建产物）
curl -sS -I -H 'Accept-Encoding: gzip, br' https://hs.beargod.cool/assets/index-<hash>.js
# 第一次 X-Site-Cache-Status: MISS，第二次为 HIT；Content-Encoding 为 gzip 或 br

# 业务接口跨源预检（后端 CORS）
curl -sS -i -X OPTIONS https://hs-api.beargod.cool/api/auth/login \
  -H 'Origin: https://hs.beargod.cool' \
  -H 'Access-Control-Request-Method: POST' \
  -H 'Access-Control-Request-Headers: content-type'
```

预期结果：

- 入口 HTML 正常返回，引用实际存在的 `assets/index-<hash>.js`。
- 资源返回 `Content-Encoding: gzip` 或 `br`，第二次请求缓存 `HIT`。
- 预检返回 `Access-Control-Allow-Origin: https://hs.beargod.cool` 与 `Access-Control-Allow-Credentials: true`。
- 浏览器打开 `https://hs.beargod.cool` 能登录、上传照片并在时间线看到缩略图（真实上传同时需要媒体桶 CORS 与媒体域可用）。

## 发布与回滚

### 发布前端

```bash
git fetch --tags
git checkout <发布标签或提交>
cd web
npm ci
npm run typecheck
npm test
VITE_API_BASE=https://hs-api.beargod.cool npm run build
ossutil cp -r dist/assets/ oss://<WEB_BUCKET>/assets/ --update
ossutil cp -f dist/index.html oss://<WEB_BUCKET>/index.html
```

- 每次先上传带新哈希的 `assets/`，最后覆盖 `index.html`。
- 入口 HTML 规则为不缓存，通常无需手动刷新；规则未生效或历史缓存导致仍返回旧入口时，在 ESA 控制台站点 `beargod.cool` 的缓存刷新中刷新 `hs.beargod.cool` 的 `/` 与 `/index.html`。
- 资源文件名带哈希，新旧版本共存，旧页面不会加载到缺失的新资源。新版本验证通过后，旧哈希 `assets/` 文件可选清理；保留当前 `index.html` 引用的文件。

### 回滚前端

1. 在本地 `git checkout <旧提交>`，或使用保留的旧构建目录。
2. 使用相同的 `VITE_API_BASE` 重新执行 `npm ci && npm run build`。
3. 上传旧 `assets/`，最后覆盖 `index.html`；旧 `assets/` 仍在桶里，可直接复用。

HTML 被误缓存时，在 ESA 控制台清理 `hs.beargod.cool` 的 `/` 与 `/index.html` 缓存。

## 验收清单

- [ ] `npm ci && VITE_API_BASE=https://hs-api.beargod.cool npm run build` 成功。
- [ ] OSS Web 桶 `<WEB_BUCKET>` 公共读，静态页面默认首页与默认 404 均为 `index.html`。
- [ ] `https://hs.beargod.cool/` 返回 200，`index.html` 引用同名哈希资源。
- [ ] `X-Site-Cache-Status`：入口 `BYPASS`，资源首访 `MISS`、复访 `HIT`。
- [ ] 资源的 `Content-Encoding` 为 `gzip` 或 `br`。
- [ ] ESA 证书为 `*.beargod.cool` 且在有效期内，自动续期正常。
- [ ] 浏览器登录、上传照片、时间线显示缩略图。
- [ ] 回源规则只匹配 `hs.beargod.cool`，未改动 `beargod.cool` 根站点其他业务。
