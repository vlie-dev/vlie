// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { PLATFORMS, archiveName, binaryName } from "../scripts/release-assets.ts";

const root = join(import.meta.dirname, "..");
const { version } = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as {
  version: string;
};

describe("npm run package (REQ-0950, REQ-0954)", () => {
  it("builds one package per target, each holding that target's binary", () => {
    const assets = mkdtempSync(join(tmpdir(), "vlie-release-"));
    const out = mkdtempSync(join(tmpdir(), "vlie-vsix-"));
    const sums = PLATFORMS.map((platform) => {
      const stage = mkdtempSync(join(tmpdir(), "vlie-stage-"));
      const exe = binaryName(platform);
      writeFileSync(join(stage, exe), `server for ${platform}\n`);
      const name = archiveName(version, platform);
      const archive = join(assets, name);
      if (name.endsWith(".zip")) {
        // Python writes the zip, as `zip` isn't installed everywhere `unzip` is.
        execFileSync("python3", ["-m", "zipfile", "-c", archive, exe], { cwd: stage });
      } else {
        execFileSync("tar", ["-czf", archive, "-C", stage, exe]);
      }
      return `${createHash("sha256").update(readFileSync(archive)).digest("hex")}  ${name}\n`;
    });
    writeFileSync(join(assets, "SHA256SUMS"), sums.join(""));

    const result = spawnSync("node", ["scripts/package.ts", "--assets", assets, "--out", out], {
      cwd: root,
      encoding: "utf8",
    });
    expect(result.status, result.stderr).toBe(0);

    for (const platform of PLATFORMS) {
      const vsix = join(out, `vlie-${version}-${platform}.vsix`);
      const read = (entry: string) =>
        execFileSync("unzip", ["-p", vsix, entry], { encoding: "utf8" });
      expect(read("extension.vsixmanifest")).toContain(`TargetPlatform="${platform}"`);
      expect(read(`extension/server/${binaryName(platform)}`)).toBe(`server for ${platform}\n`);
    }
    expect(existsSync(join(root, "server"))).toBe(false);
  }, 600_000);
});
