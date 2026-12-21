// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { strict as assert } from "node:assert";
import { existsSync, readFileSync } from "node:fs";
import * as vscode from "vscode";

const log = process.env.VLIE_STUB_LOG!;
const workspace = vscode.workspace.workspaceFolders![0]!.uri;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function opened(name: string): number {
  return existsSync(log)
    ? readFileSync(log, "utf8")
        .split("\n")
        .filter(Boolean)
        .filter((line) => {
          const e = JSON.parse(line) as { event: string; uri?: string };
          return e.event === "open" && e.uri?.endsWith(name);
        }).length
    : 0;
}

async function edit(name: string, text: string): Promise<vscode.TextEditor> {
  const document = await vscode.workspace.openTextDocument(vscode.Uri.joinPath(workspace, name));
  const editor = await vscode.window.showTextDocument(document);
  await editor.edit((b) => b.replace(new vscode.Range(0, 0, document.lineCount, 0), text));
  editor.selection = new vscode.Selection(0, 0, 0, 0);
  return editor;
}

describe("Vlie's Java and Kotlin languages (ADR-0478)", () => {
  for (const name of ["Comments.java", "Comments.kt"]) {
    it(`toggles a // comment in ${name} (REQ-0917, REQ-0918, REQ-0931)`, async () => {
      const editor = await edit(name, "val x = 1\n");
      await vscode.commands.executeCommand("editor.action.commentLine");
      assert.equal(editor.document.lineAt(0).text, "// val x = 1");
    });

    it(`closes a brace in ${name} (REQ-0931)`, async () => {
      const editor = await edit(name, "\n");
      await vscode.commands.executeCommand("type", { text: "{" });
      assert.equal(editor.document.lineAt(0).text, "{}");
    });
  }

  it("indents after Enter with the server's on-type edit (REQ-0920)", async () => {
    // After a plain statement no built-in rule indents, so only the server's edit can.
    const editor = await edit("Indent.java", "int x = 1;\n");
    editor.selection = new vscode.Selection(0, 10, 0, 10);
    await vscode.commands.executeCommand("type", { text: "\n" });
    await sleep(1_000);
    assert.equal(editor.document.lineAt(1).text, "    ");
  });

  it("stops serving Java when vlie.java.enabled is off, and keeps Kotlin (REQ-0919)", async () => {
    await vscode.workspace
      .getConfiguration("vlie")
      .update("java.enabled", false, vscode.ConfigurationTarget.Workspace);
    await sleep(3_000);
    await vscode.window.showTextDocument(
      await vscode.workspace.openTextDocument(vscode.Uri.joinPath(workspace, "Hidden.java")),
    );
    await vscode.window.showTextDocument(
      await vscode.workspace.openTextDocument(vscode.Uri.joinPath(workspace, "Shown.kt")),
    );
    await sleep(3_000);
    assert.equal(opened("Hidden.java"), 0);
    assert.equal(opened("Shown.kt") > 0, true);
  });
});
