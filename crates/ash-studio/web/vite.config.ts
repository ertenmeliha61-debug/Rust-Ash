import react from '@vitejs/plugin-react'
import { viteSingleFile } from 'vite-plugin-singlefile'
import { defineConfig } from 'vitest/config'

// The page is one file, which `ash-studio` has inside of its binary. It works under any path.
export default defineConfig({
  base: './',
  plugins: [react(), viteSingleFile()],
  build: {
    outDir: '../assets',
    emptyOutDir: true,
    target: 'es2024',
    chunkSizeWarningLimit: 1500,
    // The licences of what is in the page ask to be included.
    license: { fileName: 'licenses.md' },
  },
  server: {
    // `npm run dev` shows a backend that runs elsewhere, or the example in `src/fixtures` with `?fixture`.
    proxy: Object.fromEntries(['/blueprint.json', '/runs.json', '/types.ts'].map((path) => [path, process.env['ASH_STUDIO'] ?? 'http://127.0.0.1:4000/studio'])),
  },
  test: { environment: 'happy-dom', include: ['src/**/*.test.{ts,tsx}'] },
})
