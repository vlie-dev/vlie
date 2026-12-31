// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Builds one package per platform from the server's release assets.
//
//   node scripts/package.ts --assets <dir> [--out <dir>]
//
// <dir> holds the eight archives of the server release of this extension's
// version and its SHA256SUMS.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import {
  PLATFORMS,
  archiveName,
  bundle,
  extractServer,
  packageVersion,
  parseChecksums,
  verifyArchive,
} from "./release-assets.ts";

const root = resolve(import.meta.dirname, "..");
const { values } = parseArgs({
  options: { assets: { type: "string" }, out: { type: "string", default: "out" } },
});
if (!values.assets) {
  throw new Error("Pass --assets <dir>, the directory holding the server's release assets.");
}
const assets = resolve(values.assets);
const out = resolve(values.out);
const { version, args: versionArgs } = packageVersion(root);

const sumsFile = join(assets, "SHA256SUMS");
if (!existsSync(sumsFile)) {
  throw new Error(`${assets} holds no SHA256SUMS.`);
}
const sums = parseChecksums(readFileSync(sumsFile, "utf8"));
const missing = PLATFORMS.map((p) => archiveName(version, p)).filter(
  (name) => !existsSync(join(assets, name)),
);
if (missing.length > 0) {
  throw new Error(`The server's release ${version} lacks ${missing.join(", ")}.`);
}
for (const platform of PLATFORMS) {
  await verifyArchive(join(assets, archiveName(version, platform)), sums);
}

const serverDir = join(root, "server");
const vsce = (args: string[]) =>
  execFileSync(
    "npm",
    ["exec", "--", "vsce", "package", "--no-dependencies", ...versionArgs, ...args],
    {
      cwd: root,
      stdio: "inherit",
    },
  );

mkdirSync(out, { recursive: true });
bundle(root);
try {
  for (const platform of PLATFORMS) {
    rmSync(serverDir, { recursive: true, force: true });
    await extractServer(join(assets, archiveName(version, platform)), platform, serverDir);
    // The list of files includes the server that was just unpacked.
    execFileSync("node", ["scripts/check-package.ts"], { cwd: root, stdio: "inherit" });
    vsce(["--target", platform, "--out", join(out, `vlie-${version}-${platform}.vsix`)]);
  }
} finally {
  rmSync(serverDir, { recursive: true, force: true });
}
