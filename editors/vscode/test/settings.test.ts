// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { collisions, configurationFromSchema } from "../scripts/settings.ts";

const schema = {
  $schema: "https://json-schema.org/draft/2020-12/schema",
  type: "object",
  properties: {
    "vlie.telemetry": { type: "boolean", default: false, description: "Send telemetry." },
    "vlie.sync": {
      type: "string",
      enum: ["ask", "automatic"],
      default: "ask",
      description: "Sync.",
    },
  },
};

describe("the server settings declaration (REQ-0911)", () => {
  it("declares exactly the schema's properties, with type, default, enum and description, at resource scope", () => {
    expect(configurationFromSchema(schema)).toEqual({
      "vlie.telemetry": {
        type: "boolean",
        default: false,
        description: "Send telemetry.",
        scope: "resource",
      },
      "vlie.sync": {
        type: "string",
        enum: ["ask", "automatic"],
        default: "ask",
        description: "Sync.",
        scope: "resource",
      },
    });
  });

  it("refuses a schema with no properties", () => {
    expect(() => configurationFromSchema({ type: "object" })).toThrow(/properties/);
  });

  it("names a schema key that collides with one of the extension's own settings", () => {
    expect(
      collisions(["vlie.sync", "vlie.server.path"], ["vlie.server.path", "vlie.server.env"]),
    ).toEqual(["vlie.server.path"]);
  });
});
