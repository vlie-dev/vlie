// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import * as vscode from "vscode";

async function until<T>(
  description: string,
  probe: () => T | undefined | Promise<T | undefined>,
): Promise<T> {
  const deadline = Date.now() + 180_000;
  do {
    const result = await probe();
    if (result !== undefined) return result;
    await new Promise((resolve) => setTimeout(resolve, 250));
  } while (Date.now() < deadline);
  throw new Error("Timed out waiting for " + description);
}

/** Runs inside the installed extension's own VS Code window. */
async function run(): Promise<void> {
  const root = vscode.workspace.workspaceFolders![0]!.uri;
  const extension = vscode.extensions.getExtension("vlie.vlie");
  assert.ok(extension, "the packaged extension must be installed");
  assert.ok(
    extension.extensionPath.startsWith(process.env.VLIE_E2E_EXTENSIONS!),
    extension.extensionPath,
  );
  await until("workspace trust acceptance", () => (vscode.workspace.isTrusted ? true : undefined));
  const uri = vscode.Uri.joinPath(root, "src/main/java/example/App.java");
  const document = await vscode.workspace.openTextDocument(uri);
  await vscode.window.showTextDocument(document);
  await extension.activate();
  const model = vscode.Uri.joinPath(root, ".vlie/project.json");
  assert.ok(!existsSync(model.fsPath), "fixture must start without a synced model");
  await vscode.commands.executeCommand("vlie.sync");
  await until("sync model", () => (existsSync(model.fsPath) ? true : undefined));
  await until("sync progress to end successfully", () => {
    const logs = join(process.env.VLIE_E2E_USER!, "logs");
    if (!existsSync(logs)) return undefined;
    for (const file of readdirSync(logs, { recursive: true, encoding: "utf8" })) {
      if (!file.endsWith(".log")) continue;
      const text = readFileSync(join(logs, file), "utf8");
      if (text.includes("Syncing ") && /"message"\s*:\s*"Synced"/.test(text)) return true;
    }
    return undefined;
  });
  const position = new vscode.Position(8, 24);
  await until("dependency definition", async () => {
    const locations = await vscode.commands.executeCommand<
      (vscode.Location | vscode.LocationLink)[]
    >("vscode.executeDefinitionProvider", uri, position);
    return locations?.find((location) => {
      const target = "targetUri" in location ? location.targetUri : location.uri;
      return target.scheme === "vlie-lib" && target.path.endsWith("/StringUtils.java");
    });
  });
  await until("dependency hover", async () => {
    const hovers = await vscode.commands.executeCommand<vscode.Hover[]>(
      "vscode.executeHoverProvider",
      uri,
      position,
    );
    return hovers?.find((hover) =>
      hover.contents.some((content) =>
        (typeof content === "string" ? content : content.value).includes("StringUtils"),
      ),
    );
  });
  try {
    await until("exactly the deliberate diagnostic J08001", () => {
      const diagnostics = vscode.languages.getDiagnostics(uri);
      const diagnostic = diagnostics[0];
      const code = typeof diagnostic?.code === "object" ? diagnostic.code.value : diagnostic?.code;
      return diagnostics.length === 1 &&
        code === "J08001" &&
        diagnostic?.range.start.line === 9 &&
        diagnostic.severity === vscode.DiagnosticSeverity.Error
        ? true
        : undefined;
    });
  } catch (error) {
    console.error("Observed diagnostics", vscode.languages.getDiagnostics(uri));
    throw error;
  }
  console.log("Installed Vlie: dependency navigation and the deliberate diagnostic arrived");
}

/** Normal extension activation allows real modal dialogs in VS Code. */
export async function activate(): Promise<void> {
  const result = process.env.VLIE_E2E_RESULT!;
  try {
    await run();
    writeFileSync(result, "passed");
  } catch (error) {
    const message = error instanceof Error ? (error.stack ?? error.message) : String(error);
    console.error(message);
    writeFileSync(result, message);
  } finally {
    await vscode.commands.executeCommand("workbench.action.quit");
  }
}
