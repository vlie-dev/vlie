// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import {
  OWN_KEYS,
  collisions,
  configurationFromSchema,
  serverProperties,
} from "../scripts/settings.mts";
import { SERVER_KEYS, initializationOptions, serverSection } from "../src/settings.ts";

const root = resolve(import.meta.dirname, "..");
const manifest = JSON.parse(readFileSync(resolve(root, "package.json"), "utf8")) as {
  contributes: { configuration: { properties: Record<string, unknown> } };
};
const schema = JSON.parse(readFileSync(resolve(root, "schema/settings.schema.json"), "utf8")) as {
  properties: Record<string, { type: string; default: unknown; description: string }>;
};

const all =
  (values: Record<string, unknown>, globals: Record<string, unknown> = values) =>
  (key: string) => ({ value: values[key], globalValue: globals[key] });

describe("settings", () => {
  it("forwards every schema key, nested as the server reads them, and nothing else", () => {
    const values: Record<string, unknown> = Object.fromEntries(
      SERVER_KEYS.map((key) => [key, schema.properties[key]?.default]),
    );
    values["vlie.server.path"] = "/x";
    expect(serverSection(all(values))).toEqual({
      telemetry: false,
      sync: "ask",
      inlayHints: {
        types: true,
        parameterNames: true,
        lambdaReceivers: true,
        lambdaReturns: true,
      },
      formatOnSave: false,
      captureBuildDiagnostics: true,
      syncEnvironmentFile: "",
      syncLoginShell: false,
    });
  });

  it("leaves out unset and wrong-typed values so the server's default applies", () => {
    expect(
      serverSection(
        all({ "vlie.telemetry": "yes", "vlie.sync": "later", "vlie.formatOnSave": true }),
      ),
    ).toEqual({ formatOnSave: true });
  });

  it("lets only the user's own setting turn on automatic sync", () => {
    const project = { "vlie.sync": "automatic" };
    expect(serverSection(all(project, {}))).toEqual({ sync: "ask" });
    expect(serverSection(all(project, project))).toEqual({ sync: "automatic" });
  });

  it("sets telemetry at initialization only when it is true", () => {
    expect(initializationOptions(true)).toEqual({ telemetry: true });
    expect(initializationOptions(undefined)).toEqual({ telemetry: false });
  });
});

describe("the declared settings", () => {
  it("are the recorded schema's, plus the client's own", () => {
    const properties = manifest.contributes.configuration.properties;
    expect(serverProperties(properties)).toEqual(configurationFromSchema(schema));
    for (const key of OWN_KEYS) {
      expect(properties).toHaveProperty([key]);
    }
    expect(collisions(Object.keys(schema.properties), OWN_KEYS)).toEqual([]);
  });

  it("pass the settings script's check", () => {
    execFileSync("node", ["scripts/settings.mts", "--check"], { cwd: root });
  });
});
