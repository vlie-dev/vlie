// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const workflow = readFileSync(
  join(import.meta.dirname, "../../../.github/workflows/release.yml"),
  "utf8",
).replaceAll("\r\n", "\n");

/** The text of one job, up to the next job's key. */
function job(name: string): string {
  const body = workflow.split(`\n  ${name}:\n`)[1];
  if (body === undefined) {
    throw new Error(`release.yml has no job ${name}`);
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
    expect(job("release")).toContain("needs: [meta, bundle, verify-macos, verify-windows]");
    expect(job("release")).toContain("name: ${{ needs.bundle.outputs.artifact }}");
    expect(job("release")).toContain('gh release create "$TAG" dist/*');
  });

  it("publishes only after each macOS architecture verifies the download (REQ-9961)", () => {
    const verify = job("verify-macos");
    expect(verify).toContain("needs: [meta, bundle]");
    expect(verify).toContain("runner: macos-15-intel");
    expect(verify).toContain("runner: macos-15\n");
    expect(verify).toContain("name: ${{ needs.bundle.outputs.artifact }}");
    expect(verify).toContain("tools/verify-macos-release.sh");
    expect(job("release")).toContain("pattern: verification-*");
    expect(job("release")).toContain("macOS verification after download");
  });
});

describe("Windows Authenticode signing and verification (REQ-9961, REQ-9964)", () => {
  it("signs through a federated identity without a stored certificate", () => {
    const build = job("build");
    expect(build).toContain("id-token: write");
    expect(build).toContain("uses: azure/login@");
    expect(build).toContain("uses: Azure/artifact-signing-action@");
    expect(build).toContain("timestamp-rfc3161:");
    expect(build).not.toContain("WINDOWS_CERTIFICATE");
  });

  it("builds unsigned with a warning when no signing setting exists", () => {
    expect(job("build")).toContain("has no Windows signing configuration");
    expect(job("build")).toContain("only $present of the $($names.Count) Windows signing settings");
  });

  it("verifies the signed archives before the release is published", () => {
    const verify = job("verify-windows");
    expect(verify).toContain("needs: [meta, bundle]");
    expect(verify).toContain("./tools/verify-windows-release.ps1 -Archive");
    expect(job("release")).toContain("verify-windows");
  });
});
