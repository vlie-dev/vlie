// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Checks what `npm pack` would publish: the bundled entry point, the license
// and the readme, and nothing else; and that the package carries the
// workspace version.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

export const EXPECTED = ["LICENSE", "README.md", "lib/index.js", "package.json"];

/** The package's version, which must be the workspace's `X.Y.Z`. */
export function workspaceVersion(cargoToml: string): string | undefined {
  return /\[workspace\.package\][^[]*?\nversion = "([^"]+)"/.exec(cargoToml)?.[1];
}

if (import.meta.main) {
  const root = resolve(import.meta.dirname, "..");
  const packed = JSON.parse(
    execFileSync("npm", ["pack", "--dry-run", "--json"], { cwd: root, encoding: "utf8" }),
  ) as { files: { path: string }[] }[];
  const files = (packed[0]?.files ?? []).map((file) => file.path).sort();
  if (JSON.stringify(files) !== JSON.stringify(EXPECTED)) {
    console.error(`npm pack would publish ${files.join(", ")}, expected ${EXPECTED.join(", ")}.`);
    process.exit(1);
  }
  const manifest = JSON.parse(readFileSync(resolve(root, "package.json"), "utf8")) as {
    version: string;
  };
  const version = workspaceVersion(readFileSync(resolve(root, "../../../Cargo.toml"), "utf8"));
  if (manifest.version !== version) {
    console.error(`package.json is ${manifest.version}, but the workspace is ${version}.`);
    process.exit(1);
  }
}
