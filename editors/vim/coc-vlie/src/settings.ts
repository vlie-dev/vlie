// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import schema from "../schema/settings.schema.json" with { type: "json" };

/** One property of the server's settings schema. */
export interface Property {
  type: string;
  default: unknown;
  description: string;
  enum?: string[];
}

const PREFIX = "vlie.";

const properties = schema.properties as Record<string, Property>;

/** The server's setting keys, as `vlie lsp --settings-schema` lists them. */
export const SERVER_KEYS: string[] = Object.keys(properties);

/** What the editor holds for one key: the effective value and the user-level one. */
export interface Reading {
  value: unknown;
  globalValue: unknown;
}

function accepts(property: Property, value: unknown): boolean {
  if (property.enum) {
    return typeof value === "string" && property.enum.includes(value);
  }
  return typeof value === property.type;
}

function put(target: Record<string, unknown>, path: string[], value: unknown): void {
  const [head, ...rest] = path;
  if (head === undefined) {
    return;
  }
  if (rest.length === 0) {
    target[head] = value;
    return;
  }
  const child = (target[head] ??= {}) as Record<string, unknown>;
  put(child, rest, value);
}

/**
 * The `vlie` section the server reads: each key of the server's schema, and
 * nothing else (so `vlie.server.*` stays in the client). A value of the wrong
 * type is left out so the server's default applies. A project's own settings
 * file can't turn `vlie.sync` to `"automatic"`, because that runs the
 * project's build: only the user's own setting does; the server also refuses
 * untrusted folders under either value.
 */
export function serverSection(read: (key: string) => Reading): Record<string, unknown> {
  const section: Record<string, unknown> = {};
  for (const key of SERVER_KEYS) {
    const property = properties[key];
    if (!property) {
      continue;
    }
    const { value, globalValue } = read(key);
    let chosen = value;
    if (key === "vlie.sync" && chosen === "automatic" && globalValue !== "automatic") {
      chosen = property.default;
    }
    if (accepts(property, chosen)) {
      put(section, key.slice(PREFIX.length).split("."), chosen);
    }
  }
  return section;
}

/** The `initializationOptions` the server reads: the telemetry toggle. */
export function initializationOptions(telemetry: unknown): { telemetry: boolean } {
  return { telemetry: telemetry === true };
}
