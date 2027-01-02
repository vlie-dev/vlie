// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import {
  advertisedSettings,
  compatible,
  featureLists,
  Features,
  filterCommands,
  daemonAddress,
  inspect,
  serverDescription,
} from "../src/protocol.ts";

describe("client protocol negotiation (REQ-9968)", () => {
  it("uses inclusive protocol boundaries independently of SemVer", () => {
    expect([1, 2, 3, 4, 5].map((p) => compatible(p, 2, 4))).toEqual([
      false,
      true,
      true,
      true,
      false,
    ]);
    const report = inspect(
      JSON.stringify({
        name: "vlie",
        version: "9.0.0",
        editor_protocol: 2,
        editor_features: { protocol: 2 },
      }),
    );
    expect(compatible(report?.protocol)).toBe(true);
    expect(compatible(3)).toBe(true);
    expect(compatible(4)).toBe(true);
    expect(compatible(5)).toBe(true);
    expect(compatible(6)).toBe(true);
    expect(compatible(7)).toBe(true);
    expect(compatible(8)).toBe(true);
    expect(compatible(9)).toBe(true);
    expect(compatible(10)).toBe(true);
    expect(compatible(11)).toBe(true);
    expect(compatible(12)).toBe(true);
    expect(compatible(13)).toBe(true);
    expect(compatible(14)).toBe(true);
    expect(compatible(15)).toBe(true);
  });

  it.each([undefined, null, "2", 2.5, 0, 1, 16])(
    "rejects malformed or unsupported protocol %s",
    (value) => {
      expect(compatible(value)).toBe(false);
    },
  );

  it.each(featureLists)("only enables advertised names in %s", (list) => {
    const features = new Features({ protocol: 2, [list]: ["available"] });
    expect(features.has(list, "available")).toBe(true);
    expect(features.has(list, "absent")).toBe(false);
    expect(new Features({ protocol: 2 }).has(list, "available")).toBe(false);
  });

  it("filters settings individually and leaves absent lists empty", () => {
    const value = {
      sync: "automatic",
      telemetry: true,
      inlayHints: { types: true, parameterNames: false },
    };
    const features = new Features({ protocol: 2, settings: ["vlie.inlayHints.types"] });
    expect(advertisedSettings(value, features)).toEqual({ inlayHints: { types: true } });
    expect(advertisedSettings(value, new Features({ protocol: 2 }))).toEqual({});
  });

  it("reads the remote initialize protocol rather than the proxy version", () => {
    const result = Features.initialize({
      capabilities: { experimental: { vlie: { protocol: 2 } } },
      serverInfo: { version: "99.0.0" },
    });
    expect(compatible(result.protocol)).toBe(true);
    expect(compatible(Features.initialize({}).protocol)).toBe(false);
  });

  it("shows source, running version and daemon", () => {
    expect(serverDescription("0.6.1", "Homebrew", "local")).toBe(
      "Vlie 0.6.1 (Homebrew), shared daemon",
    );
    expect(serverDescription("0.6.1", "path", "none", "host:123")).toContain(
      "remote daemon at host:123",
    );
  });
});

it("reports remote daemon state without an explicit address and ignores blank settings", () => {
  expect(serverDescription("1.0.0", "path", "remote")).toBe("Vlie 1.0.0 (path), remote daemon");
  expect(daemonAddress("  ", " host:123 ")).toBe("host:123");
  expect(daemonAddress("  ", "  ")).toBeUndefined();
  expect(daemonAddress("tcp://editor:1", "tcp://env:2", "tcp://alias:3")).toBe("tcp://editor:1");
  expect(daemonAddress("", "tcp://env:2", "tcp://alias:3")).toBe("tcp://env:2");
  expect(daemonAddress("", undefined, "tcp://alias:3")).toBe("tcp://alias:3");
  expect(daemonAddress("", "", "tcp://alias:3")).toBeUndefined();
});

it("removes unadvertised custom commands while preserving standard commands", () => {
  const result = {
    capabilities: {
      executeCommandProvider: { commands: ["vlie.sync", "vlie.restart", "standard"] },
    },
  };
  filterCommands(result, new Features({ protocol: 2, commands: ["vlie.sync"] }));
  expect(result.capabilities.executeCommandProvider.commands).toEqual(["vlie.sync", "standard"]);
});
