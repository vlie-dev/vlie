// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import type { Candidate } from "./lookup.ts";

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
 * The warning for a server the extension didn't bundle whose version differs
 * from its own in the major or minor number (REQ-0903), or nothing.
 */
export function versionWarning(
  server: Pick<Candidate, "source" | "path">,
  serverVersion: string | undefined,
  ownVersion: string,
): string | undefined {
  if (server.source === "bundled") {
    return undefined;
  }
  if (serverVersion !== undefined && !differsInMajorOrMinor(serverVersion, ownVersion)) {
    return undefined;
  }
  return `Vlie ${ownVersion} started the server at ${server.path}, which reports version ${serverVersion ?? "none"}. Their major or minor versions differ, so some features can behave differently.`;
}
