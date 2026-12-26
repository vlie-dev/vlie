// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFileSync, spawn } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { createServer } from "node:net";
import { join, resolve } from "node:path";
import { build } from "esbuild";
import { resolveCliPathFromVSCodeExecutablePath } from "@vscode/test-electron";
import assert from "node:assert/strict";
import { downloadVSCode } from "./download-vscode.ts";

const vsix = resolve(process.argv[2]!);
const root = resolve(import.meta.dirname, "..");
const executable = await downloadVSCode();
const cli = resolveCliPathFromVSCodeExecutablePath(executable);

// Accept the actual modal dialogs in the local test renderer.
async function availablePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const address = server.address();
  assert.ok(address && typeof address !== "string");
  await new Promise<void>((resolve, reject) =>
    server.close((error) => (error ? reject(error) : resolve())),
  );
  return address.port;
}

// VS Code draws both prompts in its custom dialog. Return the clicked action
// so the runner can verify it actually exercised both user decisions.
async function acceptDialogs(port: number): Promise<string[]> {
  const response = await fetch("http://127.0.0.1:" + port + "/json/list", {
    signal: AbortSignal.timeout(2000),
  });
  const pages = (await response.json()) as { webSocketDebuggerUrl?: string; type: string }[];
  const accepted: string[] = [];
  for (const page of pages.filter((page) => page.type === "page" && page.webSocketDebuggerUrl)) {
    const socket = new WebSocket(page.webSocketDebuggerUrl!);
    await new Promise<void>((resolve, reject) => {
      socket.addEventListener("open", () => resolve(), { once: true });
      socket.addEventListener("error", reject, { once: true });
    });
    try {
      const action = await new Promise<string | undefined>((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("Renderer did not answer")), 3000);
        socket.addEventListener("message", (event) => {
          const message = JSON.parse(String(event.data)) as {
            id?: number;
            result?: { result: { value?: string } };
          };
          if (message.id !== 1) return;
          clearTimeout(timer);
          resolve(message.result?.result.value);
        });
        socket.send(
          JSON.stringify({
            id: 1,
            method: "Runtime.evaluate",
            params: {
              returnByValue: true,
              expression:
                "(() => { for (const button of document.querySelectorAll('.monaco-dialog-box button, .monaco-dialog-box a.monaco-button')) {" +
                "const label = button.getAttribute('aria-label') || button.textContent.trim();" +
                "if (label.startsWith('Yes, I trust the authors') || label === 'Trust' || label === 'Sync') {" +
                "if (button.getClientRects().length) { button.click(); return label === 'Sync' ? 'sync' : 'trust'; } }} })()",
            },
          }),
        );
      });
      if (action) accepted.push(action);
    } finally {
      socket.close();
    }
  }
  return accepted;
}

