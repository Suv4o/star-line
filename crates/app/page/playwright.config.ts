import { defineConfig, devices } from "@playwright/test";

// GitHub's computers take up to five times as long as a laptop. A test that only just passes here must pass there too.
const patience = process.env.CI ? 5 : 1;

export default defineConfig({
  testDir: "tests",
  globalSetup: "./serve.ts",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  reporter: "list",
  timeout: 20_000 * patience,
  expect: { timeout: 3_000 * patience },
  use: { baseURL: process.env.STAR_LINE_PAGE, viewport: { width: 1280, height: 812 } },
  // The engines that the window has on Windows, and on macOS and Linux.
  projects: [
    { name: "chromium", use: { browserName: "chromium", userAgent: devices["Desktop Edge"].userAgent } },
    { name: "webkit", use: { browserName: "webkit" } },
  ],
});
