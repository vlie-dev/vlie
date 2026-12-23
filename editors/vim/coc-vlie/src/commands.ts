// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/** A zero-based position, as in the protocol. */
export interface Position {
  line: number;
  character: number;
}

/** A location the references UI lists. */
export interface Location {
  uri: string;
  range: { start: Position; end: Position };
}

/** The arguments of `vlie.showReferences`. */
export interface ShowReferences {
  uri: string;
  position: Position;
  locations: Location[];
}

function isPosition(value: unknown): value is Position {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const { line, character } = value as Record<string, unknown>;
  return (
    Number.isInteger(line) &&
    Number.isInteger(character) &&
    (line as number) >= 0 &&
    (character as number) >= 0
  );
}

function isLocation(value: unknown): value is Location {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const { uri, range } = value as Record<string, unknown>;
  if (typeof uri !== "string" || typeof range !== "object" || range === null) {
    return false;
  }
  const { start, end } = range as Record<string, unknown>;
  return isPosition(start) && isPosition(end);
}

/**
 * The checked arguments of `vlie.showReferences` (document URI, position,
 * locations), or nothing when any is malformed, so the client shows no list
 * rather than one the server didn't mean.
 */
export function parseShowReferences(args: unknown[]): ShowReferences | undefined {
  const [uri, position, locations] = args;
  if (typeof uri !== "string" || !isPosition(position) || !Array.isArray(locations)) {
    return undefined;
  }
  if (!locations.every(isLocation)) {
    return undefined;
  }
  return { uri, position, locations };
}

/** The commands the client answers itself instead of sending them to the server. */
export const LOCAL_COMMANDS = ["vlie.showReferences"] as const;

/**
 * The arguments `vlie.sync` sends: the caller's, or the current document's URI
 * so the server syncs that document's folder.
 */
export function syncArguments(args: unknown[], currentUri: string | undefined): unknown[] {
  if (args.length > 0 || currentUri === undefined) {
    return args;
  }
  return [currentUri];
}
