// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFile, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { chmod, copyFile, mkdir, mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { promisify } from "node:util";

const run = promisify(execFile);

export const SERVER_NOTICES = "THIRD-PARTY-NOTICES.txt";

/** Bundles the extension as a package ships it. `vsce` packages what this wrote. */
export function bundle(root: string): void {
  execFileSync("npm", ["run", "build", "--", "--minify"], {
    cwd: root,
    stdio: ["ignore", "inherit", "inherit"],
  });
}

/** Reads the full release version and the corresponding VSCE arguments. */
export function packageVersion(root: string, offline = false): { version: string; args: string[] } {
  const manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as {
    version: string;
    vlieVersion: string;
  };
  // CI names an xtask that is built already.
  const [program, ...first] = process.env.VLIE_XTASK
    ? [process.env.VLIE_XTASK]
    : ["cargo", "--locked", "xtask"];
  const field = (name: string) =>
    execFileSync(program, [...first, "release-version", manifest.vlieVersion, name], {
      cwd: root,
      encoding: "utf8",
      env: offline ? { ...process.env, CARGO_NET_OFFLINE: "true" } : process.env,
    }).trim();
  if (field("numeric") !== manifest.version) {
    throw new Error(`The VS Code manifest version does not match ${manifest.vlieVersion}.`);
  }
  return {
    version: manifest.vlieVersion,
    args: field("prerelease") === "true" ? ["--pre-release"] : [],
  };
}

/** The native targets supported by the extension. */
export const PLATFORMS = [
  "win32-x64",
  "win32-arm64",
  "linux-x64",
  "linux-arm64",
  "alpine-x64",
  "alpine-arm64",
  "darwin-x64",
  "darwin-arm64",
] as const;

export type Platform = (typeof PLATFORMS)[number];

/** The server archive's platform for an extension target (`linux-x64` ships the glibc build). */
export function archivePlatform(platform: Platform): string {
  return platform.startsWith("alpine-")
    ? `linux-${platform.slice("alpine-".length)}-musl`
    : platform.startsWith("linux-")
      ? `${platform}-glibc`
      : platform;
}

/** The server's archive name for a platform: `vlie-<version>-<platform>`, zip on Windows. */
export function archiveName(version: string, platform: Platform): string {
  return `vlie-${version}-${archivePlatform(platform)}.${platform.startsWith("win32") ? "zip" : "tar.gz"}`;
}

/** The binary's name inside an archive and inside the extension's `server/` directory. */
export function binaryName(platform: Platform): "vlie" | "vlie.exe" {
  return platform.startsWith("win32") ? "vlie.exe" : "vlie";
}

/** The engine's name, which `vlie` runs from its own directory. */
export function engineName(platform: Platform): "vlied" | "vlied.exe" {
  return platform.startsWith("win32") ? "vlied.exe" : "vlied";
}

/** Reads `SHA256SUMS`, as `sha256sum` writes it, into a map of file name to checksum. */
export function parseChecksums(text: string): Map<string, string> {
  const sums = new Map<string, string>();
  for (const line of text.split("\n")) {
    const match = /^([0-9a-f]+)\s+\*?(.+)$/i.exec(line.trim());
    if (match?.[1] && match[2]) {
      sums.set(match[2], match[1].toLowerCase());
    }
  }
  return sums;
}

/** Fails unless the archive's SHA-256 is the one `SHA256SUMS` lists for its name. */
export async function verifyArchive(archive: string, sums: Map<string, string>): Promise<void> {
  const name = basename(archive);
  const expected = sums.get(name);
  if (!expected) {
    throw new Error(`SHA256SUMS lists no checksum for ${name}.`);
  }
  const actual = createHash("sha256")
    .update(await readFile(archive))
    .digest("hex");
  if (actual !== expected) {
    throw new Error(`${name} has checksum ${actual}, and SHA256SUMS lists ${expected}.`);
  }
}

/**
 * Unpacks the platform's pair and notices into `serverDir`. Both binaries are
 * executable everywhere but Windows. Returns the client path.
 */
export async function extractServer(
  archive: string,
  platform: Platform,
  serverDir: string,
): Promise<string> {
  const binaries = [binaryName(platform), engineName(platform)];
  const scratch = await mkdtemp(join(tmpdir(), "vlie-extract-"));
  try {
    if (archive.endsWith(".zip")) {
      await run("unzip", ["-o", "-q", archive, ...binaries, SERVER_NOTICES, "-d", scratch]);
    } else {
      await run("tar", ["-xzf", archive, "-C", scratch, ...binaries, SERVER_NOTICES]);
    }
    if (!(await readFile(join(scratch, SERVER_NOTICES), "utf8")).trim()) {
      throw new Error(`${archive} has empty server notices.`);
    }
    await mkdir(serverDir, { recursive: true });
    for (const binary of binaries) {
      const target = join(serverDir, binary);
      await copyFile(join(scratch, binary), target);
      if (!platform.startsWith("win32")) {
        await chmod(target, 0o755);
      }
    }
    await copyFile(join(scratch, SERVER_NOTICES), join(serverDir, SERVER_NOTICES));
    return join(serverDir, binaryName(platform));
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}
