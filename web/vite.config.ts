import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'

// https://vite.dev/config/
export default defineConfig({
  plugins: [react()],
  server: { host: true, proxy: { '/api': process.env.COURTSIDE_API ?? 'http://127.0.0.1:8080' } },
  test: {
    environment: 'jsdom',
  },
})
