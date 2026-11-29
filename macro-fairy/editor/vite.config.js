import { defineConfig } from 'vite'

// 前端与 Python 后端的联调方式：
//   npm run dev   → 5173，/api 代理到 127.0.0.1:8777（macrofairy editor 起的服务）
//   npm run build → dist/，由 macrofairy.server 直接托管
export default defineConfig({
  base: './',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
  server: {
    port: 5173,
    strictPort: false,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:8777',
        changeOrigin: true,
      },
    },
  },
})
