// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** The server command a code lens carries, which the client handles itself (REQ-0904). */
export const SHOW_REFERENCES = "vlie.showReferences";

/** The protocol-to-editor conversions the middleware needs, from the client's converter. */
export interface Converter<U, P, L> {
  asUri(value: string): U;
  asPosition(value: { line: number; character: number }): P;
  asLocations(values: { uri: string }[]): L[];
}

type Next = (command: string, args: unknown[]) => unknown;

function isPosition(value: unknown): value is { line: number; character: number } {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as { line?: unknown }).line === "number" &&
    typeof (value as { character?: unknown }).character === "number"
  );
}

/**
 * The language client's `executeCommand` middleware: it opens the references
 * view for `vlie.showReferences` and sends every other command to the server.
 */
export function executeCommandMiddleware<U, P, L>(
  converter: Converter<U, P, L>,
  show: (uri: U, position: P, locations: L[]) => PromiseLike<unknown>,
): (command: string, args: unknown[], next: Next) => Promise<unknown> {
  return async (command, args, next) => {
    if (command !== SHOW_REFERENCES) {
      return next(command, args);
    }
    const [uri, position, locations] = args;
    if (typeof uri !== "string" || !isPosition(position) || !Array.isArray(locations)) {
      throw new Error(
        `${SHOW_REFERENCES} expects a document URI, a position and locations from the server.`,
      );
    }
    return show(
      converter.asUri(uri),
      converter.asPosition(position),
      converter.asLocations(locations as { uri: string }[]),
    );
  };
}
