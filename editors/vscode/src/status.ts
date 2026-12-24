// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** The server states the language status item shows. */
export type ServerState = "starting" | "indexing" | "ready" | "stopped" | "failed" | "syncFailed";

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
  syncFailed: {
    text: "Vlie: Sync failed",
    detail: "Project sync failed",
    busy: false,
    severity: "error",
  },
};

/** The server's notification of a workspace folder's latest sync outcome. */
export const SYNC_STATUS = "vlie/syncStatus";

/** Read the folder URI and outcome from a sync status notification. */
function syncStatus(value: unknown) {
  if (
    typeof value !== "object" ||
    value === null ||
    !("folderUri" in value) ||
    !("status" in value)
  ) {
    return undefined;
  }
  const { folderUri, status } = value;
  if (
    typeof folderUri === "string" &&
    /^file:\/\/\/[^?#\s]*$/.test(folderUri) &&
    (status === "failed" ||
      status === "succeeded" ||
      status === "incomplete" ||
      status === "cancelled")
  ) {
    try {
      decodeURI(folderUri);
      return { folderUri, status };
    } catch {
      return undefined;
    }
  }
  return undefined;
}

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

/** Tracks a client's running status and the sync failures of its open folders. */
export class WorkspaceStatusTracker {
  private readonly indexing = new IndexingTracker();
  private progress: { state: ServerState; message?: string } = { state: "ready" };
  private readonly failedFolders = new Set<string>();
  private folders = new Set<string>();

  constructor(private readonly folderPath: (uri: string) => string) {}

  setFolders(paths: readonly string[]): void {
    this.folders = new Set(paths);
    for (const folder of this.failedFolders) {
      if (!this.folders.has(folder)) {
        this.failedFolders.delete(folder);
      }
    }
  }

  updateProgress(token: string | number, event: Progress): boolean {
    const change = this.indexing.update(token, event);
    if (!change) {
      return false;
    }
    this.progress = change;
    return true;
  }

  updateSync(params: unknown): boolean {
    const update = syncStatus(params);
    if (!update || update.status === "cancelled") {
      return false;
    }
    const folder = this.folderPath(update.folderUri);
    if (!this.folders.has(folder)) {
      return false;
    }
    if (update.status === "failed") {
      this.failedFolders.add(folder);
      return true;
    }
    return this.failedFolders.delete(folder);
  }

  current(): Status {
    return this.failedFolders.size > 0
      ? statusFor("syncFailed", [...this.failedFolders].join(", "))
      : statusFor(this.progress.state, this.progress.message);
  }
}
