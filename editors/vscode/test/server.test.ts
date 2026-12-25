// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it, onTestFinished } from "vitest";
import { locateServer, serverEnv } from "../src/server.ts";

const input = {
  setting: "/opt/vlie",
  extensionPath: "/ext",
  envPath: "/usr/bin",
  platform: "linux" as const,
  trusted: true,
};

function report(protocol: unknown = 2, daemon = "none") {
  return JSON.stringify({
    name: "vlie",
    version: "0.9.1",
    editor_protocol: protocol,
    editor_features: { protocol },
    daemon_state: daemon,
  });
}

describe("server resolution (REQ-9968)", () => {
  const system = "/usr/bin/vlie";
  const bundled = "/ext/server/vlie";
  const run = (outputs: Record<string, string>) => (path: string) => Promise.resolve(outputs[path]);
  const paired = () => Promise.resolve(true);

  it("uses the configured compatible pair before the system", async () => {
    const result = await locateServer(
      input,
      run({ "/opt/vlie": report(), [system]: report(2, "local") }),
      paired,
    );
    expect(result.found?.path).toBe("/opt/vlie");
  });
  it("prefers a running daemon among system candidates", async () => {
    const result = await locateServer(
      { ...input, envPath: "/first:/usr/bin" },
      run({ "/first/vlie": report(), [system]: report(2, "local"), [bundled]: report() }),
      paired,
    );
    expect(result.found?.path).toBe(system);
  });
  it("falls back to the bundle for incompatible protocol and reports the reason", async () => {
    const result = await locateServer(
      input,
      run({ [system]: report(1), [bundled]: report() }),
      paired,
    );
    expect(result.found?.path).toBe(bundled);
    expect(result.tried).toContainEqual({
      source: "path",
      path: system,
      reason: "incompatible protocol 1",
    });
  });
  it("never probes a system binary in an untrusted workspace", async () => {
    const probes: string[] = [];
    const result = await locateServer(
      { ...input, trusted: false },
      (path) => {
        probes.push(path);
        return Promise.resolve(report());
      },
      paired,
    );
    expect(result.found?.path).toBe("/opt/vlie");
    expect(probes).toEqual(["/opt/vlie"]);
  });
  it("accepts a mismatched local protocol when a remote daemon is configured", async () => {
    const result = await locateServer(
      { ...input, remote: "host:123" },
      run({ [system]: report(1) }),
      paired,
    );
    expect(result.found?.path).toBe(system);
  });
  it("uses remote state from the inspection even without an explicit address", async () => {
    const result = await locateServer(input, run({ [system]: report(1, "remote") }), paired);
    expect(result.found?.daemon).toBe("remote");
  });
  it.each([
    ["mise", "mise.toml"],
    ["aqua", "aqua.yaml"],
  ])("prefers a %s project pin to a running system daemon", async (tool, file) => {
    const root = mkdtempSync(join(tmpdir(), "vlie-pin-"));
    onTestFinished(() => rmSync(root, { recursive: true, force: true }));
    writeFileSync(join(root, file), "vlie");
    const pin = join(root, "vlie");
    const result = await locateServer(
      { ...input, root },
      run({ [pin]: report(), [system]: report(2, "local") }),
      paired,
      (name, cwd) => Promise.resolve(name === tool && cwd === root ? pin : undefined),
    );
    expect(result.found?.path).toBe(pin);
  });
  it("enforces source modes through resolution", async () => {
    const outputs = run({ [system]: report(), [bundled]: report() });
    expect((await locateServer({ ...input, source: "bundled" }, outputs, paired)).found?.path).toBe(
      bundled,
    );
    expect(
      (await locateServer({ ...input, source: "system" }, run({ [bundled]: report() }), paired))
        .found,
    ).toBeUndefined();
  });
  it("refuses an installation missing the sibling", async () => {
    const directory = mkdtempSync(join(tmpdir(), "vlie-lookup-"));
    onTestFinished(() => rmSync(directory, { recursive: true, force: true }));
    const client = join(directory, "vlie");
    writeFileSync(client, "");
    const lookup = { ...input, setting: client, trusted: false };
    const lone = await locateServer(lookup, run({ [client]: report() }));
    expect(lone.found).toBeUndefined();
    expect(lone.tried[0]?.reason).toBe("has no sibling engine");
    writeFileSync(join(directory, "vlied"), "");
    expect((await locateServer(lookup, run({ [client]: report() }))).found?.path).toBe(client);
  });
  it.skipIf(process.platform === "win32").each([
    ["linux", "vlie", "vlied"],
    ["win32", "vlie.exe", "vlied.exe"],
  ] as const)(
    "looks for the engine on the correct side of a %s symlink",
    async (platform, clientName, engineName) => {
      const directory = mkdtempSync(join(tmpdir(), "vlie-linked-client-"));
      onTestFinished(() => rmSync(directory, { recursive: true, force: true }));
      const installed = join(directory, "installed");
      mkdirSync(installed);
      writeFileSync(join(installed, clientName), "");
      writeFileSync(join(installed, engineName), "");
      const link = join(directory, clientName);
      symlinkSync(join(installed, clientName), link);
      const lookup = { ...input, platform, setting: link, trusted: false };
      if (platform === "win32") {
        expect((await locateServer(lookup, run({ [link]: report() }))).found).toBeUndefined();
        writeFileSync(join(directory, engineName), "");
      }
      expect((await locateServer(lookup, run({ [link]: report() }))).found?.path).toBe(link);
    },
  );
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
