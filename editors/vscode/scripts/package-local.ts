// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Builds one unpublished package on this machine (REQ-0962).
//
//   node scripts/package-local.ts [--server <vlie>] [--out <dir>]
//
// With --server it bundles that binary for this machine's platform, once its
// `vlie version` matches the extension's version (REQ-0963). Without it, it
// builds the fallback package, which finds `vlie` on PATH or through
// vlie.server.path. It publishes nothing.
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { PLATFORMS, binaryName, packageVersion, type Platform } from "./release-assets.ts";

/** This machine's package target, as Visual Studio Code names it. */
export function localPlatform(platform: string, arch: string, alpine: boolean): Platform {
  const target = `${alpine ? "alpine" : platform}-${arch}`;
  const known = PLATFORMS.find((p) => p === target);
  if (!known) {
    throw new Error(`Vlie publishes no server for ${platform}-${arch}.`);
  }
  return known;
}

/** The local package's file name; `-local` is only in the name, never in the version. */
export function localPackageName(version: string, platform: Platform | undefined): string {
  return platform ? `vlie-${version}-${platform}-local.vsix` : `vlie-${version}-local.vsix`;
}

/** Fails unless `vlie version` printed `vlie <version>` for the extension's own version. */
export function checkVersion(output: string, version: string): void {
  const printed =
    /^vlie ((?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?)$/.exec(
      output.trim(),
    )?.[1];
  if (!printed) {
    throw new Error(`The binary printed ${JSON.stringify(output.trim())}, not \`vlie <version>\`.`);
  }
  if (printed !== version) {
    throw new Error(
      `The binary is vlie ${printed}, and the extension is ${version}. Bundle a vlie ${version}, or build the fallback package and set vlie.server.path.`,
    );
  }
}

if (import.meta.main) {
  const root = resolve(import.meta.dirname, "..");
  const { values } = parseArgs({
    options: { server: { type: "string" }, out: { type: "string", default: "." } },
  });
  const { version, args: versionArgs } = packageVersion(root);
  const out = resolve(values.out);
  const serverDir = join(root, "server");
  const vsce = (args: string[]) =>
    execFileSync(
      "npm",
      ["exec", "--", "vsce", "package", "--no-dependencies", ...versionArgs, ...args],
      {
        cwd: root,
        stdio: ["ignore", "inherit", "inherit"],
      },
    );
  try {
    mkdirSync(out, { recursive: true });
    if (values.server) {
      const server = resolve(values.server);
      checkVersion(execFileSync(server, ["version"], { encoding: "utf8" }), version);
      const platform = localPlatform(
        process.platform,
        process.arch,
        existsSync("/etc/alpine-release"),
      );
      rmSync(serverDir, { recursive: true, force: true });
      mkdirSync(serverDir);
      const target = join(serverDir, binaryName(platform));
      copyFileSync(server, target);
      chmodSync(target, 0o755);
      execFileSync("node", ["scripts/check-package.ts"], { cwd: root, stdio: "inherit" });
      vsce(["--target", platform, "--out", join(out, localPackageName(version, platform))]);
    } else {
      rmSync(serverDir, { recursive: true, force: true });
      vsce(["--out", join(out, localPackageName(version, undefined))]);
    }
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  } finally {
    rmSync(serverDir, { recursive: true, force: true });
  }
}
