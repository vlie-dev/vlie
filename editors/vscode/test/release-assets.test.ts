// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, statSync, writeFileSync, mkdirSync } from "node:fs";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  PLATFORMS,
  archiveName,
  extractServer,
  parseChecksums,
  verifyArchive,
} from "../scripts/release-assets.ts";

describe("the server's release assets (REQ-0902)", () => {
  it("covers the eight native platforms the server releases", () => {
    expect([...PLATFORMS].sort()).toEqual(
      [
        "alpine-x64",
        "alpine-arm64",
        "darwin-arm64",
        "darwin-x64",
        "linux-arm64",
        "linux-x64",
        "win32-arm64",
        "win32-x64",
      ].sort(),
    );
  });

  it("names each archive vlie-<version>-<platform>, zip on Windows and tar.gz elsewhere", () => {
    expect(archiveName("0.2.0", "win32-arm64")).toBe("vlie-0.2.0-win32-arm64.zip");
    expect(archiveName("0.2.0", "linux-x64")).toBe("vlie-0.2.0-linux-x64-glibc.tar.gz");
    expect(archiveName("0.2.0", "alpine-arm64")).toBe("vlie-0.2.0-linux-arm64-musl.tar.gz");
  });

  it("reads SHA256SUMS in sha256sum's format", () => {
    const sums = parseChecksums(
      "abc123  vlie-0.2.0-linux-x64.tar.gz\ndef456 *vlie-0.2.0-win32-x64.zip\n\n",
    );
    expect(sums.get("vlie-0.2.0-linux-x64.tar.gz")).toBe("abc123");
    expect(sums.get("vlie-0.2.0-win32-x64.zip")).toBe("def456");
  });
});

function fixture(withNotices = true, withEngine = true): { dir: string; archive: string } {
  const dir = mkdtempSync(join(tmpdir(), "vlie-assets-"));
  const stage = join(dir, "stage");
  mkdirSync(stage);
  writeFileSync(join(stage, "vlie"), "#!/bin/sh\necho vlie 0.2.0\n", { mode: 0o755 });
  writeFileSync(join(stage, "LICENSE"), "licence\n");
  const archive = join(dir, archiveName("0.2.0", "linux-x64"));
  const entries = ["vlie", "LICENSE"];
  if (withEngine) {
    writeFileSync(join(stage, "vlied"), "engine\n");
    entries.push("vlied");
  }
  if (withNotices) {
    writeFileSync(join(stage, "THIRD-PARTY-NOTICES.txt"), "notices\n");
    entries.push("THIRD-PARTY-NOTICES.txt");
  }
  execFileSync("tar", ["-czf", archive, "-C", stage, ...entries]);
  return { dir, archive };
}

function sha256(file: string): string {
  return createHash("sha256").update(readFileSync(file)).digest("hex");
}

describe("checking and unpacking an archive (REQ-0902)", () => {
  it("accepts an archive whose checksum matches", async () => {
    const { archive } = fixture();
    const sums = new Map([[archiveName("0.2.0", "linux-x64"), sha256(archive)]]);
    await expect(verifyArchive(archive, sums)).resolves.toBeUndefined();
  });

  it("refuses an archive whose checksum differs, naming it", async () => {
    const { archive } = fixture();
    const sums = new Map([[archiveName("0.2.0", "linux-x64"), "0".repeat(64)]]);
    await expect(verifyArchive(archive, sums)).rejects.toThrow(archiveName("0.2.0", "linux-x64"));
  });

  it("refuses an archive SHA256SUMS doesn't list", async () => {
    const { archive } = fixture();
    await expect(verifyArchive(archive, new Map())).rejects.toThrow(/SHA256SUMS/);
  });

  it("unpacks the pair and notices and makes both binaries executable", async () => {
    const { dir, archive } = fixture();
    const out = join(dir, "ext", "server");
    const binary = await extractServer(archive, "linux-x64", out);
    expect(binary).toBe(join(out, "vlie"));
    expect(statSync(binary).mode & 0o111).not.toBe(0);
    expect(statSync(join(out, "vlied")).mode & 0o111).not.toBe(0);
    expect(() => statSync(join(out, "LICENSE"))).toThrow();
    expect(readFileSync(join(out, "THIRD-PARTY-NOTICES.txt"), "utf8")).toBe("notices\n");
  });

  it("rejects an archive that contains only the client", async () => {
    const { dir, archive } = fixture(true, false);
    await expect(extractServer(archive, "linux-x64", join(dir, "server"))).rejects.toThrow("vlied");
  });

  it("rejects archives without server notices", async () => {
    const { dir, archive } = fixture(false);
    await expect(extractServer(archive, "linux-x64", join(dir, "server"))).rejects.toThrow(
      "THIRD-PARTY-NOTICES.txt",
    );
  });
});
