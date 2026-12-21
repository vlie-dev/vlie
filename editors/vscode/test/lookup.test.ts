// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { candidates } from "../src/lookup.ts";

const base = {
  setting: undefined,
  extensionPath: "/ext",
  envPath: "/usr/local/bin:/usr/bin",
  platform: "darwin" as const,
};

describe("the server lookup (REQ-0902)", () => {
  it("tries the path setting, then the bundled binary, then each PATH entry", () => {
    expect(candidates({ ...base, setting: "/opt/vlie" })).toEqual([
      { source: "setting", path: "/opt/vlie" },
      { source: "bundled", path: "/ext/server/vlie" },
      { source: "path", path: "/usr/local/bin/vlie" },
      { source: "path", path: "/usr/bin/vlie" },
    ]);
  });

  it("skips an empty path setting and empty PATH entries", () => {
    expect(candidates({ ...base, setting: "  ", envPath: ":/usr/bin:" })).toEqual([
      { source: "bundled", path: "/ext/server/vlie" },
      { source: "path", path: "/usr/bin/vlie" },
    ]);
  });

  it("names the Windows binary vlie.exe and splits PATH on semicolons", () => {
    expect(
      candidates({
        ...base,
        extensionPath: "C:\\ext",
        envPath: "C:\\bin;D:\\tools",
        platform: "win32",
      }),
    ).toEqual([
      { source: "bundled", path: "C:\\ext\\server\\vlie.exe" },
      { source: "path", path: "C:\\bin\\vlie.exe" },
      { source: "path", path: "D:\\tools\\vlie.exe" },
    ]);
  });
});
