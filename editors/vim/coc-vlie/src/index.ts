// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { join } from "node:path";
import {
  commands,
  type Disposable,
  type ExtensionContext,
  LanguageClient,
  type LanguageClientOptions,
  type MessageItem,
  services,
  type ServerOptions,
  window,
  workspace,
} from "coc.nvim";
import { arch, platform } from "node:os";
import manifest from "../package.json" with { type: "json" };
import { parseShowReferences, syncArguments } from "./commands.ts";
import { highlighter, LABEL_LINK } from "./highlights.ts";
import {
  type Libc,
  locateServer,
  missingServerMessage,
  serverEnv,
  versionWarning,
} from "./server.ts";
import { initializationOptions, serverSection } from "./settings.ts";

const VERSION = manifest.version;

function libc(): Libc | undefined {
  if (process.platform !== "linux") {
    return undefined;
  }
  const report = process.report?.getReport() as { header?: { glibcVersionRuntime?: string } };
  return report?.header?.glibcVersionRuntime ? "glibc" : "musl";
}

function readSection(resource?: string): Record<string, unknown> {
  const config = workspace.getConfiguration("vlie", resource);
  return serverSection((key) => {
    const name = key.slice("vlie.".length);
    return { value: config.get(name), globalValue: config.inspect(name)?.globalValue };
  });
}

export async function activate(context: ExtensionContext): Promise<void> {
  const config = workspace.getConfiguration("vlie");
  if (!config.get<boolean>("enable", true)) {
    return;
  }
  // A project's own settings file can't redirect the server to another binary.
  const setting = config.inspect<string>("server.path")?.globalValue;
  const environment = config.inspect<Record<string, string>>("server.env")?.globalValue;
  const { found, tried } = await locateServer({
    setting,
    version: VERSION,
    download: config.get<boolean>("server.download", true),
    storage: context.storagePath,
    bundle: join(context.extensionPath, "server"),
    platform: platform(),
    arch: arch(),
    libc: libc(),
    envPath: process.env["PATH"],
  });
  if (!found) {
    void window.showErrorMessage(missingServerMessage(tried, VERSION));
    return;
  }
  const output = window.createOutputChannel("vlie");
  context.subscriptions.push(output);

  const serverOptions: ServerOptions = {
    command: found.path,
    args: ["lsp"],
    options: { env: serverEnv(process.env, environment) },
  };
  const run = (command: string): void => void workspace.nvim.command(command, true);
  run(LABEL_LINK);
  const highlight = highlighter(run);
  const clientOptions: LanguageClientOptions = {
    documentSelector: [
      { language: "java" },
      { language: "kotlin" },
      { scheme: "file", pattern: "**/*.kts" },
    ],
    outputChannel: output,
    initializationOptions: initializationOptions(config.get("telemetry")),
    middleware: {
      provideDocumentSemanticTokens: (document, token, next) => highlight(next(document, token)),
      provideDocumentSemanticTokensEdits: (document, previous, token, next) =>
        highlight(next(document, previous, token)),
      provideDocumentRangeSemanticTokens: (document, range, token, next) =>
        highlight(next(document, range, token)),
      workspace: {
        configuration: (params) =>
          params.items.map((item) => (item.section === "vlie" ? readSection(item.scopeUri) : null)),
      },
      executeCommand: async (command, args, next) => {
        if (command === "vlie.showReferences") {
          const references = parseShowReferences(args);
          if (references) {
            await commands.executeCommand(
              "editor.action.showReferences",
              references.uri,
              references.position,
              references.locations,
            );
          }
          return undefined;
        }
        if (command === "vlie.sync") {
          const document = await workspace.document;
          return (await next(command, syncArguments(args, document?.uri))) as unknown;
        }
        return (await next(command, args)) as unknown;
      },
    },
  };
  const client = new LanguageClient("vlie", "Vlie", serverOptions, clientOptions);

  let messageRequest: Disposable | undefined;
  client.registerFeature({
    fillClientCapabilities() {
      // coc.nvim already declares its window capabilities.
    },
    initialize() {
      // coc.nvim only accepts request handlers once the connection is running.
      messageRequest = client.onRequest(
        "window/showMessageRequest",
        async (params: { type: number; message: string; actions?: MessageItem[] }) => {
          const actions = params.actions ?? [];
          const show =
            params.type === 1
              ? window.showErrorMessage
              : params.type === 2
                ? window.showWarningMessage
                : window.showInformationMessage;
          const answer = await show(params.message, ...actions);
          if (
            params.type === 1 &&
            actions.length === 2 &&
            actions[0]?.title === "Show Log" &&
            actions[1]?.title === "Retry" &&
            answer?.title === "Show Log"
          ) {
            output.show();
          }
          return answer ?? null;
        },
      );
    },
    dispose() {
      messageRequest?.dispose();
      messageRequest = undefined;
    },
  });

  // coc.nvim's `restart` starts again without stopping the old connection.
  const restart = async (): Promise<void> => {
    await client.stop();
    context.subscriptions.push(client.start());
  };

  context.subscriptions.push(
    services.registLanguageClient(client),
    commands.registerCommand("vlie.restartServer", () => void restart()),
    commands.registerCommand("vlie.showOutput", () => output.show()),
    workspace.onDidChangeConfiguration((event) => {
      if (client.started && event.affectsConfiguration("vlie")) {
        client.sendNotification("workspace/didChangeConfiguration", {
          settings: { vlie: readSection() },
        });
      }
    }),
  );

  // `onReady` settles once per activation, so the warning shows once: a
  // restart of the same server doesn't repeat it.
  void client.onReady().then(() => {
    const reported = client.initializeResult?.serverInfo?.version;
    const warning = versionWarning(found, reported, VERSION);
    if (warning) {
      void window.showWarningMessage(warning);
    }
  });
}
