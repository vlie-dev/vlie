// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { strict as assert } from "node:assert";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import * as vscode from "vscode";

const workspace = vscode.workspace.workspaceFolders![0]!.uri;
const userDir = process.env.VLIE_USER_DIR!;

function findVlieLogs(dir: string): string[] {
  if (!existsSync(dir)) {
    return [];
  }
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? findVlieLogs(path) : name === "Vlie.log" ? [path] : [];
  });
}

function vlieLogText(): string {
  return findVlieLogs(join(userDir, "logs"))
    .map((file) => readFileSync(file, "utf8"))
    .join("\n");
}

function countMethodFor(method: string, fragment: string): number {
  const lines = vlieLogText().split("\n");
  let count = 0;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    if (!line.includes(`Sending request '${method}`)) {
      continue;
    }
    const window = lines.slice(i, i + 20).join("\n");
    if (window.includes(fragment)) {
      count += 1;
    }
  }
  return count;
}

function logExcerpt(method: string): string {
  const text = vlieLogText();
  const matching = text
    .split("\n")
    .filter((l) => l.includes(method) || l.includes("Sending request") || l.includes("willRename"));
  return `Vlie.log (${String(text.length)} bytes), matching lines:\n${matching.slice(-20).join("\n")}`;
}

async function until<T>(
  what: string,
  probe: () => T | undefined | Promise<T | undefined>,
  ms = 10_000,
): Promise<T> {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    const value = await probe();
    if (value !== undefined) {
      return value;
    }
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  throw new Error(`timed out waiting for ${what}`);
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const normalizeEol = (text: string): string => text.replace(/\r\n/g, "\n");

async function createThroughWorkspace(relativePath: string): Promise<vscode.Uri> {
  const uri = vscode.Uri.joinPath(workspace, relativePath);
  const edit = new vscode.WorkspaceEdit();
  edit.createFile(uri, { ignoreIfExists: true });
  const applied = await vscode.workspace.applyEdit(edit);
  assert.equal(applied, true, `workspace.applyEdit failed for create ${relativePath}`);
  return uri;
}

async function renameThroughWorkspace(
  oldRelative: string,
  newRelative: string,
): Promise<vscode.Uri> {
  const oldUri = vscode.Uri.joinPath(workspace, oldRelative);
  const newUri = vscode.Uri.joinPath(workspace, newRelative);
  const edit = new vscode.WorkspaceEdit();
  edit.renameFile(oldUri, newUri, { overwrite: true });
  const applied = await vscode.workspace.applyEdit(edit);
  assert.equal(
    applied,
    true,
    `workspace.applyEdit failed for rename ${oldRelative} -> ${newRelative}`,
  );
  return newUri;
}

describe("file operations end-to-end against real vlie", () => {
  const isReload = process.env.VLIE_FILE_OPS_RELOAD === "1";

  before(async () => {
    const existing = vscode.Uri.joinPath(workspace, "src/main/java/com/acme/Existing.java");
    const doc = await vscode.workspace.openTextDocument(existing);
    await vscode.window.showTextDocument(doc);
    // Wait until semantic analysis is ready (go-to-definition resolves RenameMe/Renamed).
    await until("semantic indexing to complete", async () => {
      const locations = await vscode.commands.executeCommand<
        (vscode.Location | vscode.LocationLink)[]
      >("vscode.executeDefinitionProvider", existing, new vscode.Position(4, 10));
      return locations && locations.length > 0 ? true : undefined;
    });
  });

  if (isReload) {
    it("creates and renames after a full window reload against the same daemon", async () => {
      const uri = await createThroughWorkspace("src/main/java/com/acme/Reloaded.java");
      const expected = "package com.acme;\n\npublic class Reloaded {\n}\n";
      await until("Reloaded.java starting text", async () => {
        const d = await vscode.workspace.openTextDocument(uri);
        return normalizeEol(d.getText()) === expected ? true : undefined;
      });
      assert.equal(
        countMethodFor("workspace/willCreateFiles", "Reloaded.java"),
        0,
        "expected 0 willCreateFiles for Reloaded.java",
      );
      const renamedUri = await renameThroughWorkspace(
        "src/main/java/com/acme/Reloaded.java",
        "src/main/java/com/acme/ReloadedRenamed.java",
      );
      await sleep(500);
      const renamed = await vscode.workspace.openTextDocument(renamedUri);
      assert.ok(
        renamed.getText().includes("public class ReloadedRenamed"),
        `expected class ReloadedRenamed, got:\n${renamed.getText()}`,
      );
      assert.equal(
        countMethodFor("workspace/willRenameFiles", "Reloaded.java"),
        1,
        "expected exactly 1 willRenameFiles for Reloaded.java",
      );
    });
    return;
  }

  it("creates a Java file with starting text, at most one willCreateFiles, and working undo", async () => {
    const uri = await createThroughWorkspace("src/main/java/com/acme/Created.java");
    const expected = "package com.acme;\n\npublic class Created {\n}\n";
    const doc = await until("Java starting text to arrive", async () => {
      const d = await vscode.workspace.openTextDocument(uri);
      return normalizeEol(d.getText()) === expected ? d : undefined;
    });
    await sleep(500);
    assert.equal(normalizeEol(doc.getText()), expected);
    const willCreates = countMethodFor("workspace/willCreateFiles", "Created.java");
    assert.equal(
      willCreates,
      0,
      `expected 0 willCreateFiles for Created.java, got ${String(willCreates)}`,
    );
    assert.equal(
      vlieLogText().includes("Unable to determine file type for"),
      false,
      "must not loop with 'Unable to determine file type'",
    );

    // Undo in the new file must revert the inserted starting text.
    await vscode.window.showTextDocument(doc);
    await vscode.commands.executeCommand("undo");
    await until("undo to clear starting text", () => (doc.getText() === "" ? true : undefined));
    await vscode.commands.executeCommand("redo");
    await until("redo to restore starting text", () =>
      normalizeEol(doc.getText()) === expected ? true : undefined,
    );
  });

  it("creates a Kotlin file with starting text, at most one willCreateFiles, and working undo", async () => {
    const uri = await createThroughWorkspace("src/main/kotlin/com/acme/KtCreated.kt");
    const expected = "package com.acme\n";
    const doc = await until("Kotlin starting text to arrive", async () => {
      const d = await vscode.workspace.openTextDocument(uri);
      return normalizeEol(d.getText()) === expected ? d : undefined;
    });
    await sleep(500);
    assert.equal(normalizeEol(doc.getText()), expected);
    const willCreates = countMethodFor("workspace/willCreateFiles", "KtCreated.kt");
    assert.equal(
      willCreates,
      0,
      `expected 0 willCreateFiles for KtCreated.kt, got ${String(willCreates)}`,
    );

    await vscode.window.showTextDocument(doc);
    await vscode.commands.executeCommand("undo");
    await until("undo to clear Kotlin starting text", () =>
      doc.getText() === "" ? true : undefined,
    );
    await vscode.commands.executeCommand("redo");
    await until("redo to restore Kotlin starting text", () =>
      normalizeEol(doc.getText()) === expected ? true : undefined,
    );
  });

  it("renames a Java file with exactly one willRenameFiles request", async () => {
    const newUri = await renameThroughWorkspace(
      "src/main/java/com/acme/RenameMe.java",
      "src/main/java/com/acme/Renamed.java",
    );
    await sleep(500);
    const renamed = await vscode.workspace.openTextDocument(newUri);
    assert.ok(
      renamed.getText().includes("public class Renamed"),
      `expected class Renamed, got:\n${renamed.getText()}`,
    );
    const existing = await vscode.workspace.openTextDocument(
      vscode.Uri.joinPath(workspace, "src/main/java/com/acme/Existing.java"),
    );
    assert.ok(
      existing.getText().includes("Renamed r = new Renamed();"),
      `expected Existing.java to reference Renamed, got:\n${existing.getText()}`,
    );
    assert.equal(
      countMethodFor("workspace/willRenameFiles", "RenameMe.java"),
      1,
      `expected exactly 1 willRenameFiles for RenameMe.java\n${logExcerpt("willRenameFiles")}`,
    );
  });

  it("moves a Java file with exactly one willRenameFiles request", async () => {
    const newUri = await renameThroughWorkspace(
      "src/main/java/com/acme/MoveMe.java",
      "src/main/java/com/acme/sub/MoveMe.java",
    );
    await sleep(500);
    const moved = await vscode.workspace.openTextDocument(newUri);
    assert.ok(
      moved.getText().includes("package com.acme.sub;"),
      `expected package com.acme.sub;, got:\n${moved.getText()}`,
    );
    const caller = await vscode.workspace.openTextDocument(
      vscode.Uri.joinPath(workspace, "src/main/java/com/acme/UseMoved.java"),
    );
    assert.ok(
      caller.getText().includes("import com.acme.sub.MoveMe;"),
      `expected UseMoved.java to import com.acme.sub.MoveMe, got:\n${caller.getText()}`,
    );
    assert.equal(
      countMethodFor("workspace/willRenameFiles", "MoveMe.java"),
      1,
      "expected exactly 1 willRenameFiles for MoveMe.java",
    );
  });

  it("renames a Kotlin file with exactly one willRenameFiles request", async () => {
    const newUri = await renameThroughWorkspace(
      "src/main/kotlin/com/acme/KtRenameMe.kt",
      "src/main/kotlin/com/acme/KtRenamed.kt",
    );
    await sleep(500);
    const renamed = await vscode.workspace.openTextDocument(newUri);
    assert.ok(
      renamed.getText().includes("class KtRenamed"),
      `expected class KtRenamed, got:\n${renamed.getText()}`,
    );
    const caller = await vscode.workspace.openTextDocument(
      vscode.Uri.joinPath(workspace, "src/main/kotlin/com/acme/KtUseRename.kt"),
    );
    assert.ok(
      caller.getText().includes("KtRenamed"),
      `expected KtUseRename.kt to reference KtRenamed, got:\n${caller.getText()}`,
    );
    assert.equal(
      countMethodFor("workspace/willRenameFiles", "KtRenameMe.kt"),
      1,
      "expected exactly 1 willRenameFiles for KtRenameMe.kt",
    );
  });

  it("moves a Kotlin file with exactly one willRenameFiles request", async () => {
    const newUri = await renameThroughWorkspace(
      "src/main/kotlin/com/acme/KtMoveMe.kt",
      "src/main/kotlin/com/acme/sub/KtMoveMe.kt",
    );
    await sleep(500);
    const moved = await vscode.workspace.openTextDocument(newUri);
    assert.ok(
      moved.getText().includes("package com.acme.sub"),
      `expected package com.acme.sub, got:\n${moved.getText()}`,
    );
    const caller = await vscode.workspace.openTextDocument(
      vscode.Uri.joinPath(workspace, "src/main/kotlin/com/acme/KtUseMoved.kt"),
    );
    assert.ok(
      caller.getText().includes("import com.acme.sub.KtMoveMe"),
      `expected KtUseMoved.kt to import com.acme.sub.KtMoveMe, got:\n${caller.getText()}`,
    );
    assert.equal(
      countMethodFor("workspace/willRenameFiles", "KtMoveMe.kt"),
      1,
      "expected exactly 1 willRenameFiles for KtMoveMe.kt",
    );
  });

  it("survives repeated creates, renames, and server restarts", async () => {
    const existing = vscode.Uri.joinPath(workspace, "src/main/java/com/acme/Existing.java");
    for (let i = 1; i <= 2; i++) {
      const uri = await createThroughWorkspace(`src/main/java/com/acme/Extra${String(i)}.java`);
      const expected = `package com.acme;\n\npublic class Extra${String(i)} {\n}\n`;
      await until(`Extra${String(i)}.java starting text`, async () => {
        const d = await vscode.workspace.openTextDocument(uri);
        return normalizeEol(d.getText()) === expected ? true : undefined;
      });
      await renameThroughWorkspace(
        `src/main/java/com/acme/Extra${String(i)}.java`,
        `src/main/java/com/acme/ExtraRenamed${String(i)}.java`,
      );
      await vscode.commands.executeCommand("vlie.restartServer");
      await until("restarted server to finish indexing", async () => {
        const locations = await vscode.commands.executeCommand<
          (vscode.Location | vscode.LocationLink)[]
        >("vscode.executeDefinitionProvider", existing, new vscode.Position(4, 10));
        return locations && locations.length > 0 ? true : undefined;
      });
    }
  });
});