// Wait for the daemon to drain, and on Windows for the executable to be released.
async function stopDaemon(client: string, env: NodeJS.ProcessEnv): Promise<void> {
  const status = () =>
    JSON.parse(
      execFileSync(client, ["daemon", "status", "--format", "json"], { env, encoding: "utf8" }),
    ) as { pid?: number; running?: boolean };
  const { pid } = status();
  execFileSync(client, ["daemon", "stop"], { env, stdio: "inherit" });
  const deadline = Date.now() + 60_000;
  const stopped = () => {
    if (status().running !== false) return false;
    if (process.platform !== "win32" || pid === undefined) return true;
    try {
      process.kill(pid, 0);
      return false;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ESRCH") return true;
      throw error;
    }
  };
  while (!stopped()) {
    assert.ok(Date.now() < deadline, "Scenario daemon did not stop");
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
}

for (const project of ["maven", "gradle"]) {
  // Keep the isolated daemon socket within the Unix socket path limit.
  const scratch = mkdtempSync(
    join(process.platform === "win32" ? tmpdir() : "/tmp", "vlie-e2e-" + project + "-"),
  );
  const workspace = join(scratch, "workspace");
  const extensions = join(scratch, "extensions");
  const user = join(scratch, "user");
  const harness = join(scratch, "harness");
  const result = join(scratch, "result.txt");
  const env: NodeJS.ProcessEnv = { ...process.env };
  // Match the Rust integration harness: ambient daemon overrides must not
  // redirect, disable, or change the lifetime of the scenario's daemon.
  const daemonOverrides = [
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
  ];
  for (const name of Object.keys(env)) {
    // Windows environment variable names are case-insensitive.
    if (daemonOverrides.includes(process.platform === "win32" ? name.toUpperCase() : name)) {
      delete env[name];
    }
  }
  env.VLIE_DAEMON_DIR = scratch;
  let client: string | undefined;
  const failures: unknown[] = [];
  try {
    cpSync(join(process.env.VLIE_E2E_FIXTURES ?? join(root, "test/e2e"), project), workspace, {
      recursive: true,
    });
    mkdirSync(join(user, "User"), { recursive: true });
    mkdirSync(harness);
    writeFileSync(
      join(harness, "package.json"),
      JSON.stringify({
        name: "vlie-e2e-harness",
        publisher: "test",
        version: "1.0.0",
        engines: { vscode: "^1.91.0" },
        main: "./scenario.cjs",
        activationEvents: ["onStartupFinished"],
        capabilities: { untrustedWorkspaces: { supported: true } },
      }),
    );
    await build({
      entryPoints: [join(root, "test/e2e/scenario.ts")],
      outfile: join(harness, "scenario.cjs"),
      bundle: true,
      platform: "node",
      format: "cjs",
      external: ["vscode"],
    });
    writeFileSync(
      join(user, "User/settings.json"),
      JSON.stringify({
        "security.workspace.trust.startupPrompt": "always",
        "vlie.captureBuildDiagnostics": false,
        "vlie.server.source": "bundled",
        "vlie.trace.server": "verbose",
        "workbench.startupEditor": "none",
        "window.dialogStyle": "custom",
      }),
    );
    const args = ["--user-data-dir", user, "--extensions-dir", extensions];
    execFileSync(cli, [...args, "--install-extension", vsix, "--force"], {
      stdio: "inherit",
      shell: process.platform === "win32",
    });
    const binary = process.platform === "win32" ? "vlie.exe" : "vlie";
    client = readdirSync(extensions)
      .map((name) => join(extensions, name, "server", binary))
      .find((path) => existsSync(path));
    assert.ok(client, "The installed extension must bundle Vlie");
    const port = await availablePort();
    const child = spawn(
      executable,
      [
        ...args,
        workspace,
        "--no-sandbox",
        "--disable-gpu",
        "--disable-updates",
        "--no-zygote",
        "--disable-gpu-sandbox",
        "--disable-dev-shm-usage",
        "--skip-welcome",
        "--skip-release-notes",
        "--remote-debugging-address=127.0.0.1",
        "--remote-debugging-port=" + port,
        "--log",
        "trace",
        "--extensionDevelopmentPath=" + harness,
      ],
      {
        env: {
          ...env,
          VLIE_E2E_EXTENSIONS: extensions,
          VLIE_E2E_USER: user,
          VLIE_E2E_RESULT: result,
        },
        stdio: "inherit",
      },
    );
    const exited = new Promise<number | null>((resolve, reject) => {
      child.once("exit", resolve);
      child.once("error", reject);
    });
    let done = false;
    void exited.then(
      () => {
        done = true;
      },
      () => {
        done = true;
      },
    );
    const accepted = new Set<string>();
    const deadline = Date.now() + 360_000;
    while (!done && Date.now() < deadline) {
      try {
        for (const action of await acceptDialogs(port)) accepted.add(action);
      } catch {
        /* The renderer is not ready yet. */
      }
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
    if (!done) {
      child.kill();
      await exited;
      throw new Error(project + ": VS Code scenario timed out");
    }
    assert.equal(await exited, 0, project + ": installed extension scenario failed");
    assert.ok(existsSync(result), "Scenario extension did not write a result");
    assert.equal(readFileSync(result, "utf8"), "passed");
    assert.ok(accepted.has("trust"), "Workspace trust dialog was not accepted");
    assert.ok(accepted.has("sync"), "First-sync dialog was not accepted");
  } catch (error) {
    failures.push(error);
  } finally {
    // The daemon outlives VS Code and Windows keeps its bundled executable
    // locked until it exits. Stop only the daemon belonging to this scenario.
    try {
      if (client) {
        await stopDaemon(client, env);
      }
    } catch (error) {
      failures.push(error);
    } finally {
      try {
        rmSync(scratch, { recursive: true, force: true, maxRetries: 5 });
      } catch (error) {
        failures.push(error);
      }
    }
  }
  if (failures.length > 0) {
    throw new AggregateError(failures, project + ": VS Code scenario or cleanup failed");
  }
}
