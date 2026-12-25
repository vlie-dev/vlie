#!/usr/bin/env node
// A stand-in for `vlie` in the integration tests. `version` prints the version
// line; `lsp` serves an empty language server and appends one JSON line per
// event to the file VLIE_STUB_LOG names.
const { appendFileSync, existsSync, readFileSync } = require("node:fs");
const { vlieVersion } = require("../../package.json");

const features = {
  protocol: 2,
  requests: ["vlie/syntaxTree", "vlie/itemTree", "vlie/metrics"],
  notifications: ["vlie/syncStatus"],
  commands: [
    "vlie.sync",
    "vlie.restart",
    "vlie.showReferences",
    "vlie.openBuildFile",
    "vlie.explainActionKind",
    "vlie.applyCodeAction",
  ],
  settings: Object.keys(require("../../schema/settings.schema.json").properties),
  initializationOptions: ["trusted", "telemetry"],
  uriSchemes: ["vlie-lib"],
};
if (process.argv[2] === "version") {
  const output =
    process.argv[3] === "--json"
      ? JSON.stringify({
          name: "vlie",
          version: vlieVersion,
          build_id: "fixture-build",
          editor_protocol: 2,
          editor_features: features,
          daemon_state: "none",
        })
      : `vlie ${vlieVersion}`;
  process.stdout.write(output + "\n");
  process.exit(0);
}

const log = (event) =>
  appendFileSync(process.env.VLIE_STUB_LOG, JSON.stringify({ pid: process.pid, ...event }) + "\n");
const { createConnection, ProposedFeatures, ResponseError } = require("vscode-languageserver/node");
const connection = createConnection(ProposedFeatures.all, process.stdin, process.stdout);

log({ event: "start", args: process.argv.slice(2), jobs: process.env.VLIE_JOBS ?? null });
process.stderr.write("stub-vlie: started before initialize\n");
process.stderr.write("stub-vlie: failure before initialize\n");
connection.onInitialize((params) => {
  log({
    event: "initialize",
    textDocumentContent: params.capabilities.workspace?.textDocumentContent !== undefined,
    trusted: params.initializationOptions?.trusted ?? null,
  });
  return {
    capabilities: {
      textDocumentSync: 1,
      definitionProvider: true,
      documentOnTypeFormattingProvider: {
        firstTriggerCharacter: "\n",
        moreTriggerCharacter: ["}"],
      },
      workspace: { textDocumentContent: { schemes: ["vlie-lib"] } },
      experimental: { vlie: features },
      executeCommandProvider: {
        commands: [
          "vlie.sync",
          "vlie.restart",
          "vlie.showReferences",
          "vlie.openBuildFile",
          "vlie.explainActionKind",
          "vlie.applyCodeAction",
        ],
      },
    },
    serverInfo: { name: "vlie", version: vlieVersion },
  };
});
// While the file `<log>.hang-shutdown` exists, `shutdown` never answers, as a
// server that cannot finish shutting down; the client times out and kills it.
connection.onShutdown(() => {
  log({ event: "shutdown" });
  if (existsSync(`${process.env.VLIE_STUB_LOG}.hang-shutdown`)) {
    return new Promise(() => {});
  }
  return undefined;
});
connection.onInitialized(async () => {
  const [vlie] = await connection.workspace.getConfiguration([{ section: "vlie" }]);
  // A routine warning, as the server sends it: typed, once, never on stderr.
  connection.console.warn("stub-vlie: routine warning");
  log({ event: "config", sync: vlie?.sync ?? null, telemetry: vlie?.telemetry ?? null });
});
connection.onDidOpenTextDocument(async ({ textDocument }) => {
  log({ event: "open", uri: textDocument.uri });
  if (
    textDocument.uri.endsWith("SyncFailed.java") ||
    textDocument.uri.endsWith("SyncRecovered.java")
  ) {
    await connection.sendNotification("vlie/syncStatus", {
      folderUri: textDocument.uri.slice(0, textDocument.uri.lastIndexOf("/")),
      status: textDocument.uri.endsWith("SyncFailed.java") ? "failed" : "succeeded",
    });
  }
  if (textDocument.uri.endsWith("build.gradle.kts")) {
    const answer = await connection.window.showInformationMessage(
      "build.gradle.kts changed. Sync the project model?",
      { title: "Sync" },
      { title: "Not now" },
    );
    log({ event: "answer", answer: answer?.title ?? null });
  }
  // Crash once: a restart opens Crash.java again, and a second crash would
  // leave the later tests with no server.
  if (
    textDocument.uri.endsWith("Crash.java") &&
    !readFileSync(process.env.VLIE_STUB_LOG, "utf8").includes('"crash"')
  ) {
    log({ event: "crash" });
    process.exit(1);
  }
});
connection.onExecuteCommand(({ command }) => {
  log({ event: "execute", command });
  return null;
});
const LIBRARY = "vlie-lib:///jdk/java/util/List.java";
connection.onDefinition(() => ({
  uri: LIBRARY,
  range: { start: { line: 1, character: 17 }, end: { line: 1, character: 21 } },
}));
connection.onRequest("workspace/textDocumentContent", ({ uri }) => {
  log({ event: "content", uri });
  // As the server does, accept only the form SPC-0880 states.
  if (!uri.startsWith("vlie-lib:///")) {
    throw new ResponseError(-32602, `${uri} is not a vlie-lib URI`);
  }
  return { text: "package java.util;\npublic interface List {}\n" };
});
connection.onRequest("vlie/syntaxTree", ({ textDocument }) =>
  textDocument.uri.endsWith("Unknown.java") ? null : `SOURCE_FILE ${textDocument.uri}\n  CLASS\n`,
);
connection.onRequest("vlie/itemTree", () => "ITEMS\n");
connection.onRequest("vlie/metrics", () => ({ availability: "FullSemantic", files: 3 }));
// Indents the line after Enter by four spaces, as the server's on-type edit does.
connection.onDocumentOnTypeFormatting(({ ch, position }) =>
  ch === "\n" ? [{ range: { start: position, end: position }, newText: "    " }] : [],
);
connection.listen();
