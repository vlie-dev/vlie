// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { candidates } from "../src/lookup.ts";

const base = {
  setting: undefined,
  extensionPath: "/ext",
  envPath: "/usr/local/bin:/usr/bin",
  platform: "darwin" as const,
  trusted: true,
};

describe("the server lookup (REQ-9968)", () => {
  it("searches the configured path, PATH, GUI Homebrew and the bundled pair in order", () => {
    expect(candidates({ ...base, setting: "/opt/vlie" })).toEqual([
      { source: "setting", path: "/opt/vlie" },
      { source: "Homebrew", path: "/usr/local/bin/vlie" },
      { source: "path", path: "/usr/bin/vlie" },
      { source: "Homebrew", path: "/opt/homebrew/bin/vlie" },
      { source: "bundled", path: "/ext/server/vlie" },
    ]);
  });

  it("does not search project-influenced paths in untrusted workspaces", () => {
    expect(candidates({ ...base, trusted: false, setting: "/opt/vlie" })).toEqual([
      { source: "setting", path: "/opt/vlie" },
      { source: "bundled", path: "/ext/server/vlie" },
    ]);
  });

  it("honors the three source choices", () => {
    expect(candidates({ ...base, source: "auto" })).toEqual(candidates(base));
    expect(candidates({ ...base, source: "system" }).some((c) => c.source === "bundled")).toBe(
      false,
    );
    expect(candidates({ ...base, source: "bundled" })).toEqual([
      { source: "bundled", path: "/ext/server/vlie" },
    ]);
    expect(candidates({ ...base, trusted: false, source: "system" })).toEqual([]);
  });

  it("keeps the manager source for known shim directories already on PATH", async () => {
    const { systemCandidate } = await import("../src/lookup.ts");
    const input = {
      ...base,
      home: "/home/user",
      envPath: "/home/user/.local/share/mise/shims:/usr/bin",
    };
    const mise = candidates(input).find((candidate) => candidate.source === "mise");
    expect(mise?.path).toBe("/home/user/.local/share/mise/shims/vlie");
    if (!mise) throw new Error("mise directory missing");
    expect(
      await systemCandidate(mise, input, (tool, cwd) => {
        expect(tool).toBe("mise");
        expect(cwd).toBe("/home/user");
        return Promise.resolve("/installed/vlie");
      }),
    ).toEqual({ source: "mise", path: "/installed/vlie" });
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
      { source: "path", path: "C:\\bin\\vlie.exe" },
      { source: "path", path: "D:\\tools\\vlie.exe" },
      { source: "bundled", path: "C:\\ext\\server\\vlie.exe" },
    ]);
  });
});

describe("project pins", () => {
  it("resolves mise and aqua through their tools only after trust", async ({ onTestFinished }) => {
    const { mkdtemp, writeFile, rm } = await import("node:fs/promises");
    const { tmpdir } = await import("node:os");
    const { join } = await import("node:path");
    const { projectCandidates } = await import("../src/lookup.ts");
    const root = await mkdtemp(join(tmpdir(), "vlie-pins-"));
    onTestFinished(() => rm(root, { recursive: true, force: true }));
    await writeFile(join(root, ".mise.toml"), '[tools]\nvlie = "0.6.1"');
    await writeFile(join(root, "aqua.yaml"), "packages:\n  - name: vlie-dev/vlie@v0.6.1");
    const calls: string[] = [];
    const resolve = (tool: string, cwd: string) => {
      calls.push(`${tool}:${cwd}`);
      return Promise.resolve(`/opt/${tool}/vlie`);
    };
    expect(await projectCandidates({ ...base, root, trusted: false }, resolve)).toEqual([]);
    expect(calls).toEqual([]);
    expect(await projectCandidates({ ...base, root }, resolve)).toEqual([
      { source: "mise", path: "/opt/mise/vlie" },
      { source: "aqua", path: "/opt/aqua/vlie" },
    ]);
    expect(calls).toEqual([`mise:${root}`, `aqua:${root}`]);
  });
});
