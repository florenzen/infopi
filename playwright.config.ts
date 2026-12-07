// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

import { defineConfig, devices } from "@playwright/test";
import { ADMIN_ADDR } from "./e2e/env.ts";

export default defineConfig({
  testDir: "e2e",
  // one server and one config for all tests
  workers: 1,
  forbidOnly: !!process.env.CI,
  reporter: [["list"]],
  outputDir: "target/playwright",
  use: {
    baseURL: `https://${ADMIN_ADDR}`,
    // the server's self-signed dev certificate
    ignoreHTTPSErrors: true,
    locale: "en-US",
    trace: "retain-on-failure",
  },
  projects: [
    { name: "phone", use: { ...devices["Pixel 7"] } },
    { name: "iphone", use: { ...devices["iPhone 15"] } },
    { name: "firefox", use: { ...devices["Desktop Firefox"] } },
  ],
  webServer: {
    command: "node e2e/serve.ts",
    url: `https://${ADMIN_ADDR}/healthz`,
    ignoreHTTPSErrors: true,
    reuseExistingServer: false,
    stdout: "pipe",
  },
});
