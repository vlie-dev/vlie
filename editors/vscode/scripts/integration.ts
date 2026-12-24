// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Runs the integration tests in VS Code 1.91.0 against the stub server in
// test/fixtures, with only this extension enabled: once in a trusted
// workspace and once in an untrusted one. It starts VS Code itself, because
// @vscode/test-electron's runTests always adds --disable-workspace-trust.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { build } from "esbuild";
import { downloadAndUnzipVSCode } from "@vscode/test-electron";

const root = resolve(import.meta.dirname, "..");
execFileSync("npm", ["run", "-s", "build"], { cwd: root, stdio: "inherit" });
const out = join(root, "out", "integration");
const suites = {
  trusted: "lifecycle.test,documents.test,languages.test",
  untrusted: "untrusted.test",
} as const;
await build({
  entryPoints: [
    join(root, "test/integration/index.ts"),
    ...Object.values(suites)
      .flatMap((names) => names.split(","))
      .map((name) => join(root, `test/integration/${name}.ts`)),
  ],
  bundle: true,
  platform: "node",
  format: "cjs",
  target: "node20",
  // Bundle Mocha and its ESM imports for the VS Code 1.91 CommonJS test host.
  external: ["vscode"],
  outdir: out,
  // The package is "type": "module", and the test host loads these with require.
  outExtension: { ".js": ".cjs" },
});

const executable = await downloadAndUnzipVSCode("1.91.0");
for (const [suite, file] of Object.entries(suites)) {
  const scratch = mkdtempSync(join(tmpdir(), `vlie-integration-${suite}-`));
  const workspace = join(scratch, "workspace");
  mkdirSync(join(workspace, ".vscode"), { recursive: true });
  for (const name of [
    "A.java",
    "B.kt",
    "SyncFailed.java",
    "SyncRecovered.java",
    "Crash.java",
    "build.gradle.kts",
    "Unknown.java",
    "Comments.java",
    "Comments.kt",
    "Indent.java",
    "Hidden.java",
    "Shown.kt",
  ]) {
    writeFileSync(join(workspace, name), `// ${name}\n`);
  }
  const stubLog = join(scratch, "stub.jsonl");
  const stub = join(root, "test/fixtures/stub-vlie.cjs");
  // In the untrusted suite the stub comes from the user's settings, which
  // Restricted Mode honors, and the workspace names a binary and environment
  // that must be ignored (REQ-0914).
  const workspaceSettings =
    suite === "trusted"
      ? { "vlie.server.path": stub, "vlie.server.env": { VLIE_STUB_LOG: stubLog, VLIE_JOBS: "3" } }
      : { "vlie.server.path": "/nonexistent/vlie", "vlie.server.env": { VLIE_JOBS: "7" } };
  const userSettings =
    suite === "trusted"
      ? {}
      : {
          "vlie.server.path": stub,
          "vlie.server.env": { VLIE_STUB_LOG: stubLog },
          "vlie.sync": "automatic",
        };
  writeFileSync(join(workspace, ".vscode", "settings.json"), JSON.stringify(workspaceSettings));
  const user = join(scratch, "user");
  mkdirSync(join(user, "User"), { recursive: true });
  writeFileSync(
    join(user, "User", "settings.json"),
    JSON.stringify({ "security.workspace.trust.startupPrompt": "never", ...userSettings }),
  );
  const code = await new Promise<number | null>((done) => {
    spawn(
      executable,
      [
        workspace,
        "--disable-extensions",
        "--no-sandbox",
        "--no-zygote",
        "--disable-gpu",
        "--disable-gpu-sandbox",
        "--disable-dev-shm-usage",
        "--disable-updates",
        "--skip-welcome",
        "--skip-release-notes",
        "--user-data-dir",
        user,
        "--extensions-dir",
        join(scratch, "extensions"),
        `--extensionDevelopmentPath=${root}`,
        `--extensionTestsPath=${join(out, "index.cjs")}`,
        ...(suite === "trusted" ? ["--disable-workspace-trust"] : []),
      ],
      {
        env: {
          ...process.env,
          VLIE_STUB_LOG: stubLog,
          VLIE_USER_DIR: user,
          VLIE_SUITE: file
            .split(",")
            .map((name) => `${name}.cjs`)
            .join(","),
        },
        stdio: "inherit",
      },
    ).on("exit", done);
  });
  if (code !== 0) {
    console.error(`The ${suite} integration suite failed with exit code ${String(code)}.`);
    process.exitCode = 1;
  }
}
