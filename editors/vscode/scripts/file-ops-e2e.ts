// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Runs the file-operations end-to-end test in VS Code 1.91.0 against the real
// `vlie` and `vlied` binaries, checking file create/rename/move and daemon
// process hygiene in an isolated VLIE_DAEMON_DIR.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { build } from "esbuild";
import { downloadVSCode } from "./download-vscode.ts";

const root = resolve(import.meta.dirname, "..");
const repoRoot = resolve(root, "../..");
const vlieBin = resolve(
  process.env.VLIE_BIN ??
    join(repoRoot, "target/debug", process.platform === "win32" ? "vlie.exe" : "vlie"),
);
assert.ok(existsSync(vlieBin), `vlie binary not found at ${vlieBin}`);

execFileSync("npm", ["run", "-s", "build"], { cwd: root, stdio: "inherit" });
const out = join(root, "out", "file-ops-e2e");
await build({
  entryPoints: {
    index: join(root, "test/integration/index.ts"),
    "file-ops.test": join(root, "test/e2e/file-ops.test.ts"),
  },
  bundle: true,
  platform: "node",
  format: "cjs",
  target: "node20",
  external: ["vscode"],
  outdir: out,
  outExtension: { ".js": ".cjs" },
});

const executable = await downloadVSCode();
const scratch = mkdtempSync(
  join(process.platform === "win32" ? tmpdir() : "/tmp", "vlie-file-ops-e2e-"),
);
const workspace = join(scratch, "workspace");
const user = join(scratch, "user");
const daemonDir = scratch;

const env: NodeJS.ProcessEnv = { ...process.env };
for (const name of [
  "VLIE_DAEMON_DIR",
  "VLIE_NO_DAEMON",
  "VLIE_DAEMON_ENABLED",
  "VLIE_DAEMON_IDLE_TIMEOUT_SECS",
  "VLIE_DAEMON_MAX_MEMORY_MB",
  "VLIE_DAEMON_ADDRESS",
  "VLIE_DAEMON_LOG_LEVEL",
  "VLIE_DAEMON_ADDR",
  "VLIE_DAEMON_TOKEN",
  "VLIE_PATH_MAP",
  "VLIE_DAEMON_IDLE_SECS",
  "VLIE_DAEMON_PRESSURE_FILE",
]) {
  delete env[name];
}
env.VLIE_DAEMON_DIR = daemonDir;

function writeSource(relative: string, content: string): void {
  const full = join(workspace, relative);
  mkdirSync(resolve(full, ".."), { recursive: true });
  writeFileSync(full, content);
}

function listDaemonProcesses(dir: string): { serve: number; relay: number; lines: string[] } {
  const status = JSON.parse(
    execFileSync(vlieBin, ["daemon", "status", "--format", "json"], { env, encoding: "utf8" }),
  ) as { pid?: number; running?: boolean; log?: string };
  const output =
    process.platform === "win32"
      ? execFileSync(
          "powershell.exe",
          [
            "-NoProfile",
            "-Command",
            'Get-CimInstance Win32_Process -Filter "Name = \'vlied.exe\'" | ForEach-Object { "$($_.ProcessId) $($_.CommandLine)" }',
          ],
          { encoding: "utf8" },
        )
      : execFileSync("ps", ["-eo", "pid,args"], { encoding: "utf8" });
  const lines = output
    .split("\n")
    .filter(
      (line) =>
        line.includes("vlied") &&
        (line.includes(dir) ||
          (status.pid !== undefined && line.trimStart().startsWith(`${String(status.pid)} `))),
    );
  const serve = lines.filter((l) => l.includes("--serve")).length;
  const relay = lines.filter((l) => l.includes("--log-relay")).length;
  return { serve, relay, lines };
}

async function runVSCodeWindow(extraEnv: Record<string, string>): Promise<number | null> {
  return new Promise<number | null>((done, reject) => {
    const child = spawn(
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
        "--log",
        "trace",
        "--user-data-dir",
        user,
        "--extensions-dir",
        join(scratch, "extensions"),
        `--extensionDevelopmentPath=${root}`,
        `--extensionTestsPath=${join(out, "index.cjs")}`,
        "--disable-workspace-trust",
      ],
      {
        env: {
          ...env,
          VLIE_USER_DIR: user,
          VLIE_SUITE: "file-ops.test.cjs",
          ...extraEnv,
        },
        stdio: "inherit",
      },
    );
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      reject(new Error("file-ops e2e test timed out after 180s"));
    }, 180_000);
    child.on("exit", (exitCode) => {
      clearTimeout(timer);
      done(exitCode);
    });
  });
}

