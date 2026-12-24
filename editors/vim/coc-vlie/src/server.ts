// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmod,
  mkdir,
  mkdtemp,
  readFile,
  realpath,
  rename,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import { dirname, join, posix, win32 } from "node:path";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);

/** The repository whose `v<version>` release carries the server archives. */
export const REPOSITORY = "vlie-dev/vlie";

/** Where a candidate `vlie` binary came from, which decides whether its version is checked. */
export type Source = "setting" | "release" | "path";

/** A candidate that was skipped, and why. */
export interface Tried {
  source: Source;
  path: string;
  reason: string;
}

/** A binary that printed `vlie <version>`. */
export interface Found {
  source: Source;
  path: string;
  version: string;
}

/** The C library a Linux build links, which picks the glibc or the musl archive. */
export type Libc = "glibc" | "musl";

/**
 * The release archive's platform for a Node.js platform and architecture, or
 * nothing when the release ships no archive for it (`release.yml`).
 */
export function archivePlatform(
  platform: NodeJS.Platform,
  arch: string,
  libc: Libc | undefined,
): string | undefined {
  if (arch !== "x64" && arch !== "arm64") {
    return undefined;
  }
  switch (platform) {
    case "linux":
      return `linux-${arch}-${libc ?? "glibc"}`;
    case "darwin":
    case "win32":
      return `${platform}-${arch}`;
    default:
      return undefined;
  }
}

/** The archive's file name: `vlie-<version>-<platform>`, a zip on Windows. */
export function archiveName(version: string, platform: string): string {
  return `vlie-${version}-${platform}.${platform.startsWith("win32-") ? "zip" : "tar.gz"}`;
}

/** The URL of a file in the release tagged `v<version>`, never the latest one. */
export function releaseUrl(version: string, file: string): string {
  return `https://github.com/${REPOSITORY}/releases/download/v${version}/${file}`;
}

/** The binary's name inside an archive and in the cache. */
export function binaryName(platform: string): string {
  return platform.startsWith("win32-") ? "vlie.exe" : "vlie";
}

function engineName(windows: boolean): string {
  return windows ? "vlied.exe" : "vlied";
}

async function hasSibling(client: string, windows: boolean): Promise<boolean> {
  try {
    const path = windows ? client : await realpath(client);
    return (await stat(join(dirname(path), engineName(windows)))).isFile();
  } catch {
    return false;
  }
}

/** The cached binary for a version and an archive platform. */
export function cachedBinary(storage: string, version: string, platform: string): string {
  const path = platform.startsWith("win32-") ? win32 : posix;
  return path.join(storage, "server", version, platform, binaryName(platform));
}

/** The digest a `sha256sum` sidecar lists for `name`, in lowercase hex. */
export function parseChecksum(sidecar: string, name: string): string | undefined {
  for (const line of sidecar.split(/\r?\n/)) {
    const match = /^([0-9a-fA-F]{64}) [ *](.+)$/.exec(line.trim());
    if (match?.[2] === name) {
      return match[1]?.toLowerCase();
    }
  }
  return undefined;
}

/** Fails unless the bytes hash to the digest the sidecar lists for the archive. */
export function verifyChecksum(bytes: Uint8Array, sidecar: string, name: string): void {
  const expected = parseChecksum(sidecar, name);
  if (!expected) {
    throw new Error(`The checksum file lists no digest for ${name}.`);
  }
  const actual = createHash("sha256").update(bytes).digest("hex");
  if (actual !== expected) {
    throw new Error(`${name} has SHA-256 ${actual}, but the release lists ${expected}.`);
  }
}

