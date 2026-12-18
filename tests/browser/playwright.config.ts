import { defineConfig } from '@playwright/test'

const baseURL = 'http://127.0.0.1:1431'

export default defineConfig({
  use: {
    baseURL, locale: 'en-US', colorScheme: 'light',
    launchOptions: { executablePath: process.env.RELAY_TEST_CHROMIUM },
  },
  outputDir: '../../.cache/browser',
  webServer: {
    command: 'pnpm exec vite --host 127.0.0.1 --port 1431 --strictPort',
    cwd: '../..',
    url: baseURL,
  },
})
