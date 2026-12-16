import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { viteSingleFile } from 'vite-plugin-singlefile'

export default defineConfig({
  plugins: [react(), tailwindcss(), viteSingleFile()],
  build: {
    target: 'es2020',
    cssCodeSplit: false,
    assetsInlineLimit: 100_000_000,
    chunkSizeWarningLimit: 4_000,
    reportCompressedSize: false,
  },
  server: {
    port: 5173,
    proxy: {
      '/cache': {
        target: 'http://127.0.0.1:8000',
        changeOrigin: false,
      },
    },
  },
})
