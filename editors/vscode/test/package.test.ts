// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it, onTestFinished } from "vitest";
import {
  PLATFORMS,
  SERVER_NOTICES,
  archiveName,
  binaryName,
  engineName,
  packageVersion,
} from "../scripts/release-assets.ts";

const root = join(import.meta.dirname, "..");
const manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as {
  version: string;
  vlieVersion: string;
};

function packageFixture(cleanup: (callback: () => void) => void, packageManifest: typeof manifest) {
  const dir = mkdtempSync(join(tmpdir(), "vlie-package-"));
  cleanup(() => rmSync(dir, { recursive: true, force: true }));
  const editor = join(dir, "editors", "vscode");
  mkdirSync(editor, { recursive: true });
  mkdirSync(join(dir, "tools"));
  cpSync(join(root, "../../tools/release_version.py"), join(dir, "tools/release_version.py"));
  writeFileSync(join(editor, "package.json"), JSON.stringify(packageManifest));
  return editor;
}

describe("VS Code package version metadata", () => {
  it.each([
    ["0.0.2", "0.0.2-pre-alpha", ["--pre-release"]],
    ["1.0.0", "1.0.0", []],
  ] as const)("uses registry version %s for %s", (numeric, full, args) => {
    const editor = packageFixture(onTestFinished, { version: numeric, vlieVersion: full });
    expect(packageVersion(editor)).toEqual({ version: full, args });
  });

  it("rejects a numeric version that disagrees with the full version", ({ onTestFinished }) => {
    const editor = packageFixture(onTestFinished, {
      version: "0.0.3",
      vlieVersion: "0.0.2-pre-alpha",
    });
    expect(() => packageVersion(editor)).toThrow("manifest version does not match 0.0.2-pre-alpha");
  });
});

describe("npm run package (REQ-0950, REQ-0954, REQ-0965)", () => {
  it("builds one package per target, each holding that target's pair and notices", ({
    onTestFinished,
  }) => {
    const version = manifest.vlieVersion.includes("-") ? manifest.vlieVersion : "0.0.2-pre-alpha";
    const numeric = version.split("-")[0]!;
    const editor = packageFixture(onTestFinished, {
      ...manifest,
      version: numeric,
      vlieVersion: version,
    });
    for (const name of [
      "scripts",
      "src",
      "LICENSE",
      "README.md",
      "CHANGELOG.md",
      ".vscodeignore",
      "images",
      "syntaxes",
      "language-configuration",
    ]) {
      cpSync(join(root, name), join(editor, name), { recursive: true });
    }
    symlinkSync(join(root, "node_modules"), join(editor, "node_modules"), "junction");
    const assets = mkdtempSync(join(tmpdir(), "vlie-release-"));
    const out = mkdtempSync(join(tmpdir(), "vlie-vsix-"));
    onTestFinished(() => rmSync(assets, { recursive: true, force: true }));
    onTestFinished(() => rmSync(out, { recursive: true, force: true }));
    const sums = PLATFORMS.map((platform) => {
      const stage = mkdtempSync(join(tmpdir(), "vlie-stage-"));
      onTestFinished(() => rmSync(stage, { recursive: true, force: true }));
      const exe = binaryName(platform);
      writeFileSync(join(stage, exe), `server for ${platform}\n`);
      writeFileSync(join(stage, SERVER_NOTICES), `notices for ${platform}\n`);
      const engine = engineName(platform);
      writeFileSync(join(stage, engine), `engine for ${platform}\n`);
      const entries = [exe, engine, SERVER_NOTICES];
      const name = archiveName(version, platform);
      const archive = join(assets, name);
      if (name.endsWith(".zip")) {
        // Python writes the zip, as `zip` isn't installed everywhere `unzip` is.
        execFileSync("python3", ["-m", "zipfile", "-c", archive, ...entries], { cwd: stage });
      } else {
        execFileSync("tar", ["-czf", archive, "-C", stage, ...entries]);
      }
      return `${createHash("sha256").update(readFileSync(archive)).digest("hex")}  ${name}\n`;
    });
    writeFileSync(join(assets, "SHA256SUMS"), sums.join(""));

    const result = spawnSync("node", ["scripts/package.ts", "--assets", assets, "--out", out], {
      cwd: editor,
      encoding: "utf8",
    });
    expect(result.status, result.stderr).toBe(0);

    for (const platform of PLATFORMS) {
      const vsix = join(out, `vlie-${version}-${platform}.vsix`);
      const read = (entry: string) =>
        execFileSync("unzip", ["-p", vsix, entry], { encoding: "utf8" });
      const manifest = read("extension.vsixmanifest");
      expect(manifest).toContain(`TargetPlatform="${platform}"`);
      expect(manifest).toContain(`Version="${numeric}"`);
      expect(manifest).toContain("Microsoft.VisualStudio.Code.PreRelease");
      expect(JSON.parse(read("extension/package.json"))).toMatchObject({ vlieVersion: version });
      expect(read(`extension/server/${binaryName(platform)}`)).toBe(`server for ${platform}\n`);
      expect(read(`extension/server/${engineName(platform)}`)).toBe(`engine for ${platform}\n`);
      expect(read(`extension/server/${SERVER_NOTICES}`)).toBe(`notices for ${platform}\n`);
    }
    expect(existsSync(join(editor, "server"))).toBe(false);
  }, 600_000);
});
