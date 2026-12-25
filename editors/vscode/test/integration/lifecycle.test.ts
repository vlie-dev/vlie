// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { strict as assert } from "node:assert";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import * as vscode from "vscode";

const log = process.env.VLIE_STUB_LOG!;
const workspace = vscode.workspace.workspaceFolders![0]!.uri;

interface Event {
  pid: number;
  event: string;
  args?: string[];
  jobs?: string | null;
  textDocumentContent?: boolean;
  trusted?: boolean | null;
  uri?: string;
  command?: string;
}

function events(): Event[] {
  if (!existsSync(log)) {
    return [];
  }
  return readFileSync(log, "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line) as Event);
}

async function until(what: string, test: () => boolean, ms = 20_000): Promise<void> {
  const end = Date.now() + ms;
  while (!test()) {
    if (Date.now() > end) {
      throw new Error(`timed out waiting for ${what}: ${JSON.stringify(events())}`);
    }
    await new Promise((r) => setTimeout(r, 100));
  }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const starts = () => events().filter((e) => e.event === "start");
const opened = (name: string) => () =>
  events().some((e) => e.event === "open" && e.uri?.endsWith(name));

async function open(name: string): Promise<void> {
  const document = await vscode.workspace.openTextDocument(vscode.Uri.joinPath(workspace, name));
  await vscode.window.showTextDocument(document);
}

describe("the server's lifecycle (ADR-0477)", () => {
  let languageStatus: vscode.LanguageStatusItem | undefined;

  before(() => {
    const createItem = vscode.languages.createLanguageStatusItem;
    vscode.languages.createLanguageStatusItem = (id, selector) => {
      const item = createItem(id, selector);
      if (id === "vlie.status") {
        languageStatus = item;
      }
      return item;
    };
  });

  it("starts one `vlie lsp` for a Java and a Kotlin file (REQ-0907, REQ-0908)", async () => {
    await open("A.java");
    await open("B.kt");
    await until("both files to reach the server", () => opened("A.java")() && opened("B.kt")());
    assert.equal(starts().length, 1);
    assert.deepEqual(starts()[0]!.args, ["lsp"]);
  });

  it("passes vlie.server.env to the server (REQ-0909)", () => {
    assert.equal(starts()[0]!.jobs, "3");
  });

  it("declares the protocol 3.18 client capabilities (REQ-0910)", () => {
    const initialize = events().find((e) => e.event === "initialize");
    assert.equal(initialize?.textDocumentContent, true);
  });

  it("forwards workspace trust in initializationOptions.trusted (REQ-0756)", () => {
    const initialize = events().find((e) => e.event === "initialize");
    assert.equal(initialize?.trusted, true);
  });

  it("shows a sync failure and clears it after a successful sync (REQ-0901)", async () => {
    await open("SyncFailed.java");
    await until("the sync failure to appear", () => languageStatus?.text === "Vlie: Sync failed");
    const extension = vscode.extensions.getExtension("vlie.vlie")!;
    const { vlieVersion } = extension.packageJSON as { vlieVersion: string };
    const description = `Vlie ${vlieVersion} (setting), local daemon`;
    assert.equal(languageStatus?.detail, `${workspace.fsPath} — ${description}`);
    assert.equal(languageStatus?.severity, vscode.LanguageStatusSeverity.Error);
    assert.equal(languageStatus?.busy, false);

    await open("SyncRecovered.java");
    await until("the sync failure to clear", () => languageStatus?.text === "Vlie: Ready");
    assert.equal(languageStatus?.detail, `The server is running — ${description}`);
  });

  it("doesn't restart a server that exited without shutdown, until asked (REQ-0928)", async () => {
    await open("Crash.java");
    await until("the crash file to reach the server", opened("Crash.java"));
    await sleep(3_000);
    assert.equal(starts().length, 1);

    await vscode.commands.executeCommand("vlie.restartServer");
    await until("a second start", () => starts().length === 2);
    await sleep(1_000);
    assert.equal(starts().length, 2);
  });

  it("replaces a server that never answers shutdown and keeps the replacement (REQ-0928)", async () => {
    const hang = `${log}.hang-shutdown`;
    writeFileSync(hang, "");
    const alive = (pid: number) => {
      try {
        process.kill(pid, 0);
        return true;
      } catch {
        return false;
      }
    };
    try {
      const before = starts();
      const old = before[before.length - 1]!.pid;
      await vscode.commands.executeCommand("vlie.restartServer");
      await until("one replacement", () => starts().length === before.length + 1);
      const replacement = starts()[before.length]!.pid;
      // The client kills the old process about 2 s after the stop times out.
      await until("the old process to be killed", () => !alive(old));
      await sleep(2_000);
      assert.equal(starts().length, before.length + 1);
      assert.equal(alive(replacement), true);
      assert.equal(
        events().filter((e) => e.event === "initialize" && e.pid === replacement)[0]?.trusted,
        true,
      );

      // The replacement's commands are registered and reach it.
      assert.ok((await vscode.commands.getCommands(true)).includes("vlie.sync"));
      await vscode.commands.executeCommand("vlie.restart");
      await until("the command to reach the replacement", () =>
        events().some(
          (e) => e.event === "execute" && e.command === "vlie.restart" && e.pid === replacement,
        ),
      );
    } finally {
      rmSync(hang, { force: true });
    }
  });
});
