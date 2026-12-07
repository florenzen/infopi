// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

// Starts the real server for the Playwright tests: a fresh data directory with one
// user, its own ports so a running `just server` doesn't get in the way.
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { resolve } from "node:path";
import {
  ADMIN_ADDR,
  BVG_ADDR,
  DATA_DIR,
  DISPLAY_ADDR,
  PASSWORD,
  SERVER,
  USER,
} from "./env.ts";

rmSync(DATA_DIR, { recursive: true, force: true });
mkdirSync(DATA_DIR, { recursive: true });

const added = spawnSync(
  SERVER,
  ["user", "--data-dir", DATA_DIR, "add", USER, "--password-stdin"],
  { input: PASSWORD, stdio: ["pipe", "inherit", "inherit"] },
);
if (added.status !== 0) {
  process.exit(added.status ?? 1);
}

// answers like v6.bvg.transport.rest, with the server tests' fixtures
const fixtures = resolve(
  import.meta.dirname,
  "../crates/server/tests/fixtures/departures",
);
const bvg = createServer((request, response) => {
  const url = new URL(request.url ?? "/", `http://${BVG_ADDR}`);
  const name =
    url.pathname === "/locations"
      ? "locations"
      : url.pathname.endsWith("/departures")
        ? "departures"
        : url.pathname.startsWith("/stops/")
          ? "stop"
          : undefined;
  if (name === undefined) {
    response.writeHead(404).end();
    return;
  }
  response
    .writeHead(200, { "content-type": "application/json" })
    .end(readFileSync(resolve(fixtures, `${name}.json`)));
});
const [bvgHost, bvgPort] = BVG_ADDR.split(":");
bvg.listen(Number(bvgPort), bvgHost);

const server = spawn(
  SERVER,
  [
    "serve",
    "--dev",
    "--data-dir",
    DATA_DIR,
    "--display-addr",
    DISPLAY_ADDR,
    "--admin-addr",
    ADMIN_ADDR,
  ],
  {
    stdio: "inherit",
    env: { ...process.env, INFOKIOSK_BVG_API: `http://${BVG_ADDR}/` },
  },
);
for (const signal of ["SIGINT", "SIGTERM"] as const) {
  process.on(signal, () => server.kill(signal));
}
server.on("exit", (code) => {
  bvg.close();
  process.exit(code ?? 0);
});
