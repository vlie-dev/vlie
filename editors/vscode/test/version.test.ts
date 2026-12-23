// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { differsInMajorOrMinor, versionWarning } from "../src/version.ts";

describe("the version comparison (REQ-0903)", () => {
  it("ignores a patch difference", () => {
    expect(differsInMajorOrMinor("0.1.0-alpha", "0.1.1-alpha")).toBe(false);
    expect(differsInMajorOrMinor("0.21.0-alpha", "0.22.0-beta")).toBe(true);
    expect(differsInMajorOrMinor("0.2.1", "0.2.7")).toBe(false);
  });

  it("finds a minor difference", () => {
    expect(differsInMajorOrMinor("0.2.1", "0.3.1")).toBe(true);
  });

  it("finds a major difference", () => {
    expect(differsInMajorOrMinor("1.2.1", "0.2.1")).toBe(true);
  });

  it("treats a version it can't read as different", () => {
    expect(differsInMajorOrMinor("0.2.1", "nightly")).toBe(true);
  });
});

describe("the version warning (REQ-0903)", () => {
  const own = "0.2.1";

  it("warns for a server found on PATH whose minor differs, naming both versions and the path", () => {
    const message = versionWarning({ source: "path", path: "/usr/bin/vlie" }, "0.3.0", own);
    expect(message).toContain("0.3.0");
    expect(message).toContain("0.2.1");
    expect(message).toContain("/usr/bin/vlie");
  });

  it("warns for a server from the path setting whose major differs", () => {
    const preview = { source: "path", path: "/p" } as const;
    expect(versionWarning(preview, "0.1.1-alpha", "0.1.0-alpha")).toBeUndefined();
    const warning = versionWarning(preview, "0.22.0-beta", "0.21.0-alpha");
    expect(warning).toContain("0.22.0-beta");
    expect(warning).toContain("0.21.0-alpha");
    expect(versionWarning({ source: "setting", path: "/opt/vlie" }, "1.2.1", own)).toBeDefined();
  });

  it("warns when the server reports no version", () => {
    expect(versionWarning({ source: "path", path: "/usr/bin/vlie" }, undefined, own)).toBeDefined();
  });

  it("doesn't warn for a patch difference", () => {
    expect(versionWarning({ source: "path", path: "/usr/bin/vlie" }, "0.2.9", own)).toBeUndefined();
  });

  it("doesn't warn for the bundled server", () => {
    expect(
      versionWarning({ source: "bundled", path: "/ext/server/vlie" }, "0.9.0", own),
    ).toBeUndefined();
  });
});
