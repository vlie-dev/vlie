// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import type { Tried } from "./server.ts";

/** The server release page of a version, where its archives are. */
export function releaseUrl(version: string): string {
  return `https://github.com/vlie-dev/vlie/releases/tag/v${version}`;
}

/**
 * Reports each searched candidate and links the release page (REQ-0927).
 */
export function missingServerMessage(tried: Tried[], ownVersion: string): string {
  const places = tried.map(({ source, path, reason }) => `${source}: ${path} (${reason})`);
  return `Vlie found no server it could run. Searched:\n${places.join("\n")}\nInstall vlie ${ownVersion} from ${releaseUrl(ownVersion)}, or set vlie.server.path.`;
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
