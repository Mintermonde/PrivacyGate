import { defineConfig } from "@playwright/test"

const baseURL = "http://127.0.0.1:4179"
export default defineConfig({
  testDir: "tests",
  testMatch: "**/*.spec.ts",
  webServer: { command: "npm run preview -- --port 4179", url: baseURL },
  use: { baseURL, serviceWorkers: "block" },
  projects: [
    { name: "desktop", use: { viewport: { width: 1440, height: 900 } } },
    { name: "mobile", use: { viewport: { width: 360, height: 800 }, isMobile: true, hasTouch: true } },
  ],
})
