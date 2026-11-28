import { defineConfig } from "@playwright/test";

// E2E runs against the real binary (`token-autopsy dashboard --demo`), started in
// e2e/global-setup.ts. Locally it drives the system Edge (no browser download);
// in CI it uses Playwright's Chromium (`playwright install chromium`).
const channel = process.env.PW_CHANNEL ?? (process.platform === "win32" && !process.env.CI ? "msedge" : undefined);

export default defineConfig({
  testDir: "e2e",
  globalSetup: "./e2e/global-setup.ts",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  timeout: 30_000,
  use: {
    channel,
    headless: true,
    viewport: { width: 1280, height: 800 },
    locale: "en-US",
  },
});
