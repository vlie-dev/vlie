// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Checks the npm pack file list and its version against the workspace.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { archiveName } from "../src/server.ts";

export const EXPECTED = ["LICENSE", "README.md", "lib/index.js", "package.json"];

/** The eight release archives and their sidecars in the published tarball. */
export function releaseFiles(version: string): string[] {
  return ["x64", "arm64"].flatMap((arch) =>
    [`linux-${arch}-glibc`, `linux-${arch}-musl`, `darwin-${arch}`, `win32-${arch}`].flatMap(
      (platform) => {
        const archive = `server/${archiveName(version, platform)}`;
        return [archive, `${archive}.sha256`];
      },
    ),
  );
}

/** The package's version, which must be the workspace's `X.Y.Z`. */
export function workspaceVersion(cargoToml: string): string | undefined {
  return /\[workspace\.package\][^[]*?\nversion = "([^"]+)"/.exec(cargoToml)?.[1];
}

if (import.meta.main) {
  const root = resolve(import.meta.dirname, "..");
  const packed = JSON.parse(
    execFileSync("npm", ["pack", "--dry-run", "--json"], { cwd: root, encoding: "utf8" }),
  ) as { files: { path: string }[] }[];
  const manifest = JSON.parse(readFileSync(resolve(root, "package.json"), "utf8")) as {
    version: string;
  };
  const files = (packed[0]?.files ?? []).map((file) => file.path).sort();
  const expected = process.argv.includes("--with-server")
    ? [...EXPECTED, ...releaseFiles(manifest.version)].sort()
    : EXPECTED;
  if (JSON.stringify(files) !== JSON.stringify(expected)) {
    console.error(`npm pack would publish ${files.join(", ")}, expected ${expected.join(", ")}.`);
    process.exit(1);
  }
  const version = workspaceVersion(readFileSync(resolve(root, "../../../Cargo.toml"), "utf8"));
  if (manifest.version !== version) {
    console.error(`package.json is ${manifest.version}, but the workspace is ${version}.`);
    process.exit(1);
  }
}
