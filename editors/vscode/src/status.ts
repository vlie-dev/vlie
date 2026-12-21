// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** The server states the language status item shows. */
export type ServerState = "starting" | "indexing" | "ready" | "stopped" | "failed";

/** What the language status item shows for one state. */
export interface Status {
  text: string;
  detail: string;
  busy: boolean;
  severity: "information" | "error";
}

const STATUSES: Record<ServerState, Status> = {
  starting: {
    text: "Vlie: Starting",
    detail: "The server is starting",
    busy: true,
    severity: "information",
  },
  indexing: {
    text: "Vlie: Indexing",
    detail: "The server is indexing the workspace",
    busy: true,
    severity: "information",
  },
  ready: {
    text: "Vlie: Ready",
    detail: "The server is running",
    busy: false,
    severity: "information",
  },
  stopped: {
    text: "Vlie: Stopped",
    detail: "The server was stopped",
    busy: false,
    severity: "information",
  },
  failed: { text: "Vlie: Error", detail: "The server failed", busy: false, severity: "error" },
};

/** The language status item's content for a server state, with the server's own message (REQ-0901). */
export function statusFor(state: ServerState, message?: string): Status {
  return message ? { ...STATUSES[state], detail: message } : STATUSES[state];
}

/** One work-done progress event, as the server sends it. */
export type Progress =
  | { kind: "begin"; title: string; message?: string }
  | { kind: "report"; message?: string }
  | { kind: "end"; message?: string };

/**
 * Follows the server's `Indexing` work-done progress (SPC-0260). A reload
 * ends one indexing as `Superseded` and begins the next, so the state stays
 * indexing until every indexing progress has ended (BUG-0862).
 */
export class IndexingTracker {
  private readonly tokens = new Set<string | number>();

  /** The state an event moves the item to, or nothing for a progress that isn't indexing. */
  update(
    token: string | number,
    event: Progress,
  ): { state: ServerState; message?: string } | undefined {
    if (event.kind === "begin") {
      if (event.title !== "Indexing") {
        return undefined;
      }
      this.tokens.add(token);
      return event.message ? { state: "indexing", message: event.message } : { state: "indexing" };
    }
    if (!this.tokens.has(token)) {
      return undefined;
    }
    if (event.kind === "report") {
      return event.message ? { state: "indexing", message: event.message } : { state: "indexing" };
    }
    this.tokens.delete(token);
    return { state: this.tokens.size > 0 ? "indexing" : "ready" };
  }
}