const VERSION_LINE =
  /^vlie ((?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?)$/;

/**
 * Runs `<path> version` and returns what it printed, or nothing when the file
 * doesn't run.
 */
export async function probe(path: string): Promise<string | undefined> {
  try {
    const { stdout } = await execFileAsync(path, ["version"], { timeout: 5_000 });
    return stdout;
  } catch {
    return undefined;
  }
}

/** The version a `vlie version` output names, or nothing. */
export function parseVersion(output: string | undefined): string | undefined {
  return output === undefined ? undefined : VERSION_LINE.exec(output.trim())?.[1];
}

/** Unpacks the named files from an archive into a directory. */
export async function extractBinaries(
  archive: string,
  files: string[],
  into: string,
): Promise<void> {
  if (archive.endsWith(".zip")) {
    if (process.platform === "win32") {
      await execFileAsync("tar", ["-xf", archive, "-C", into, ...files]);
    } else {
      await execFileAsync("unzip", ["-o", "-q", archive, ...files, "-d", into]);
    }
  } else {
    await execFileAsync("tar", ["-xzf", archive, "-C", into, ...files]);
  }
}

/** What the lookup does to the machine; tests replace it. */
export interface Effects {
  probe(path: string): Promise<string | undefined>;
  hasEngine(path: string, windows: boolean): Promise<boolean>;
  download(url: string): Promise<Uint8Array>;
  extract(archive: string, files: string[], into: string): Promise<void>;
}

export const realEffects: Effects = {
  probe,
  async download(url) {
    const response = await fetch(url, { signal: AbortSignal.timeout(120_000) });
    if (!response.ok) {
      throw new Error(`GET ${url} answered ${response.status}.`);
    }
    return new Uint8Array(await response.arrayBuffer());
  },
  extract: extractBinaries,
  hasEngine: hasSibling,
};

async function bundledArchive(directory: string, archive: string) {
  try {
    const bytes = await readFile(join(directory, archive));
    const sidecar = await readFile(join(directory, `${archive}.sha256`), "utf8");
    return { bytes, sidecar };
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") {
      throw error;
    }
    return undefined;
  }
}

/**
 * Checks the bundled or downloaded archive, then installs the pair with one
 * directory rename. A cached copy missing either binary is replaced.
 */
