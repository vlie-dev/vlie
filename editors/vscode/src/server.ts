// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFile } from "node:child_process";
import { realpath, stat } from "node:fs/promises";
import { dirname, join } from "node:path";
import {
  candidates,
  projectCandidates,
  systemCandidate,
  engineName,
  type Candidate,
  type LookupInput,
  type Which,
} from "./lookup.ts";
import { compatible, inspect, type Inspection } from "./protocol.ts";

/** A candidate that was skipped, and why. */
export interface Tried {
  source: Candidate["source"];
  path: string;
  reason: string;
}

export type Found = Candidate & Inspection;

/**
 * Runs `<path> version --json` and returns what it printed, or nothing when the file
 * doesn't run, so a file that exists but can't run is skipped and named.
 */
export function probe(path: string, env?: NodeJS.ProcessEnv): Promise<string | undefined> {
  return new Promise((resolve) => {
    execFile(path, ["version", "--json"], { timeout: 5_000, env }, (error, stdout) => {
      resolve(error ? undefined : stdout);
    });
  });
}

async function hasSibling(path: string, platform: NodeJS.Platform): Promise<boolean> {
  try {
    const client = platform === "win32" ? path : await realpath(path);
    return (await stat(join(dirname(client), engineName(platform)))).isFile();
  } catch {
    return false;
  }
}

/**
 * Discovers a compatible pair in the configured, project, system and bundled
 * tiers, favoring a system pair whose daemon is already running.
 */
export async function locateServer(
  input: LookupInput,
  run: (path: string) => Promise<string | undefined> = (path) => probe(path, input.env),
  hasEngine = hasSibling,
  resolveTool?: Which,
): Promise<{ found?: Found; tried: Tried[] }> {
  const tried: Tried[] = [];
  const probed = new Set<string>();
  const attempt = async (candidate: Candidate): Promise<Found | undefined> => {
    if (probed.has(candidate.path)) return undefined;
    probed.add(candidate.path);
    const output = await run(candidate.path);
    if (output === undefined) {
      tried.push({ ...candidate, reason: "doesn't run" });
      return undefined;
    }
    if (!(await hasEngine(candidate.path, input.platform))) {
      tried.push({ ...candidate, reason: "has no sibling engine" });
      return undefined;
    }
    const inspection = inspect(output);
    if (!inspection) {
      tried.push({ ...candidate, reason: "invalid version inspection" });
      return undefined;
    }
    if (!input.remote && inspection.daemon !== "remote" && !compatible(inspection.protocol)) {
      tried.push({ ...candidate, reason: `incompatible protocol ${String(inspection.protocol)}` });
      return undefined;
    }
    return { ...candidate, ...inspection };
  };
  const locations = candidates(input);
  const configured = locations.find(({ source }) => source === "setting");
  if (configured) {
    const found = await attempt(configured);
    if (found) return { found, tried };
  }
  for (const candidate of await projectCandidates(input, resolveTool)) {
    const found = await attempt(candidate);
    if (found) return { found, tried };
  }
  let system: Found | undefined;
  for (const candidate of locations.filter(
    ({ source }) => source !== "setting" && source !== "bundled",
  )) {
    const found = await attempt(await systemCandidate(candidate, input, resolveTool));
    if (found?.daemon === "local" || found?.daemon === "remote" || (found && input.remote))
      return { found, tried };
    system ??= found;
  }
  if (system) return { found: system, tried };
  const bundled = locations.find(({ source }) => source === "bundled");
  const found = bundled && (await attempt(bundled));
  return found ? { found, tried } : { tried };
}

/**
 * The server's environment: the editor's, plus each string entry of
 * `vlie.server.env`, passed through unchecked because the contract decides
 * what the server reads (REQ-0909).
 */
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