try {
  mkdirSync(join(workspace, ".vscode"), { recursive: true });
  mkdirSync(join(workspace, ".vlie"), { recursive: true });
  mkdirSync(join(workspace, "src/main/java/com/acme/sub"), { recursive: true });
  mkdirSync(join(workspace, "src/main/kotlin/com/acme/sub"), { recursive: true });
  mkdirSync(join(user, "User"), { recursive: true });

  writeFileSync(
    join(workspace, ".vlie", "project.json"),
    JSON.stringify({
      version: 2,
      modules: [
        {
          id: "app",
          source_roots: [
            { path: join(workspace, "src/main/java"), kind: "main", language: "java" },
            { path: join(workspace, "src/main/kotlin"), kind: "main", language: "kotlin" },
          ],
          compiler: { java_release: 17 },
        },
      ],
      working_set: ["app"],
    }),
  );

  writeSource(
    "src/main/java/com/acme/Existing.java",
    "package com.acme;\n\npublic class Existing {\n    public void use() {\n        RenameMe r = new RenameMe();\n    }\n}\n",
  );
  writeSource(
    "src/main/java/com/acme/RenameMe.java",
    "package com.acme;\n\npublic class RenameMe {\n}\n",
  );
  writeSource(
    "src/main/java/com/acme/MoveMe.java",
    "package com.acme;\n\npublic class MoveMe {\n}\n",
  );
  writeSource(
    "src/main/java/com/acme/UseMoved.java",
    "package com.acme;\n\npublic class UseMoved {\n    MoveMe m;\n}\n",
  );
  writeSource("src/main/kotlin/com/acme/KtRenameMe.kt", "package com.acme\n\nclass KtRenameMe\n");
  writeSource(
    "src/main/kotlin/com/acme/KtUseRename.kt",
    "package com.acme\n\nfun useKt(): KtRenameMe = KtRenameMe()\n",
  );
  writeSource("src/main/kotlin/com/acme/KtMoveMe.kt", "package com.acme\n\nclass KtMoveMe\n");
  writeSource(
    "src/main/kotlin/com/acme/KtUseMoved.kt",
    "package com.acme\n\nfun useMovedKt(): KtMoveMe = KtMoveMe()\n",
  );

  writeFileSync(
    join(workspace, ".vscode", "settings.json"),
    JSON.stringify({
      "vlie.server.path": vlieBin,
      "vlie.trace.server": "verbose",
      "vlie.server.env": { VLIE_DAEMON_DIR: daemonDir },
    }),
  );
  writeFileSync(
    join(user, "User", "settings.json"),
    JSON.stringify({
      "security.workspace.trust.startupPrompt": "never",
      "vlie.trace.server": "verbose",
    }),
  );

  const firstCode = await runVSCodeWindow({});
  assert.equal(firstCode, 0, `file-ops e2e test failed with exit code ${String(firstCode)}`);

  // Launch a second VS Code window on the same workspace, user directory, and
  // VLIE_DAEMON_DIR to exercise a real window reload against the same daemon.
  const reloadCode = await runVSCodeWindow({ VLIE_FILE_OPS_RELOAD: "1" });
  assert.equal(reloadCode, 0, `file-ops e2e reload failed with exit code ${String(reloadCode)}`);

  // Verify exactly one daemon (--serve) and one log relay (--log-relay) remain.
  const statusBefore = JSON.parse(
    execFileSync(vlieBin, ["daemon", "status", "--format", "json"], { env, encoding: "utf8" }),
  ) as { running?: boolean; pid?: number; log?: string };
  assert.ok(typeof statusBefore.pid === "number", "expected daemon to still be running");
  const procs = listDaemonProcesses(daemonDir);
  assert.equal(
    procs.serve,
    1,
    `expected 1 vlied --serve process, found ${String(procs.serve)}: ${procs.lines.join(" | ")}`,
  );
  assert.equal(
    procs.relay,
    1,
    `expected 1 vlied --log-relay process, found ${String(procs.relay)}: ${procs.lines.join(" | ")}`,
  );

  execFileSync(vlieBin, ["daemon", "stop"], { env, stdio: "inherit" });
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    const status = JSON.parse(
      execFileSync(vlieBin, ["daemon", "status", "--format", "json"], { env, encoding: "utf8" }),
    ) as { running?: boolean };
    if (status.running === false) {
      break;
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  assert.ok(statusBefore.log && existsSync(statusBefore.log), "expected daemon log file to exist");
  const daemonLog = readFileSync(statusBefore.log, "utf8");
  assert.ok(
    daemonLog.includes("stopped, as shutdown was requested"),
    `expected stop reason in daemon log:\n${daemonLog}`,
  );
} finally {
  try {
    execFileSync(vlieBin, ["daemon", "stop"], { env, stdio: "ignore" });
  } catch {
    // Already stopped.
  }
  rmSync(scratch, { recursive: true, force: true, maxRetries: 5 });
}
