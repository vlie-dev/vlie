// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Declares the server's settings from its schema.
//
//   node scripts/settings.mts [--server <vlie>] [--check]
//
// --server records `<vlie> lsp --settings-schema` in schema/settings.schema.json
// first. --check fails, writing nothing, when package.json differs from the
// recorded schema or a schema key collides with one of the extension's own.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { isDeepStrictEqual, parseArgs } from "node:util";

interface Property {
  type: string;
  default: unknown;
  description: string;
  enum?: string[];
}

/** The settings only the editor client reads; the server's schema never lists them. */
export const OWN_KEYS = [
  "vlie.enable",
  "vlie.server.path",
  "vlie.server.download",
  "vlie.server.env",
  "vlie.server.source",
  "vlie.daemon.address",
  "vlie.server.trustedRoots",
] as const;

/** One `contributes.configuration` property per schema property. */
export function configurationFromSchema(schema: {
  properties?: Record<string, Property>;
}): Record<string, Property> {
  if (!schema.properties) {
    throw new Error("The settings schema has no properties.");
  }
  const declared: Record<string, Property> = {};
  for (const [key, property] of Object.entries(schema.properties)) {
    declared[key] = {
      type: property.type,
      ...(property.enum ? { enum: property.enum } : {}),
      default: property.default,
      description: property.description,
    };
  }
  return declared;
}

/** The schema keys that are also the extension's own settings. */
export function collisions(schemaKeys: string[], ownKeys: readonly string[]): string[] {
  return schemaKeys.filter((key) => ownKeys.includes(key));
}

interface Manifest {
  contributes: { configuration: { properties: Record<string, unknown> } };
}

/** The properties `package.json` declares for the server: all but the extension's own. */
export function serverProperties(properties: Record<string, unknown>): Record<string, unknown> {
  return Object.fromEntries(
    Object.entries(properties).filter(([key]) => !(OWN_KEYS as readonly string[]).includes(key)),
  );
}

if (import.meta.main) {
  const root = resolve(import.meta.dirname, "..");
  const { values } = parseArgs({
    options: { server: { type: "string" }, check: { type: "boolean", default: false } },
  });
  const schemaFile = join(root, "schema", "settings.schema.json");
  if (values.server) {
    const schema = execFileSync(values.server, ["lsp", "--settings-schema"], { encoding: "utf8" });
    writeFileSync(schemaFile, schema);
  }
  const declared = configurationFromSchema(
    JSON.parse(readFileSync(schemaFile, "utf8")) as { properties?: Record<string, Property> },
  );
  const manifestFile = join(root, "package.json");
  const manifest = JSON.parse(readFileSync(manifestFile, "utf8")) as Manifest;
  const properties = manifest.contributes.configuration.properties;
  const clashes = collisions(Object.keys(declared), OWN_KEYS);
  if (clashes.length > 0) {
    throw new Error(`The server's schema declares the extension's own ${clashes.join(", ")}.`);
  }
  if (values.check) {
    const missing = OWN_KEYS.filter((key) => !(key in properties));
    if (missing.length > 0) {
      console.error(`package.json doesn't declare ${missing.join(", ")}.`);
      process.exit(1);
    }
    if (!isDeepStrictEqual(serverProperties(properties), declared)) {
      console.error(
        "package.json's server settings differ from schema/settings.schema.json; run npm run settings.",
      );
      process.exit(1);
    }
  } else {
    const own = Object.fromEntries(
      Object.entries(properties).filter(
        ([key]) => key in properties && (OWN_KEYS as readonly string[]).includes(key),
      ),
    );
    manifest.contributes.configuration.properties = { ...own, ...declared };
    writeFileSync(manifestFile, JSON.stringify(manifest, null, 2) + "\n");
  }
}
