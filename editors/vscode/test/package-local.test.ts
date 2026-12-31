// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFileSync, spawnSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  checkVersion,
  localPackageName,
  localPlatform,
  rustTarget,
} from "../scripts/package-local.ts";

import { useReleaseXtask } from "./release-xtask.ts";

const builtXtask = useReleaseXtask(true);

const root = join(import.meta.dirname, "..");

describe("the local package's platform and name (REQ-0962)", () => {
  it("maps the machine to its Visual Studio Code target", () => {
    expect(localPlatform("darwin", "arm64", false)).toBe("darwin-arm64");
    expect(localPlatform("linux", "x64", false)).toBe("linux-x64");
    expect(localPlatform("linux", "x64", true)).toBe("alpine-x64");
    expect(localPlatform("linux", "arm64", true)).toBe("alpine-arm64");
    expect(localPlatform("win32", "arm64", false)).toBe("win32-arm64");
    expect(() => localPlatform("freebsd", "x64", false)).toThrow(/freebsd-x64/);
  });

  it("maps platform packages to Rust targets", () => {
    expect(rustTarget("linux-x64")).toBe("x86_64-unknown-linux-gnu");
    expect(rustTarget("alpine-arm64")).toBe("aarch64-unknown-linux-musl");
    expect(rustTarget("darwin-x64")).toBe("x86_64-apple-darwin");
    expect(rustTarget("win32-arm64")).toBe("aarch64-pc-windows-msvc");
  });

  it("names a bundled package by platform and the fallback without one, both marked local", () => {
    expect(localPackageName("0.0.1", "darwin-arm64")).toBe("vlie-0.0.1-darwin-arm64-local.vsix");
    expect(localPackageName("0.0.1", undefined)).toBe("vlie-0.0.1-local.vsix");
  });
});

describe("the bundled binary's version (REQ-0963)", () => {
  it("accepts a binary of the extension's version", () => {
    expect(() => checkVersion("vlie 0.0.1\n", "0.0.1")).not.toThrow();
    expect(() => checkVersion("vlie 0.0.2-pre-alpha\n", "0.0.2-pre-alpha")).not.toThrow();
  });

  it("refuses a binary of another version, naming both", () => {
    expect(() => checkVersion("vlie 0.1.0\n", "0.0.1")).toThrow(
      /0\.1\.0.*0\.0\.1|0\.0\.1.*0\.1\.0/,
    );
  });

  it("refuses a binary that prints no version line", () => {
    expect(() => checkVersion("other 0.0.1-alpha.0\n", "0.0.1")).toThrow(/vlie <version>/);
  });
});

