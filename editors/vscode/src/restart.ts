// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** The part of the language client a restart drives. */
export interface Stoppable {
  /** Stops the server; rejects when its shutdown fails or times out. */
  stop(): Promise<void>;
}

/**
 * Stops a client ahead of a replacement and reports a failed stop instead of
 * throwing. A rejected stop leaves the client stopped, with its commands
 * removed and its process killed, so the restart carries on and the
 * replacement registers them again (REQ-0928).
 */
export async function stopForRestart(
  client: Stoppable,
  report: (message: string) => void,
): Promise<void> {
  try {
    await client.stop();
  } catch (error) {
    report(
      `The Vlie server did not stop cleanly (${error instanceof Error ? error.message : String(error)}). Starting a new one.`,
    );
  }
}
