// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** What decides the settings the server sees. */
export interface Gate {
  /** Whether the workspace is trusted. */
  trusted: boolean;
  /** Whether the user accepted the first-sync explanation in this workspace. */
  syncExplained: boolean;
  /** Whether VS Code's telemetry is on. */
  telemetry: boolean;
}

/**
 * The `vlie` section as the server sees it: `sync` is `"ask"` until the
 * workspace is trusted and the first sync explained (REQ-0912, REQ-0921), and
 * `telemetry` is `false` while VS Code's is off (REQ-0922).
 */
export function adjustSettings(value: unknown, gate: Gate): unknown {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return value;
  }
  const section = { ...(value as Record<string, unknown>) };
  if (!gate.trusted || !gate.syncExplained) {
    section.sync = "ask";
  }
  if (!gate.telemetry) {
    section.telemetry = false;
  }
  return section;
}

/** The action titles of the server's sync prompt, as SPC-0880 states them. */
export const SYNC_ACTIONS = ["Sync", "Not now"] as const;

/** Whether a `window/showMessageRequest` is the server's sync prompt. */
export function isSyncPrompt(params: { actions?: { title: string }[] }): boolean {
  const titles = params.actions?.map((a) => a.title) ?? [];
  return titles.length === SYNC_ACTIONS.length && titles.every((t, i) => t === SYNC_ACTIONS[i]);
}

/**
 * How the extension answers the sync prompt: refused in an untrusted
 * workspace (REQ-0913), explained first in a trusted one that hasn't seen the
 * explanation (REQ-0921), and otherwise asked of the user.
 */
export function syncPromptAnswer(gate: Omit<Gate, "telemetry">): "refuse" | "explain" | "ask" {
  if (!gate.trusted) {
    return "refuse";
  }
  return gate.syncExplained ? "ask" : "explain";
}

/** The first-sync explanation (REQ-0921). */
export const SYNC_EXPLANATION =
  "A sync runs a JDK and this project's Maven or Gradle build to read its dependencies. A Maven sync also installs the project's modules into the local Maven repository, ~/.m2 by default.";

/** Why Vlie: Sync is refused in Restricted Mode (REQ-0913). */
export const SYNC_REFUSED =
  "Sync runs this folder's build scripts, so it runs only in a trusted workspace.";

/**
 * The first-sync confirmation (REQ-0921). The server's question, when one led
 * here, heads it, because it names what would be synced and why.
 */
export function syncConfirmation(question?: string): { message: string; detail?: string } {
  return question === undefined
    ? { message: SYNC_EXPLANATION }
    : { message: question, detail: SYNC_EXPLANATION };
}

/** How the extension reaches the user about one sync prompt. */
export interface SyncPromptUi<A> {
  /** Say that sync is off in Restricted Mode. */
  refuse(): void;
  /** Show the confirmation and say whether the user chose Sync. */
  confirm(confirmation: { message: string; detail?: string }): Promise<boolean>;
  /** Show the server's prompt as it is. */
  ask(): Promise<A | null>;
}

/** The answer to the server's sync prompt `params`, whose actions are Sync and Not now. */
export async function answerSyncPrompt<A>(
  params: { message: string; actions: readonly A[] },
  gate: Omit<Gate, "telemetry">,
  ui: SyncPromptUi<A>,
): Promise<A | null> {
  const [sync, notNow] = params.actions;
  switch (syncPromptAnswer(gate)) {
    case "refuse":
      ui.refuse();
      return null;
    case "explain":
      return (await ui.confirm(syncConfirmation(params.message))) ? sync! : notNow!;
    case "ask":
      return ui.ask();
  }
}
