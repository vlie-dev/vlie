// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { posix, win32 } from "node:path";

/** Where a candidate `vlie` binary came from, which decides whether its version is checked. */
export type Source = "setting" | "bundled" | "path";

/** One place the extension looks for the `vlie` binary. */
export interface Candidate {
  source: Source;
  path: string;
}

/** The sibling engine's name on the workspace host. */
export function engineName(platform: NodeJS.Platform): string {
  return platform === "win32" ? "vlied.exe" : "vlied";
}

/** What the lookup reads from the editor and the process. */
export interface LookupInput {
  /** The `vlie.server.path` setting. */
  setting: string | undefined;
  /** The directory the extension is installed in. */
  extensionPath: string;
  /** The `PATH` environment variable. */
  envPath: string | undefined;
  platform: NodeJS.Platform;
}

/**
 * Lists the places to look for `vlie`, in the order SPC-0880 states: the
 * path setting, then the binary the package bundles, then each `PATH` entry.
 */
export function candidates(input: LookupInput): Candidate[] {
  const windows = input.platform === "win32";
  const path = windows ? win32 : posix;
  const exe = windows ? "vlie.exe" : "vlie";
  const found: Candidate[] = [];
  const setting = input.setting?.trim();
  if (setting) {
    found.push({ source: "setting", path: setting });
  }
  found.push({ source: "bundled", path: path.join(input.extensionPath, "server", exe) });
  for (const dir of (input.envPath ?? "").split(path.delimiter)) {
    if (dir) {
      found.push({ source: "path", path: path.join(dir, exe) });
    }
  }
  return found;
}
