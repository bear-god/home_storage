import { defineConfig } from 'vite'

// 骨架阶段刻意不引 @vitejs/plugin-react：
// 它主要带来 Fast Refresh，而 automatic JSX 由 esbuild 直接处理即可。
// 等真正写 UI（#21）时如果需要 Fast Refresh 再加回来。
export default defineConfig({
  esbuild: { jsx: 'automatic' },
  server: {
    // 本地开发时把 /api 代理到后端，生产环境走 VITE_API_BASE（#13）。
    proxy: { '/api': 'http://127.0.0.1:8080' },
  },
})
