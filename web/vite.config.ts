import { defineConfig } from 'vite'

export default defineConfig({
  base: './',
  server: { fs: { allow: ['.', '../examples', '../docs'] } },
  worker: { format: 'es' },
  build: { assetsInlineLimit: 0 },
})
