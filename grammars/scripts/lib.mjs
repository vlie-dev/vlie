// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Helpers the check and derivation scripts share.
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { parse as parseToml } from "smol-toml";
import oniguruma from "vscode-oniguruma";

export const root = join(dirname(fileURLToPath(import.meta.url)), "..");

export async function readToml(path) {
  return parseToml(await readFile(join(root, path), "utf8"));
}

export async function readJson(path) {
  return JSON.parse(await readFile(join(root, path), "utf8"));
}

let onigLoaded;

/** Loads the Oniguruma WebAssembly build that VS Code's TextMate engine uses. */
export async function loadOniguruma() {
  if (!onigLoaded) {
    const require = createRequire(import.meta.url);
    const wasm = await readFile(
      require.resolve("vscode-oniguruma/release/onig.wasm"),
    );
    onigLoaded = oniguruma.loadWASM(wasm.buffer).then(() => oniguruma);
  }
  return onigLoaded;
}

/** Collects failures and exits 1 after reporting them all. */
export class Report {
  constructor(name) {
    this.name = name;
    this.failures = [];
  }

  fail(message) {
    this.failures.push(message);
  }

  finish(passMessage) {
    if (this.failures.length > 0) {
      for (const failure of this.failures) {
        console.error(`${this.name}: ${failure}`);
      }
      console.error(`${this.name}: ${this.failures.length} failure(s)`);
      process.exit(1);
    }
    console.log(`${this.name}: ${passMessage}`);
  }
}
