// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Declares the server's settings from its schema (REQ-0911).
//
//   node scripts/settings.ts [--server <vlie>] [--check]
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

/** One `contributes.configuration` property per schema property, at `resource` scope. */
export function configurationFromSchema(schema: {
  properties?: Record<string, Property>;
  [other: string]: unknown;
}): Record<string, Property & { scope: "resource" }> {
  if (!schema.properties) {
    throw new Error("The settings schema has no properties.");
  }
  const declared: Record<string, Property & { scope: "resource" }> = {};
  for (const [key, property] of Object.entries(schema.properties)) {
    declared[key] = {
      type: property.type,
      ...(property.enum ? { enum: property.enum } : {}),
      default: property.default,
      description: property.description,
      scope: "resource",
    };
  }
  return declared;
}

/** The schema keys that are also the extension's own settings. */
export function collisions(schemaKeys: string[], ownKeys: string[]): string[] {
  return schemaKeys.filter((key) => ownKeys.includes(key));
}

interface Manifest {
  contributes: { configuration: { title: string; properties: Record<string, unknown> }[] };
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
  const [own, server] = manifest.contributes.configuration;
  if (!own || !server) {
    throw new Error(
      "package.json must declare two configuration sections: Vlie, then Vlie Server.",
    );
  }
  const clashes = collisions(Object.keys(declared), Object.keys(own.properties));
  if (clashes.length > 0) {
    throw new Error(`The server's schema declares the extension's own ${clashes.join(", ")}.`);
  }
  if (values.check) {
    if (!isDeepStrictEqual(server.properties, declared)) {
      console.error(
        "package.json's server settings differ from schema/settings.schema.json; run npm run settings.",
      );
      process.exit(1);
    }
  } else {
    server.properties = declared;
    writeFileSync(manifestFile, JSON.stringify(manifest, null, 2) + "\n");
  }
}
