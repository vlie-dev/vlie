// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, describe, expect, it } from "vitest";
import { PLATFORMS, archiveName, archivePlatform } from "../scripts/release-assets.ts";
import { writeZip } from "./zip.ts";

function read(name: string): string {
  return readFileSync(
    join(import.meta.dirname, `../../../.github/workflows/${name}.yml`),
    "utf8",
  ).replaceAll("\r\n", "\n");
}

const packageArchive = readFileSync(
  join(import.meta.dirname, "../../../tools/package-server-archive.sh"),
  "utf8",
);
const toolchainAction = readFileSync(
  join(import.meta.dirname, "../../../.github/actions/setup-release-toolchain/action.yml"),
  "utf8",
);
const top = read("release");
const prepare = read("release-prepare");
const pkg = read("release-package");
/** The workflows that `release.yml` calls, then `release.yml` itself. */
const files = [
  read("release-build"),
  pkg,
  read("release-verify"),
  read("release-publish"),
  top,
];
const workflow = files.join("\n");

/** The text of one job, up to the next job's key. */
function job(name: string, from = files): string {
  const body = from.map((file) => file.split(`\n  ${name}:\n`)[1]).find((text) => text);
  if (body === undefined) {
    throw new Error(`the release workflows have no job ${name}`);
  }
  return body.split(/\n {2}\S/)[0] ?? "";
}

describe("the path from a release tag to the packages (REQ-0954)", () => {
  it("runs on a version tag", () => {
    expect(workflow).toContain('  push:\n    tags: ["v*"]\n');
  });

  it("packages every target from the server's archives and requires all eight", () => {
    expect(job("vscode")).toContain('npm run package -- --assets "$RUNNER_TEMP/server-archives"');
    expect(job("vscode")).toContain("name: vscode-packages");
    expect(job("bundle")).toContain("name: vscode-packages");
    expect(job("bundle")).toContain('"${#extensions[@]}" -ne 8');
  });

  it("attaches the assembled packages to the GitHub release", () => {
    expect(job("publish", [top])).toContain(
      "needs: [meta, packaging, verify]\n    if: needs.meta.outputs.publish == 'true'\n",
    );
    expect(job("draft")).toContain("name: ${{ inputs.artifact }}");
    expect(job("draft")).toContain('gh release create "$TAG" dist/*');
  });

  it("requires a successful preparation run on the exact tagged commit before any build", () => {
    expect(job("meta", [top])).toContain("actions/workflows/release-prepare.yml/runs");
    expect(job("meta", [top])).not.toContain("branch=main");
    expect(job("build", [top])).toContain("needs: meta");
    expect(prepare).toContain("uses: ./.github/workflows/release-package.yml");
    expect(top).toContain("uses: ./.github/workflows/release-package.yml");
    expect(job("check-vscode", [prepare])).toContain("npm run check-package");
    expect(job("vscode", [pkg])).not.toContain("npm run check-package");
    expect(prepare).not.toContain("--profile dist");
    expect(prepare).not.toContain("--release");
    expect(prepare).not.toContain("tools/pgo.sh");
  });

  it("publishes only after each macOS architecture verifies the download (REQ-9961)", () => {
    const verify = job("verify-macos");
    expect(job("verify", [top])).toContain("uses: ./.github/workflows/release-verify.yml");
    expect(verify).toContain("runner: macos-15-intel");
    expect(verify).toContain("runner: macos-15\n");
    expect(verify).toContain("name: ${{ inputs.artifact }}");
    expect(verify).toContain("tools/verify-macos-release.sh");
    expect(job("draft")).toContain("pattern: verification-*");
    expect(job("draft")).toContain("macOS verification after download");
  });
});

describe("archives are built on Linux from the natively checked binaries (REQ-0952, REQ-9962)", () => {
  it("builds every archive and inventory on Linux", () => {
    const pack = job("package", [pkg]);
    expect(pack).toContain("runs-on: ubuntu-24.04");
    expect(pack).toContain("tools/package-server-archive.sh");
    expect(pack).toContain("handoff handoff/signing dist");
    expect(packageArchive).toContain("cargo --locked xtask release-sbom server");
    for (const platform of PLATFORMS.map(archivePlatform)) {
      expect(pack, platform).toContain(`platform: ${platform},`);
    }
  });

  it("builds both executables and applies release profiles to the engine (REQ-9967)", () => {
    const build = job("build");
    expect(build).toContain('cargo build --locked --profile dist -p vlie --target "$TARGET"');
    expect(build).toContain('--profile dist -p vlied --target "$TARGET"');
    expect(build).toContain('tools/pgo.sh bolt "$ENGINE"');
    expect(build).toContain('tools/verify-server-pair.sh "$BIN" "$ENGINE" "$VERSION"');
  });

  it("requires an executable server in every non-Windows VSIX", () => {
    expect(job("vscode")).toContain('[[ "$mode" == -rwx* ]]');
  });

  it("leaves the native jobs to compile, sign, and run the binary", () => {
    for (const name of ["build", "sign-windows", "check-windows"]) {
      const native = job(name);
      expect(native, name).not.toContain("tar ");
      expect(native, name).not.toContain("Compress-Archive");
      expect(native, name).not.toContain("release-sbom");
    }
    expect(job("build")).toContain("name: binary-${{ matrix.platform }}");
    expect(job("build")).not.toContain("EXE=");
    expect(job("build")).toContain("Check the version and build identity");
    expect(job("build")).toContain('MACOSX_DEPLOYMENT_TARGET: "11.0"');
    expect(job("build")).toContain("uses: ./.github/actions/setup-release-toolchain");
    expect(job("build", [prepare])).toContain("uses: ./.github/actions/setup-release-toolchain");
    expect(toolchainAction).toContain("-C target-feature=+crt-static");
  });
});

