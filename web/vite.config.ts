import { defineConfig } from 'vite'
import tailwindcss from '@tailwindcss/vite'

// 骨架阶段刻意不引 @vitejs/plugin-react：
// 它主要带来 Fast Refresh；JSX 的 automatic runtime 由 tsconfig 的
// `"jsx": "react-jsx"` 决定，Vite 会照它走 esbuild。
// 等交互密集起来、需要热更新时再把 plugin 加回来。
export default defineConfig({
  plugins: [tailwindcss()],
  server: {
    // 本地开发时把 /api 代理到后端，生产环境走 VITE_API_BASE（#13）。
    proxy: { '/api': 'http://127.0.0.1:8080' },
  },
})
