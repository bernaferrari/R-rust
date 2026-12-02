import { defineConfig, devices } from "@playwright/test"

const preview = process.env.RPORT_TEST_DIST === "1"
const baseURL = `http://127.0.0.1:${preview ? 4173 : 5173}`

export default defineConfig({
  testDir: "./tests",
  // These journeys use the public UI, including the emitted worker and Wasm.
  testMatch: preview ? ["**/pages.spec.ts", "**/console.spec.ts"] : undefined,
  timeout: 45_000,
  // A request's wall-clock budget includes Wasm initialization and evaluation.
  // Give each CI session its own execution slot on the hosted runner.
  workers: process.env.CI ? 1 : undefined,
  use: { baseURL, trace: "retain-on-failure" },
  webServer: {
    command: preview
      ? "pnpm preview --host 127.0.0.1 --port 4173 --strictPort"
      : "pnpm dev --host 127.0.0.1 --port 5173 --strictPort",
    url: baseURL,
    reuseExistingServer: !preview && !process.env.CI,
    timeout: 120_000,
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
})
