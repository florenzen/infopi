// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

import { resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");

export const SERVER = resolve(root, "target/debug/infokiosk-server");
export const DATA_DIR = resolve(root, "target/e2e-data");
export const DISPLAY_ADDR = "127.0.0.1:18081";
export const ADMIN_ADDR = "127.0.0.1:18443";
/** stands in for v6.bvg.transport.rest */
export const BVG_ADDR = "127.0.0.1:18082";
export const USER = "admin";
export const PASSWORD = "e2e test password";
