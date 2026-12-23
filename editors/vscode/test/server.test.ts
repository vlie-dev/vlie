// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { locateServer, serverEnv } from "../src/server.ts";

const input = {
  setting: "/opt/vlie",
  extensionPath: "/ext",
  envPath: "/usr/bin",
  platform: "linux" as const,
};

describe("the binary check (REQ-0927)", () => {
  it("takes the first candidate whose `vlie version` prints `vlie <version>`", async () => {
    const outputs: Record<string, string> = {
      "/ext/server/vlie": "vlie 0.1.1-alpha\n",
      "/usr/bin/vlie": "vlie 0.2.0\n",
    };
    const result = await locateServer(input, (path) => Promise.resolve(outputs[path]));
    expect(result.found).toEqual({
      source: "bundled",
      path: "/ext/server/vlie",
      version: "0.1.1-alpha",
    });
    expect(result.tried).toEqual([{ source: "setting", path: "/opt/vlie", reason: "doesn't run" }]);
  });

  it("skips a file that runs but prints another line, and names why", async () => {
    const outputs: Record<string, string> = {
      "/opt/vlie": "vlie v0.0.1-alpha.0\n",
      "/usr/bin/vlie": "vlie 0.2.0\n",
    };
    const result = await locateServer(input, (path) => Promise.resolve(outputs[path]));
    expect(result.found?.path).toBe("/usr/bin/vlie");
    expect(result.tried).toEqual([
      { source: "setting", path: "/opt/vlie", reason: "doesn't print `vlie <version>`" },
      { source: "bundled", path: "/ext/server/vlie", reason: "doesn't run" },
    ]);
  });

  it("finds nothing and lists all three places when none runs", async () => {
    const result = await locateServer(input, () => Promise.resolve(undefined));
    expect(result.found).toBeUndefined();
    expect(result.tried.map((t) => t.path)).toEqual([
      "/opt/vlie",
      "/ext/server/vlie",
      "/usr/bin/vlie",
    ]);
  });
});

describe("the server environment (REQ-0909)", () => {
  it("adds each string entry of vlie.server.env to the editor's environment", () => {
    expect(serverEnv({ PATH: "/usr/bin" }, { VLIE_JOBS: "3", VLIE_LOG: "vlie_lsp=debug" })).toEqual(
      {
        PATH: "/usr/bin",
        VLIE_JOBS: "3",
        VLIE_LOG: "vlie_lsp=debug",
      },
    );
  });

  it("passes a variable the contract doesn't name through unchecked", () => {
    expect(serverEnv({}, { SOMETHING_ELSE: "1" })).toEqual({ SOMETHING_ELSE: "1" });
  });

  it("ignores an entry that isn't a string, and a setting that isn't an object", () => {
    expect(serverEnv({ A: "1" }, { VLIE_JOBS: 3 })).toEqual({ A: "1" });
    expect(serverEnv({ A: "1" }, "VLIE_JOBS=3")).toEqual({ A: "1" });
  });
});
