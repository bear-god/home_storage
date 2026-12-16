# ADR-0003：登录态用 HttpOnly Cookie + 服务端 session

- 状态：已接受
- 日期：2026-12-07
- 相关票据：#10

## 背景

前端在 `hs.beargod.cool`，API 在 `hs-api.beargod.cool`——**跨源但同站**。使用者是家人，凭证泄露的代价是全家照片。

## 决定

1. 登录态是服务端 session；凭证放在 host-only 的 `HttpOnly; Secure; SameSite=Lax` cookie 里，数据库只存 token 的 SHA-256。
2. 30 天滑动过期，每次请求按天续期；管理员可强制下线某成员的所有设备。
3. 跨源靠精确 CORS 白名单（带凭证）；CSRF 靠 `SameSite=Lax` + 写端点强制 `Content-Type: application/json`，不引入独立 CSRF token。
4. 只有 `/api/auth/login` 与 `/api/healthz` 不需要登录。

## 后果

- XSS 拿不到 token；撤销登录 = 删一行。
- 前端判断登录态只能靠 `/api/auth/me` 或列表请求的 401。
- cookie 只发给 API 域，前端域拿不到，缩小暴露面。
- 若日后前端搬到别的注册域（不是 `beargod.cool` 的子域），`SameSite=Lax` 失效，必须改成 `SameSite=None; Secure` 并重新评估 CSRF。

## 备选与被否原因

- **JWT + 刷新令牌**：撤销要黑名单，等于把 session 表换个地方存，还多一套过期逻辑。
- **localStorage 存 token**：任一 XSS 就是长期凭证泄露。
