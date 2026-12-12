import { defineConfig } from '@playwright/test'

// The tests share one fake controller and reset it before each test, so they run one at a time.
export default defineConfig({
  testDir: 'tests/e2e',
  timeout: 120_000,
  expect: { timeout: 30_000 },
  workers: 1,
  fullyParallel: false,
  retries: 0,
  forbidOnly: true,
  use: { trace: 'retain-on-failure', screenshot: 'only-on-failure', locale: 'de-CH' },
  outputDir: 'test-results',
  // the test Keycloak is `keycloak` inside the stack and on 127.0.0.1 for the browser. Chromium
  // draws text with coloured edges on a plain layer and grey edges on a layer of its own, and the
  // page layout decides which layer the header gets; --disable-lcd-text draws grey edges on every
  // layer, so two pictures of the header compare its design alone
  projects: [
    { name: 'chromium', use: { browserName: 'chromium', launchOptions: { args: ['--host-resolver-rules=MAP keycloak 127.0.0.1', '--disable-lcd-text'] } } },
    { name: 'firefox', use: { browserName: 'firefox', launchOptions: { firefoxUserPrefs: { 'network.dns.localDomains': 'keycloak' } } } }
  ]
})