describe("Windows Authenticode signing and verification (REQ-9961, REQ-9964)", () => {
  it("signs in a job that compiles nothing, through a federated identity", () => {
    expect(job("build")).not.toContain("id-token");
    const sign = job("sign-windows");
    expect(sign).toContain("id-token: write");
    expect(sign).toContain("environment: release-signing");
    expect(sign).toContain("uses: azure/login@");
    expect(sign).toContain("uses: Azure/artifact-signing-action@");
    expect(sign).toContain("timestamp-rfc3161:");
    expect(sign).not.toContain("cargo");
    expect(workflow).not.toContain("WINDOWS_CERTIFICATE");
  });

  it("checks each Windows binary on its own architecture after signing", () => {
    const check = job("check-windows");
    expect(check).toContain("runner: windows-11-arm");
    expect(check).toContain("needs: [sign-windows]");
    expect(check.indexOf("actions/checkout@")).toBeLessThan(
      check.indexOf("actions/download-artifact@"),
    );
    expect(check).toContain("windows/unsigned-$PLATFORM/vlie.exe");
    expect(check).toContain("name: binary-${{ matrix.platform }}");
    expect(check).not.toContain("zip");
    expect(job("packaging", [top])).toContain("needs: [meta, build]");
    expect(job("checksums", [pkg])).toContain("needs: [package]");
  });

  it("builds unsigned with a warning when no signing setting exists", () => {
    expect(job("sign-windows")).toContain("has no Windows signing configuration");
    expect(job("sign-windows")).toContain(
      "only $present of the $($names.Count) Windows signing settings",
    );
  });

  it("opens each win32 archive on its own architecture before the release is published", () => {
    const verify = job("verify-windows");
    expect(job("verify", [top])).toContain("uses: ./.github/workflows/release-verify.yml");
    expect(verify).toContain("runner: windows-11-arm");
    expect(verify).toContain("Expand-Archive");
    expect(verify).toContain("'LICENSE,THIRD-PARTY-NOTICES.txt,vlie.exe,vlied.exe'");
    expect(verify).toContain("tools/verify-server-pair.sh");
    expect(verify).toContain("./tools/verify-windows-release.ps1 -Archive $archive -Subject");
    expect(job("publish", [top])).toContain(
      "needs: [meta, packaging, verify]\n    if: needs.meta.outputs.publish == 'true'\n",
    );
  });

  it("links the run and the verification result from the release notes", () => {
    expect(job("draft")).toContain("actions/runs/$GITHUB_RUN_ID");
    expect(job("draft")).toContain("inputs.verification");
  });
});

const script = join(import.meta.dirname, "../../../tools/verify-windows-release.ps1");
const hasPwsh = spawnSync("pwsh", ["-NoProfile", "-Command", "1"]).status === 0;

function pwsh(command: string) {
  return spawnSync("pwsh", ["-NoProfile", "-NonInteractive", "-Command", command], {
    encoding: "utf8",
  });
}

