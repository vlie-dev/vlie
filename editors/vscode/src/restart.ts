// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** The part of the language client that retiring one drives. */
export interface Retirable {
  /** Whether the client is still starting its server. */
  starting(): boolean;
  /** Starts the server; while a start is in flight it returns that start. */
  start(): Promise<void>;
  /** Stops the server; rejects when its shutdown fails or times out. */
  stop(): Promise<void>;
  /** Releases the client's registrations. */
  dispose(): Promise<void>;
}

/**
 * Retires a client ahead of its replacement: lets a start in flight settle so
 * the client is stopped rather than left registering its commands, stops it,
 * and disposes it. A failed start, stop, or dispose is reported, never thrown,
 * so the replacement always starts. A server that ignores `shutdown` is killed
 * by the client some seconds after the stop rejects, which is why a retired
 * client is never started again: the replacement is a new client (REQ-0928).
 */
export async function retireClient(
  client: Retirable,
  report: (message: string) => void,
): Promise<void> {
  const failed = (what: string, error: unknown) =>
    report(
      `The Vlie server ${what} (${error instanceof Error ? error.message : String(error)}). Starting a new one.`,
    );
  if (client.starting()) {
    try {
      await client.start();
    } catch (error) {
      failed("did not finish starting", error);
    }
  }
  try {
    await client.stop();
  } catch (error) {
    failed("did not stop cleanly", error);
  }
  try {
    await client.dispose();
  } catch (error) {
    failed("did not release its registrations", error);
  }
}
