import { defineConfig } from 'vite'

// 骨架阶段刻意不引 @vitejs/plugin-react：
// 它主要带来 Fast Refresh；JSX 的 automatic runtime 由 tsconfig 的
// `"jsx": "react-jsx"` 决定，Vite 会照它走 esbuild，不需要在这里重复配置。
// 等真正写 UI（#21）时如果需要 Fast Refresh 再把 plugin 加回来。
export default defineConfig({
  server: {
    // 本地开发时把 /api 代理到后端，生产环境走 VITE_API_BASE（#13）。
    proxy: { '/api': 'http://127.0.0.1:8080' },
  },
})
