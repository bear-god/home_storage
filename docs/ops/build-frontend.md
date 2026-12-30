# 编译前端制品

本页说明如何编译前端静态制品并设置构建变量。制品由 `web/` 目录生成。

## 前置条件

- Node.js 22 或更高版本。

## 编译

在仓库根目录执行：

```bash
cd web
npm ci
npm run typecheck
npm test
npm run build
```

构建产物输出到 `web/dist/`，包含 `index.html` 与 `assets/` 下带内容哈希的文件。前端使用 hash 路由，静态托管只需提供 `/` 与 `assets/`。

## 构建变量

| 变量 | 必填 | 说明 |
|---|---|---|
| `VITE_API_BASE` | 否 | 后端 API 的源，例如 `https://api.example.com`；留空表示与前端同源。构建时注入，不带结尾斜杠。 |

API 与前端不同源时，在构建命令前设置变量：

```bash
VITE_API_BASE=https://api.example.com npm run build
```

`VITE_API_BASE` 在构建阶段写入产物，修改后必须重新构建。本地开发留空，`web/vite.config.ts` 把 `/api` 代理到 `http://127.0.0.1:8080`。
