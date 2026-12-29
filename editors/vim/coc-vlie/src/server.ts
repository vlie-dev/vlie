// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import {
  access,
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
import {
  candidates,
  projectCandidates,
  systemCandidate,
  type Source as CandidateSource,
  type SourceMode,
  type Which,
} from "./lookup.ts";
import { compatible, inspect, type Inspection } from "./protocol.ts";

const execFileAsync = promisify(execFile);

/** The repository whose `v<version>` release carries the server archives. */
export const REPOSITORY = "vlie-dev/vlie";

/** Where a candidate `vlie` binary came from, which decides whether its version is checked. */
export type Source = Exclude<CandidateSource, "bundled"> | "release";

/** A candidate that was skipped, and why. */
export interface Tried {
  source: Source;
  path: string;
  reason: string;
}

/** A binary that printed `vlie <version>`. */
export interface Found extends Inspection {
  source: Source;
  path: string;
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

/**
 * Runs `<path> version --json` and returns what it printed, or nothing when the file
 * doesn't run.
 */
export async function probe(path: string, env?: NodeJS.ProcessEnv): Promise<string | undefined> {
  try {
    const { stdout } = await execFileAsync(path, ["version", "--json"], { timeout: 5_000, env });
    return stdout;
  } catch {
    return undefined;
  }
}

/** The version a `vlie version --json` output names, or nothing. */
export function parseVersion(output: string | undefined): string | undefined {
  return inspect(output)?.version;
}

/** Find an archive utility in the operating system's own directories. */
async function archiveUtility(name: string): Promise<string> {
  const paths =
    process.platform === "win32"
      ? [join(process.env["SystemRoot"] ?? "C:\\Windows", "System32", `${name}.exe`)]
      : [`/usr/bin/${name}`, `/bin/${name}`];
  for (const path of paths) {
    try {
      await access(path);
      return path;
    } catch {
      /* try the next system directory */
    }
  }
  throw new Error(`System archive utility ${name} is unavailable.`);
}

/** Unpacks the named files using an operating-system archive utility. */
export async function extractBinaries(
  archive: string,
  files: string[],
  into: string,
): Promise<void> {
  if (archive.endsWith(".zip") && process.platform !== "win32") {
    await execFileAsync(await archiveUtility("unzip"), ["-o", "-q", archive, ...files, "-d", into]);
  } else {
    await execFileAsync(await archiveUtility("tar"), [
      archive.endsWith(".zip") ? "-xf" : "-xzf",
      archive,
      "-C",
      into,
      ...files,
    ]);
  }
}

/** What the lookup does to the machine; tests replace it. */
export interface Effects {
  resolveTool?: Which;
  probe(path: string, env?: NodeJS.ProcessEnv): Promise<string | undefined>;
  hasEngine(path: string, windows: boolean): Promise<boolean>;
  download(url: string): Promise<Uint8Array>;
  extract(archive: string, files: string[], into: string): Promise<void>;
}

export const realEffects: Effects = {
  probe,
  // curl, not fetch: it honors the proxy variables and the system's
  // certificates, which Node doesn't read by itself.
  async download(url) {
    const { stdout } = await execFileAsync(
      "curl",
      ["--fail", "--silent", "--show-error", "--location", "--max-time", "120", url],
      { encoding: "buffer", maxBuffer: 1024 * 1024 * 1024, windowsHide: true },
    );
    return new Uint8Array(stdout);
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
  trusted?: boolean;
  source?: SourceMode;
  home?: string;
  env?: NodeJS.ProcessEnv;
  root?: string;
  remote?: string;
}

/** The binary found, and every place skipped before it. */
export interface Lookup {
  found?: Found;
  tried: Tried[];
}

/**
 * Resolves the configured path, trusted project and system installations,
 * and finally the matching release, honoring the source policy.
 * Each skipped candidate is recorded for diagnostics.
 */
export async function locateServer(
  input: LookupInput,
  effects: Effects = realEffects,
): Promise<Lookup> {
  const tried: Tried[] = [];
  const probed = new Set<string>();
  const windows = input.platform === "win32";
  const attempt = async (source: Source, path: string): Promise<Found | undefined> => {
    if (probed.has(path)) return undefined;
    probed.add(path);
    const output = await effects.probe(path, input.env);
    if (output === undefined) {
      tried.push({ source, path, reason: "doesn't run" });
      return undefined;
    }
    const inspection = inspect(output);
    if (!inspection) {
      tried.push({ source, path, reason: "invalid version inspection" });
      return undefined;
    }
    if (!(await effects.hasEngine(path, windows))) {
      tried.push({ source, path, reason: "has no sibling engine" });
      return undefined;
    }
    if (!input.remote && inspection.daemon !== "remote" && !compatible(inspection.protocol)) {
      tried.push({ source, path, reason: `incompatible protocol ${String(inspection.protocol)}` });
      return undefined;
    }
    return { source, path, ...inspection };
  };

  const setting = input.setting?.trim();
  if (setting) {
    const found = await attempt("setting", setting);
    if (found) {
      return { found, tried };
    }
  }

  const lookup = { ...input, extensionPath: "" };
  for (const candidate of await projectCandidates(lookup, effects.resolveTool)) {
    if (candidate.source === "bundled") continue;
    const found = await attempt(candidate.source, candidate.path);
    if (found) return { found, tried };
  }
  let system: Found | undefined;
  for (const candidate of candidates(lookup)) {
    if (candidate.source === "setting" || candidate.source === "bundled") continue;
    const resolved = await systemCandidate(candidate, lookup, effects.resolveTool);
    const found = await attempt(candidate.source, resolved.path);
    if (found?.daemon === "local" || found?.daemon === "remote" || (found && input.remote))
      return { found, tried };
    system ??= found;
  }
  if (system) return { found: system, tried };
  if (input.source === "system") return { tried };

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
    const inspection = inspect(await effects.probe(cached, input.env));
    let found: Found | undefined =
      inspection?.version === input.version &&
      (input.remote || inspection.daemon === "remote" || compatible(inspection.protocol)) &&
      (await effects.hasEngine(cached, windows))
        ? { source: "release", path: cached, ...inspection }
        : undefined;
    if (!found) {
      try {
        const path = await installRelease(input.storage, input.version, platform, effects, {
          ...(input.bundle ? { bundle: input.bundle } : {}),
          download: input.download,
        });
        probed.delete(path); // The archive installation may have replaced a failed candidate.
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

  return { tried };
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
