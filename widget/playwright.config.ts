import { defineConfig } from '@playwright/test';

const widgetPort = process.env.HOPON_TEST_WIDGET_PORT ?? '15173';

export default defineConfig({
  testDir: './tests/browser',
  fullyParallel: false,
  workers: 1,
  timeout: 30_000,
  use: {
    baseURL: `http://localhost:${widgetPort}`,
    trace: 'retain-on-failure',
    connectOptions: process.env.HOPON_BROWSER_WS_ENDPOINT ? {
      wsEndpoint: process.env.HOPON_BROWSER_WS_ENDPOINT,
      exposeNetwork: '<loopback>',
    } : undefined,
  },
  webServer: [
    { command: 'node scripts/serve.mjs', url: `http://127.0.0.1:${widgetPort}`, env: { PORT: widgetPort }, reuseExistingServer: false },
    {
      command: 'node tests/backend.mjs',
      url: 'http://127.0.0.1:8080/health/ready',
      timeout: 30_000,
      reuseExistingServer: false,
      gracefulShutdown: { signal: 'SIGTERM', timeout: 45_000 },
    },
  ],
});
