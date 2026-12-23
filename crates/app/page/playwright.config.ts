import { defineConfig, devices } from "@playwright/test";

const port = 4173;
// GitHub's computers take up to five times as long as a laptop. A test that only just passes here must pass there too.
const patience = process.env.CI ? 5 : 1;

export default defineConfig({
  testDir: "tests",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  reporter: "list",
  timeout: 20_000 * patience,
  expect: { timeout: 3_000 * patience },
  use: { baseURL: `http://localhost:${port}`, viewport: { width: 1000, height: 700 } },
  // The engines that the window has on Windows, and on macOS and Linux.
  projects: [
    { name: "chromium", use: { browserName: "chromium", userAgent: devices["Desktop Edge"].userAgent } },
    { name: "webkit", use: { browserName: "webkit" } },
  ],
  webServer: {
    // Built each time, so that the tests never see an older page.
    command: `npx vite build && npx vite preview --port ${port} --strictPort`,
    port,
    reuseExistingServer: false,
  },
});