describe.skipIf(!hasPwsh)("tools/verify-windows-release.ps1", () => {
  const dir = mkdtempSync(join(tmpdir(), "vlie-verify-"));
  const archive = join(dir, "vlie-0.0.0-win32-x64.zip");
  afterAll(() => rmSync(dir, { recursive: true, force: true }));
  const run = (setup = "") => pwsh(`${setup}& '${script}' -Archive '${archive}' -Subject 'Vlie'`);
  // Only Windows has Get-AuthenticodeSignature. Elsewhere PowerShell searches
  // every installed module before it gives up, which can outlast the test.
  const unsigned =
    process.platform === "win32"
      ? ""
      : "function Get-AuthenticodeSignature { [pscustomobject]@{ Status = 'NotSigned' } }; ";

  it("parses", () => {
    const result = pwsh(
      `$e = $null; [void][System.Management.Automation.Language.Parser]::ParseFile('${script}', [ref]$null, [ref]$e); exit $e.Count`,
    );
    expect(result.status).toBe(0);
  });

  it("rejects a missing checksum file", () => {
    writeFileSync(archive, "not a zip");
    const result = run();
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain("checksum file");
  });

  it("rejects a mismatched checksum", () => {
    writeFileSync(archive, "not a zip");
    writeFileSync(`${archive}.sha256`, `${"0".repeat(64)}  ${archive}\n`);
    const result = run();
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain("does not match");
  });

  function writeArchive(files: string[]) {
    const stage = join(dir, "stage");
    mkdirSync(stage, { recursive: true });
    for (const file of files) {
      writeFileSync(join(stage, file), "x");
    }
    writeZip(archive, stage, files);
    const hash = createHash("sha256").update(readFileSync(archive)).digest("hex");
    writeFileSync(`${archive}.sha256`, `${hash}  vlie-0.0.0-win32-x64.zip\n`);
  }

  it("rejects an archive whose client is unsigned", () => {
    writeArchive(["vlie.exe", "vlied.exe"]);
    const result = run(unsigned);
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain("vlie.exe");
    expect(result.stderr).toContain("NotSigned");
  });

  it("rejects an unsigned engine even when the client has a valid signature", () => {
    writeArchive(["vlie.exe", "vlied.exe"]);
    const result = run(`
      function Get-AuthenticodeSignature([string]$LiteralPath) {
        if ((Split-Path -Leaf $LiteralPath) -eq 'vlied.exe') {
          return [pscustomobject]@{ Status = 'NotSigned' }
        }
        [pscustomobject]@{
          Status = 'Valid'
          TimeStamperCertificate = [pscustomobject]@{ Subject = 'Timestamp fixture' }
          SignerCertificate = [pscustomobject]@{ Subject = 'Vlie fixture' }
        }
      };
    `);
    expect(result.status).not.toBe(0);
    expect(result.stdout).toContain("vlie.exe signed");
    expect(result.stderr).toContain("vlied.exe");
    expect(result.stderr).toContain("NotSigned");
  });
});

describe("SBOMs and attestations for the release assets (REQ-0964)", () => {
  it("inventories every server archive and every VSIX", () => {
    expect(job("package")).toContain("tools/package-server-archive.sh");
    expect(packageArchive).toContain("cargo --locked xtask release-sbom server");
    expect(job("vscode")).toContain("release-sbom vsix");
    expect(job("vscode")).toContain("node scripts/archive-platforms.ts");
    expect(job("vscode")).toContain("*.cdx.json");
    expect(job("bundle")).toContain('"${#inventories[@]}" -ne 16');
  });

  it("attests and verifies on every run, and never publishes from a manual one", () => {
    for (const name of ["provenance", "sbom"]) {
      expect(job(name)).not.toContain("if: needs.meta.outputs.publish");
      expect(job(name)).toContain("id-token: write");
      expect(job(name)).toContain("attestations: write");
      // The recipients' checks accept only `release.yml` as the signer.
      expect(top).toContain(`\n  ${name}:\n`);
    }
    expect(job("provenance")).toContain("subject-checksums: dist/SHA256SUMS");
    expect(job("sbom")).toContain("actions/attest@");
    expect(job("verify", [top])).toContain("needs: [meta, packaging, provenance, sbom]");
    expect(job("verify")).toContain('tools/verify-release.sh "$GITHUB_REF" dist');
    expect(job("publish", [top])).toContain(
      "needs: [meta, packaging, verify]\n    if: needs.meta.outputs.publish == 'true'\n",
    );
  });

  it("attests each target's VSIX and the archive it bundles", () => {
    const matrix = [
      ...job("sbom").matchAll(/target: ([^,\s]+), archive: ([^,\s]+), ext: ([^,\s]+) \}/g),
    ].map((m) => [m[1], m[2], m[3]]);
    expect(matrix).toHaveLength(PLATFORMS.length);
    for (const platform of PLATFORMS) {
      const archive = archiveName("1.2.3", platform);
      const entry = matrix.find((m) => m[0] === platform);
      expect(entry, platform).toBeDefined();
      expect(`vlie-1.2.3-${entry?.[1]}.${entry?.[2]}`).toBe(archive);
    }
  });

  it("pairs every VSIX target with the archive the packager bundles", () => {
    const pairs = execFileSync("node", ["scripts/archive-platforms.ts"], {
      cwd: join(import.meta.dirname, ".."),
      encoding: "utf8",
    })
      .trim()
      .split("\n");
    expect(pairs).toEqual(PLATFORMS.map((p) => `${p} ${archivePlatform(p)}`));
    expect(pairs).toContain("alpine-x64 linux-x64-musl");
    expect(pairs).toContain("linux-arm64 linux-arm64-glibc");
  });

  it("verifies the draft before it is made public and the download after", () => {
    const release = job("release");
    const draft = job("draft");
    expect(job("publish", [top])).toContain(
      "needs: [meta, packaging, verify]\n    if: needs.meta.outputs.publish == 'true'\n",
    );
    expect(job("verify-installers")).toContain("needs: [draft]");
    expect(release).toContain("needs: [draft, verify-installers]");
    const gate = draft.indexOf('tools/verify-release.sh "refs/tags/$TAG" "$RUNNER_TEMP/draft"');
    const publish = release.indexOf("--draft=false");
    expect(gate).toBeGreaterThan(-1);
    expect(publish).toBeGreaterThan(-1);
    expect(release.indexOf('"$RUNNER_TEMP/published"')).toBeGreaterThan(publish);
    expect(draft).toContain("cargo --locked xtask release-notes verification");
  });
});
