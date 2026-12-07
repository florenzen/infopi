// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

import js from "@eslint/js";
import playwright from "eslint-plugin-playwright";
import { defineConfig } from "eslint/config";
import tseslint from "typescript-eslint";

export default defineConfig(
  { ignores: ["node_modules/", "target/", "crates/web/dist/"] },
  js.configs.recommended,
  tseslint.configs.strictTypeChecked,
  {
    languageOptions: {
      parserOptions: {
        projectService: true,
        tsconfigRootDir: import.meta.dirname,
      },
    },
  },
  { files: ["e2e/**/*.spec.ts"], ...playwright.configs["flat/recommended"] },
  { files: ["**/*.mjs"], ...tseslint.configs.disableTypeChecked },
);
