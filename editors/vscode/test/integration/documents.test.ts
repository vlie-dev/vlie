// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { strict as assert } from "node:assert";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import * as vscode from "vscode";

const log = process.env.VLIE_STUB_LOG!;
const workspace = vscode.workspace.workspaceFolders![0]!.uri;
const LIBRARY = vscode.Uri.parse("vlie-lib:///jdk/java/util/List.java");

function opened(uri: string): boolean {
  return (
    existsSync(log) &&
    readFileSync(log, "utf8")
      .split("\n")
      .filter(Boolean)
      .some((line) => {
        const e = JSON.parse(line) as { event: string; uri?: string };
        return e.event === "open" && e.uri === uri;
      })
  );
}

async function until(what: string, test: () => boolean, ms = 20_000): Promise<void> {
  const end = Date.now() + ms;
  while (!test()) {
    if (Date.now() > end) {
      throw new Error(`timed out waiting for ${what}`);
    }
    await new Promise((r) => setTimeout(r, 100));
  }
}

describe("library and debug documents (ADR-0480)", () => {
  it("opens a vlie-lib location with the server's text, and serves it to the server (REQ-0916)", async () => {
    const document = await vscode.workspace.openTextDocument(LIBRARY);
    await vscode.window.showTextDocument(document);
    assert.equal(document.getText(), "package java.util;\npublic interface List {}\n");
    assert.equal(document.languageId, "java");
    await until("the library document to reach the server", () =>
      opened("vlie-lib:///jdk/java/util/List.java"),
    );
  });

  it("goes to definition from a source file into the library class (REQ-0916)", async () => {
    const source = await vscode.workspace.openTextDocument(
      vscode.Uri.joinPath(workspace, "A.java"),
    );
    const locations = await vscode.commands.executeCommand<
      (vscode.Location | vscode.LocationLink)[]
    >("vscode.executeDefinitionProvider", source.uri, new vscode.Position(0, 1));
    const target = locations[0]!;
    assert.equal(
      ("targetUri" in target ? target.targetUri : target.uri).toString(),
      LIBRARY.toString(),
    );
  });

  it("opens the syntax tree as a read-only document holding exactly the server's text (REQ-0925)", async () => {
    const source = await vscode.workspace.openTextDocument(
      vscode.Uri.joinPath(workspace, "A.java"),
    );
    await vscode.window.showTextDocument(source);
    await vscode.commands.executeCommand("vlie.showSyntaxTree");
    const view = vscode.window.activeTextEditor!.document;
    assert.equal(view.uri.scheme, "vlie-debug");
    assert.equal(view.getText(), `SOURCE_FILE ${source.uri.toString()}\n  CLASS\n`);
  });

  it("opens the server's metrics as indented JSON (REQ-0925)", async () => {
    await vscode.commands.executeCommand("vlie.showMetrics");
    const view = vscode.window.activeTextEditor!.document;
    assert.equal(view.uri.scheme, "vlie-debug");
    assert.equal(view.getText(), '{\n  "availability": "FullSemantic",\n  "files": 3\n}');
  });
});

describe("what the server prints and what it doesn't hold (ADR-0482)", () => {
  it("shows a failure before initialize, and one warning once at its severity, with tracing off (REQ-0932)", async () => {
    const find = (dir: string): string[] =>
      readdirSync(dir).flatMap((name) => {
        const path = join(dir, name);
        return statSync(path).isDirectory() ? find(path) : name === "Vlie.log" ? [path] : [];
      });
    const output = () =>
      find(join(process.env.VLIE_USER_DIR!, "logs"))
        .map((file) => readFileSync(file, "utf8"))
        .join("\n")
        .split("\n");
    // The server restarts in other tests, so each start writes the failure
    // once and each initialization sends the warning once.
    const count = (event: string) =>
      readFileSync(log, "utf8")
        .split("\n")
        .filter(Boolean)
        .filter((line) => (JSON.parse(line) as { event: string }).event === event).length;
    const logged = (text: string) => output().filter((line) => line.includes(text));
    const extension = vscode.extensions.getExtension("vlie.vlie")!;
    const { vlieVersion } = extension.packageJSON as { vlieVersion: string };
    const versionMessage = `Vlie ${vlieVersion}`;
    assert.ok(
      String(await vscode.commands.executeCommand("vlie.version")).startsWith(versionMessage),
    );
    await until("the extension version in the Vlie output channel", () =>
      output().some((line) => line.endsWith(versionMessage)),
    );
    await until(
      "the failure and the warning in the Vlie output channel",
      () =>
        count("start") > 0 &&
        logged("stub-vlie: failure before initialize").length === count("start") &&
        logged("stub-vlie: routine warning").length === count("config"),
    );
    assert.equal(vscode.workspace.getConfiguration("vlie").get("trace.server"), "off");
    const failure = logged("stub-vlie: failure before initialize");
    assert.ok(
      failure.every((line) => /\[error\]/.test(line)),
      failure.join("\n"),
    );
    const warning = logged("stub-vlie: routine warning");
    assert.ok(warning.length > 0);
    assert.ok(
      warning.every((line) => /\[warning\]/.test(line)),
      warning.join("\n"),
    );
  });

  it("opens no view when the server doesn't hold the document (REQ-0933)", async () => {
    const source = await vscode.workspace.openTextDocument(
      vscode.Uri.joinPath(workspace, "Unknown.java"),
    );
    await vscode.window.showTextDocument(source);
    await vscode.commands.executeCommand("vlie.showSyntaxTree");
    assert.equal(vscode.window.activeTextEditor!.document.uri.toString(), source.uri.toString());
    assert.equal(
      vscode.workspace.textDocuments.some(
        (d) => d.uri.scheme === "vlie-debug" && d.uri.path.includes("Unknown.java"),
      ),
      false,
    );
  });
});
