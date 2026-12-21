// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import type { Tried } from "./server.ts";

/** The server release page of a version, where its archives are. */
export function releaseUrl(version: string): string {
  return `https://github.com/vlie-dev/vlie/releases/tag/v${version}`;
}

/**
 * The error for a missing server: the path setting and the bundled binary by
 * their paths, `PATH` as one place, and the release page (REQ-0927). Listing
 * each `PATH` directory cut the message off before its fix (BUG-0861).
 */
export function missingServerMessage(tried: Tried[], ownVersion: string): string {
  const places = tried.filter((t) => t.source !== "path").map((t) => `${t.path} (${t.reason})`);
  const onPath = tried.filter((t) => t.source === "path");
  const printsOther = onPath.some((t) => t.reason !== "doesn't run");
  places.push(
    onPath.length === 0
      ? "`vlie` on PATH (PATH is empty)"
      : `\`vlie\` on PATH (${printsOther ? "found, but it doesn't print `vlie <version>`" : `in none of its ${onPath.length} directories`})`,
  );
  return `Vlie found no server it could run. It looked at ${places.join(", ")}. Install vlie ${ownVersion} from ${releaseUrl(ownVersion)}, or set vlie.server.path.`;
}

/**
 * The language client's `closed` handler: it reports the exit once and never
 * restarts the server, so a crash that repeats shows once (REQ-0928).
 */
export function closedHandler<A>(
  actions: { doNotRestart: A },
  onExit: () => void,
): () => { action: A; handled: true } {
  return () => {
    onExit();
    return { action: actions.doNotRestart, handled: true };
  };
}
