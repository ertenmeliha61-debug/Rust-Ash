import { defineConfig } from '@playwright/test'

const PORT = '4010'

/** The page as it is in the binary, with the example shop behind it. Needs Chrome, and `npm run build` before. */
export default defineConfig({
  testDir: 'tests',
  fullyParallel: true,
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    channel: 'chrome',
    viewport: { width: 1440, height: 900 },
    contextOptions: { reducedMotion: 'reduce' },
  },
  webServer: {
    command: 'cargo run -p ash-studio --example shop',
    cwd: '../../..',
    env: { PORT, SHOP_STUDIO: 'alone' },
    url: `http://127.0.0.1:${PORT}/studio/blueprint.json`,
    timeout: 600_000,
  },
})
