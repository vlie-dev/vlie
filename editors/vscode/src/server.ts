// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFile } from "node:child_process";
import { candidates, type Candidate, type LookupInput } from "./lookup.ts";

/** A candidate that was skipped, and why. */
export interface Tried {
  source: Candidate["source"];
  path: string;
  reason: "doesn't run" | "doesn't print `vlie <version>`";
}

/** A binary that printed the version line, with the version it printed. */
export type Found = Candidate & { version: string };

const VERSION_LINE =
  /^vlie ((?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?)$/;

/**
 * Runs `<path> version` and returns what it printed, or nothing when the file
 * doesn't run, so a file that exists but can't run is skipped and named.
 */
export function probe(path: string): Promise<string | undefined> {
  return new Promise((resolve) => {
    execFile(path, ["version"], { timeout: 5_000 }, (error, stdout) => {
      resolve(error ? undefined : stdout);
    });
  });
}

/**
 * Takes the first candidate whose `vlie version` prints `vlie <version>`, in
 * the lookup order, and lists each one skipped before it (REQ-0927).
 */
export async function locateServer(
  input: LookupInput,
  run: (path: string) => Promise<string | undefined> = probe,
): Promise<{ found?: Found; tried: Tried[] }> {
  const tried: Tried[] = [];
  for (const candidate of candidates(input)) {
    const output = await run(candidate.path);
    if (output === undefined) {
      tried.push({ source: candidate.source, path: candidate.path, reason: "doesn't run" });
      continue;
    }
    const version = VERSION_LINE.exec(output.trim())?.[1];
    if (!version) {
      tried.push({
        source: candidate.source,
        path: candidate.path,
        reason: "doesn't print `vlie <version>`",
      });
      continue;
    }
    return { found: { ...candidate, version }, tried };
  }
  return { tried };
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
