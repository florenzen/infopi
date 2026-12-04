// Starts the real server for the Playwright tests: a fresh data directory with one
// user, its own ports so a running `just server` doesn't get in the way.
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import {
  ADMIN_ADDR,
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
  { stdio: "inherit" },
);
for (const signal of ["SIGINT", "SIGTERM"] as const) {
  process.on(signal, () => server.kill(signal));
}
server.on("exit", (code) => process.exit(code ?? 0));
