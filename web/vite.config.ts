import { defineConfig } from 'vite'

export default defineConfig({
  base: './',
  server: { fs: { allow: ['.', '../examples'] } },
  worker: { format: 'es' },
  build: { assetsInlineLimit: 0 },
})