export async function installRelease(
  storage: string,
  version: string,
  platform: string,
  effects: Effects,
  source: { bundle?: string; download: boolean } = { download: true },
): Promise<string> {
  const target = cachedBinary(storage, version, platform);
  const parent = join(storage, "server", version);
  const archive = archiveName(version, platform);
  let asset: { bytes: Uint8Array; sidecar: string } | undefined = source.bundle
    ? await bundledArchive(source.bundle, archive)
    : undefined;
  if (!asset) {
    if (!source.download) {
      throw new Error("has no working cached or bundled copy, and downloads are off");
    }
    const bytes = await effects.download(releaseUrl(version, archive));
    const sidecar = new TextDecoder().decode(
      await effects.download(releaseUrl(version, `${archive}.sha256`)),
    );
    asset = { bytes, sidecar };
  }
  await mkdir(parent, { recursive: true });
  verifyChecksum(asset.bytes, asset.sidecar, archive);
  const scratch = await mkdtemp(join(parent, ".install-"));
  try {
    const windows = platform.startsWith("win32-");
    const client = binaryName(platform);
    const files = [client, engineName(windows)];
    const staged = join(scratch, "unpacked");
    await mkdir(staged);
    const archivePath = join(scratch, archive);
    await writeFile(archivePath, asset.bytes);
    await effects.extract(archivePath, files, staged);
    const binary = join(staged, client);
    if (!(await hasSibling(binary, windows))) {
      throw new Error(`${archive} has no sibling engine.`);
    }
    if (!windows) {
      for (const file of files) {
        await chmod(join(staged, file), 0o755);
      }
    }
    if (parseVersion(await effects.probe(binary)) !== version) {
      throw new Error(`The binary in ${archive} doesn't print \`vlie ${version}\`.`);
    }
    const destination = join(parent, platform);
    const installed = async () =>
      (await effects.hasEngine(target, windows)) &&
      parseVersion(await effects.probe(target)) === version;
    try {
      await rename(staged, destination);
    } catch {
      // Either another window installed the same release first, or a broken
      // copy is in the way.
      if (!(await installed())) {
        await rm(destination, { recursive: true, force: true });
        try {
          await rename(staged, destination);
        } catch (error) {
          if (!(await installed())) {
            throw error;
          }
        }
      }
    }
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
  return target;
}

/** What the lookup reads from the editor and the process. */
export interface LookupInput {
  /** The user's own `vlie.server.path`, from user-level settings only. */
  setting: string | undefined;
  /** The extension's exact version, the release the lookup installs. */
  version: string;
  /** Whether a missing matching release may be downloaded. */
  download: boolean;
  /** The directory containing the release archives shipped in the npm package. */
  bundle?: string;
  /** A directory the extension owns, where releases are cached. */
  storage: string;
  platform: NodeJS.Platform;
  arch: string;
  libc: Libc | undefined;
  /** The `PATH` environment variable. */
  envPath: string | undefined;
}

/** The binary found, and every place skipped before it. */
export interface Lookup {
  found?: Found;
  tried: Tried[];
}

/**
 * Looks for `vlie` in the order SPC-0880 states: the user's path, the
 * `v<version>` release (cached, bundled, or downloaded), then `PATH`.
 * The first pair whose client prints `vlie <version>` wins; each one skipped
 * before it is listed, so a refusal names every place searched.
 */
export async function locateServer(
  input: LookupInput,
  effects: Effects = realEffects,
): Promise<Lookup> {
  const tried: Tried[] = [];
  const windows = input.platform === "win32";
  const attempt = async (source: Source, path: string): Promise<Found | undefined> => {
    const output = await effects.probe(path);
    if (output === undefined) {
      tried.push({ source, path, reason: "doesn't run" });
      return undefined;
    }
    const version = parseVersion(output);
    if (!version) {
      tried.push({ source, path, reason: "doesn't print `vlie <version>`" });
      return undefined;
    }
    if (!(await effects.hasEngine(path, windows))) {
      tried.push({ source, path, reason: "has no sibling engine" });
      return undefined;
    }
    return { source, path, version };
  };

  const setting = input.setting?.trim();
  if (setting) {
    const found = await attempt("setting", setting);
    if (found) {
      return { found, tried };
    }
  }

  const platform = archivePlatform(input.platform, input.arch, input.libc);
  if (!platform) {
    tried.push({
      source: "release",
      path: `v${input.version}`,
      reason: `has no archive for ${input.platform} ${input.arch}`,
    });
  } else {
    const cached = cachedBinary(input.storage, input.version, platform);
    // A missing or broken copy is no news: it's installed again below.
    const version = parseVersion(await effects.probe(cached));
    let found: Found | undefined =
      version === input.version && (await effects.hasEngine(cached, windows))
        ? { source: "release", path: cached, version }
        : undefined;
    if (!found) {
      try {
        const path = await installRelease(input.storage, input.version, platform, effects, {
          ...(input.bundle ? { bundle: input.bundle } : {}),
          download: input.download,
        });
        found = await attempt("release", path);
      } catch (error) {
        tried.push({
          source: "release",
          path: releaseUrl(input.version, archiveName(input.version, platform)),
          reason: error instanceof Error ? error.message : String(error),
        });
      }
    }
    if (found) {
      return { found, tried };
    }
  }

  const path = windows ? win32 : posix;
  const exe = windows ? "vlie.exe" : "vlie";
  for (const dir of (input.envPath ?? "").split(path.delimiter)) {
    if (dir) {
      const found = await attempt("path", path.join(dir, exe));
      if (found) {
        return { found, tried };
      }
    }
  }
  return { tried };
}

function majorMinor(version: string): [number, number] | undefined {
  const match = /^v?(\d+)\.(\d+)\./.exec(version.trim());
  return match ? [Number(match[1]), Number(match[2])] : undefined;
}

/** Whether two versions differ in the major or minor number; one that doesn't parse differs. */
export function differsInMajorOrMinor(a: string, b: string): boolean {
  const left = majorMinor(a);
  const right = majorMinor(b);
  return !left || !right || left[0] !== right[0] || left[1] !== right[1];
}

/**
 * The warning for a server the extension didn't install whose version differs
 * from its own in the major or minor number (REQ-9968), or nothing. A server
 * from the matching release is exact by construction.
 */
export function versionWarning(
  server: Pick<Found, "source" | "path">,
  serverVersion: string | undefined,
  ownVersion: string,
): string | undefined {
  if (server.source === "release") {
    return undefined;
  }
  if (serverVersion !== undefined && !differsInMajorOrMinor(serverVersion, ownVersion)) {
    return undefined;
  }
  return `Vlie ${ownVersion} started the server at ${server.path}, which reports version ${serverVersion ?? "none"}. Their major or minor versions differ, so some features can behave differently.`;
}

/** The refusal for a lookup that found no binary: every place searched, and where to get one. */
export function missingServerMessage(tried: Tried[], version: string): string {
  const searched = tried.map((t) => `  ${t.source}: ${t.path} (${t.reason})`).join("\n");
  return `No Vlie ${version} server found. Searched:\n${searched}\nInstall the matching release from https://github.com/${REPOSITORY}/releases/tag/v${version}, or set "vlie.server.path".`;
}

/** The server's environment: the editor's, plus each string entry of `vlie.server.env`. */
export function serverEnv(base: NodeJS.ProcessEnv, setting: unknown): NodeJS.ProcessEnv {
  const env = { ...base };
  if (typeof setting === "object" && setting !== null && !Array.isArray(setting)) {
    for (const [name, value] of Object.entries(setting)) {
      if (typeof value === "string") {
        env[name] = value;
      }
    }
  }
  return env;
}
