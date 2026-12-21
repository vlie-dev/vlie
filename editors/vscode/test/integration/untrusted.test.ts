// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { strict as assert } from "node:assert";
import { existsSync, readFileSync } from "node:fs";
import * as vscode from "vscode";

const log = process.env.VLIE_STUB_LOG!;
const workspace = vscode.workspace.workspaceFolders![0]!.uri;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

interface Event {
  event: string;
  jobs?: string | null;
  trusted?: boolean | null;
  sync?: string | null;
  answer?: string | null;
  command?: string;
}

function events(): Event[] {
  return existsSync(log)
    ? readFileSync(log, "utf8")
        .split("\n")
        .filter(Boolean)
        .map((line) => JSON.parse(line) as Event)
    : [];
}

async function until(what: string, test: () => boolean, ms = 20_000): Promise<void> {
  const end = Date.now() + ms;
  while (!test()) {
    if (Date.now() > end) {
      throw new Error(`timed out waiting for ${what}: ${JSON.stringify(events())}`);
    }
    await sleep(100);
  }
}

async function open(name: string): Promise<void> {
  const document = await vscode.workspace.openTextDocument(vscode.Uri.joinPath(workspace, name));
  await vscode.window.showTextDocument(document);
}

describe("an untrusted workspace (ADR-0479)", () => {
  it("opens in Restricted Mode", () => {
    assert.equal(vscode.workspace.isTrusted, false);
  });

  it("starts the user's binary and ignores the workspace's path and environment (REQ-0914)", async () => {
    await open("A.java");
    await until("the server to start", () => events().some((e) => e.event === "start"));
    const starts = events().filter((e) => e.event === "start");
    assert.equal(starts.length, 1);
    assert.equal(starts[0]!.jobs, null);
  });

  it("sends initializationOptions.trusted as false in Restricted Mode (REQ-0756)", async () => {
    await until("the server to initialize", () => events().some((e) => e.event === "initialize"));
    assert.equal(events().find((e) => e.event === "initialize")!.trusted, false);
  });

  it("answers vlie.sync as ask whatever the user set (REQ-0912)", async () => {
    await until("the server to read its settings", () =>
      events().some((e) => e.event === "config"),
    );
    assert.equal(events().find((e) => e.event === "config")!.sync, "ask");
  });

  it("answers the server's sync prompt with no choice (REQ-0913)", async () => {
    await open("build.gradle.kts");
    await until("the prompt's answer", () => events().some((e) => e.event === "answer"));
    assert.equal(events().find((e) => e.event === "answer")!.answer, null);
  });

  it("refuses Vlie: Sync without sending it to the server (REQ-0913)", async () => {
    await vscode.commands.executeCommand("vlie.sync");
    await sleep(2_000);
    assert.equal(
      events().some((e) => e.event === "execute" && e.command === "vlie.sync"),
      false,
    );
  });
});
