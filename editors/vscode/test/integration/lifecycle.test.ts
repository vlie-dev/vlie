// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { strict as assert } from "node:assert";
import { existsSync, readFileSync } from "node:fs";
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
});