describe("npm run package:local (REQ-0962, REQ-0963)", () => {
  const { vlieVersion } = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as {
    vlieVersion: string;
  };
  const run = (args: string[], env = process.env) =>
    spawnSync("node", ["scripts/package-local.ts", ...args], { cwd: root, encoding: "utf8", env });

  const stageServer = (out: string, { engine = true } = {}) => {
    const fixtures = join(out, "test", "fixtures");
    mkdirSync(fixtures, { recursive: true });
    writeFileSync(join(out, "package.json"), JSON.stringify({ vlieVersion }));
    mkdirSync(join(out, "schema"), { recursive: true });
    copyFileSync(
      join(root, "schema/settings.schema.json"),
      join(out, "schema/settings.schema.json"),
    );
    const server = join(fixtures, "stub-vlie.cjs");
    copyFileSync(join(root, "test/fixtures/stub-vlie.cjs"), server);
    chmodSync(server, 0o755);
    if (engine) {
      copyFileSync(join(root, "test/fixtures/vlied"), join(fixtures, "vlied"));
      chmodSync(join(fixtures, "vlied"), 0o755);
    }
    return { server, notices: join(fixtures, "THIRD-PARTY-NOTICES.txt") };
  };

  it("bundles a binary of the extension's version for this machine, executable, and cleans up", () => {
    const out = mkdtempSync(join(tmpdir(), "vlie-local-"));
    const { server, notices: adjacentNotices } = stageServer(out);
    writeFileSync(adjacentNotices, "fixture notices\n");
    const result = run(["--server", server, "--out", out]);
    expect(result.status, result.stderr).toBe(0);
    const name = localPackageName(
      vlieVersion,
      localPlatform(process.platform, process.arch, false),
    );
    const listing = execFileSync("unzip", ["-Z", join(out, name)], { encoding: "utf8" });
    expect(listing).toMatch(/-rwx.* extension\/server\/vlie\n/);
    expect(listing).toMatch(/-rwx.* extension\/server\/vlied\n/);
    const notices = execFileSync(
      "unzip",
      ["-p", join(out, name), "extension/server/THIRD-PARTY-NOTICES.txt"],
      { encoding: "utf8" },
    );
    expect(notices).toBe("fixture notices\n");
    expect(existsSync(join(root, "server"))).toBe(false);
  }, 120_000);

  it("stops before packaging when the binary has no vlied beside it", () => {
    const out = mkdtempSync(join(tmpdir(), "vlie-local-"));
    const { server } = stageServer(out, { engine: false });
    const result = run(["--server", server, "--out", out]);
    expect(result.status).not.toBe(0);
    expect(result.stderr).toMatch(/vlied is missing/);
    expect(existsSync(join(root, "server"))).toBe(false);
  }, 60_000);

  it("builds the fallback package after removing stale server contents", () => {
    const out = mkdtempSync(join(tmpdir(), "vlie-local-"));
    const serverDir = join(root, "server");
    mkdirSync(serverDir);
    try {
      writeFileSync(join(serverDir, "stale.jar"), "fixture");
      const result = run(["--out", out]);
      expect(result.status, result.stderr).toBe(0);
      const listing = execFileSync(
        "unzip",
        ["-Z1", join(out, localPackageName(vlieVersion, undefined))],
        {
          encoding: "utf8",
        },
      );
      expect(listing).not.toMatch(/extension\/server\//);
      expect(existsSync(serverDir)).toBe(false);
    } finally {
      rmSync(serverDir, { recursive: true, force: true });
      rmSync(out, { recursive: true, force: true });
    }
  }, 120_000);

  it("rejects a Java archive in the fallback package (REQ-0926)", () => {
    const out = mkdtempSync(join(tmpdir(), "vlie-local-"));
    const archive = join(root, "syntaxes", "package-local-fixture.jar");
    writeFileSync(archive, "fixture", { flag: "wx" });
    try {
      const result = run(["--out", out]);
      expect(result.status, result.stderr).toBe(1);
      expect(result.stderr).toContain("syntaxes/package-local-fixture.jar is a Java archive");
      expect(existsSync(join(out, localPackageName(vlieVersion, undefined)))).toBe(false);
    } finally {
      rmSync(archive, { force: true });
      rmSync(out, { recursive: true, force: true });
    }
  }, 120_000);

  it("rejects an undersized icon in the fallback package (REQ-0958)", () => {
    const out = mkdtempSync(join(tmpdir(), "vlie-local-"));
    const icon = join(root, "images", "icon.png");
    const original = readFileSync(icon);
    const smallIcon = Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aX6kAAAAASUVORK5CYII=",
      "base64",
    );
    try {
      writeFileSync(icon, smallIcon);
      const result = run(["--out", out]);
      expect(result.status, result.stderr).toBe(1);
      expect(result.stderr).toContain("images/icon.png is 1x1, below 128x128");
      expect(existsSync(join(out, localPackageName(vlieVersion, undefined)))).toBe(false);
    } finally {
      writeFileSync(icon, original);
      rmSync(out, { recursive: true, force: true });
    }
  }, 120_000);

  it.each([
    ["the xtask that Cargo builds", "", "cargo --locked xtask"],
    ["the xtask that VLIE_XTASK names", builtXtask, builtXtask],
  ])(
    "generates notices offline for a freshly built server with %s",
    (_, named, command) => {
      const out = mkdtempSync(join(tmpdir(), "vlie-local-"));
      const { server, notices: adjacentNotices } = stageServer(out);
      const platform = localPlatform(
        process.platform,
        process.arch,
        existsSync("/etc/alpine-release"),
      );
      const mise = join(out, "mise");
      writeFileSync(
        mise,
        `#!/bin/sh
set -eu
test "$MISE_EXEC_AUTO_INSTALL" = false
test "$MISE_OFFLINE" = true
test "$MISE_ACTIVATE_AGGRESSIVE" = true
test "$CARGO_NET_OFFLINE" = true
test "$*" = "exec github:EmbarkStudios/cargo-about -- ${command} server-notices --offline --target ${rustTarget(platform)}"
printf 'generated notices\n'
`,
        { mode: 0o755 },
      );
      const result = run(["--server", server, "--out", out], {
        ...process.env,
        VLIE_XTASK: named,
        PATH: [out, process.env.PATH].join(delimiter),
      });
      expect(result.status, result.stderr).toBe(0);
      const packageFile = join(out, localPackageName(vlieVersion, platform));
      expect(
        execFileSync("unzip", ["-p", packageFile, "extension/server/THIRD-PARTY-NOTICES.txt"], {
          encoding: "utf8",
        }),
      ).toBe("generated notices\n");
      expect(existsSync(adjacentNotices)).toBe(false);
      expect(existsSync(join(root, "server"))).toBe(false);
    },
    120_000,
  );

  it("rejects a sibling from another build", () => {
    const out = mkdtempSync(join(tmpdir(), "vlie-local-"));
    const { server } = stageServer(out);
    writeFileSync(join(out, "test/fixtures/vlied"), "#!/bin/sh\necho other-build\n");
    const result = run(["--server", server, "--out", out]);
    expect(result.status).not.toBe(0);
    expect(result.stderr).toMatch(/other-build, expected fixture-build/);
  });

  it("stops before packaging when the binary reports another version", () => {
    const out = mkdtempSync(join(tmpdir(), "vlie-local-"));
    const result = run([
      "--server",
      join(root, "test/fixtures/vlie-other-version.cjs"),
      "--out",
      out,
    ]);
    expect(result.status).not.toBe(0);
    expect(result.stderr).toMatch(/0\.1\.0/);
    expect(result.stderr).toContain(vlieVersion);
    expect(existsSync(join(root, "server"))).toBe(false);
  }, 60_000);
});
