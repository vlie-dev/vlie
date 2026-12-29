// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { isAbsolute, join } from "node:path";
import { realpath } from "node:fs/promises";
import { homedir } from "node:os";
import {
  advertisedSettings,
  compatible,
  daemonAddress,
  Features,
  filterCommands,
  serverDescription,
} from "./protocol.ts";
import type { SourceMode } from "./lookup.ts";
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
import { type Libc, locateServer, missingServerMessage, serverEnv } from "./server.ts";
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

/** Resolve only absolute, user-supplied roots; invalid entries grant no trust. */
export async function trustedWorkspaceRoots(
  roots: readonly string[],
  configured: unknown,
): Promise<boolean> {
  if (!roots.length || !Array.isArray(configured)) return false;
  const canonicalize = async (path: unknown): Promise<string | undefined> => {
    if (typeof path !== "string" || !isAbsolute(path)) return undefined;
    try {
      return await realpath(path);
    } catch {
      return undefined;
    }
  };
  const allowed = new Set(await Promise.all(configured.map(canonicalize)));
  allowed.delete(undefined);
  const actual = await Promise.all(roots.map(canonicalize));
  return actual.every((root) => root !== undefined && allowed.has(root));
}

export async function activate(context: ExtensionContext): Promise<void> {
  await startClient(context, false, new Set());
}

async function startClient(
  context: ExtensionContext,
  fallback: boolean,
  warned: Set<string>,
): Promise<void> {
  const config = workspace.getConfiguration("vlie");
  if (!config.get<boolean>("enable", true)) {
    return;
  }
  // A project's own settings file can't redirect the server to another binary.
  const setting = fallback ? undefined : config.inspect<string>("server.path")?.globalValue;
  const environment = config.inspect<Record<string, string>>("server.env")?.globalValue;
  const env = serverEnv(process.env, environment);
  const configured = daemonAddress(config.inspect<unknown>("daemon.address")?.globalValue);
  if (configured) {
    env["VLIE_DAEMON_ADDRESS"] = configured;
    env["VLIE_DAEMON_ADDR"] = configured;
  }
  const address =
    configured ?? daemonAddress(undefined, env["VLIE_DAEMON_ADDRESS"], env["VLIE_DAEMON_ADDR"]);
  const roots = workspace.folderPaths ?? [];
  const trusted = await trustedWorkspaceRoots(
    roots,
    config.inspect<unknown>("server.trustedRoots")?.globalValue,
  );
  const source = config.inspect<SourceMode>("server.source")?.globalValue ?? "auto";
  const { found, tried } = await locateServer({
    setting,
    version: VERSION,
    download: config.get<boolean>("server.download", true),
    storage: context.storagePath,
    bundle: join(context.extensionPath, "server"),
    platform: platform(),
    arch: arch(),
    libc: libc(),
    envPath: env["PATH"],
    env,
    home: homedir(),
    root: roots[0],
    trusted,
    source: fallback ? "bundled" : source,
    remote: address,
  });
  for (const skipped of tried) {
    if (
      skipped.reason.startsWith("incompatible") ||
      skipped.reason === "has no sibling engine" ||
      skipped.reason === "invalid version inspection"
    ) {
      const message = `Skipped Vlie at ${skipped.path}: ${skipped.reason}.`;
      if (!warned.has(message)) {
        warned.add(message);
        void window.showWarningMessage(message);
      }
    }
  }
  if (!found) {
    void window.showErrorMessage(missingServerMessage(tried, VERSION));
    return;
  }
  const output = window.createOutputChannel("vlie");
  const subscriptions: Disposable[] = [output];

  const remote = Boolean(address || found.daemon === "remote");
  let features = remote ? new Features(undefined) : found.features;
  let description = serverDescription(found.version, found.source, found.daemon, address);
  const serverOptions: ServerOptions = {
    command: found.path,
    args: ["lsp"],
    options: { env: found.source === "release" ? { ...env, VLIE_BUNDLED_SERVER: "1" } : env },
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
    initializationOptions:
      !remote && features.has("initializationOptions", "telemetry")
        ? initializationOptions(config.get("telemetry"))
        : {},
    middleware: {
      provideDocumentSemanticTokens: (document, token, next) => highlight(next(document, token)),
      provideDocumentSemanticTokensEdits: (document, previous, token, next) =>
        highlight(next(document, previous, token)),
      provideDocumentRangeSemanticTokens: (document, range, token, next) =>
        highlight(next(document, range, token)),
      workspace: {
        configuration: (params) =>
          params.items.map((item) =>
            item.section === "vlie"
              ? advertisedSettings(readSection(item.scopeUri), features)
              : null,
          ),
      },
      executeCommand: async (command, args, next) => {
        if (command.startsWith("vlie.") && !features.has("commands", command)) return undefined;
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
  let inputRequest: Disposable | undefined;
  client.registerFeature({
    fillClientCapabilities(capabilities: { experimental?: unknown }) {
      // coc.nvim already declares its window capabilities.
      capabilities.experimental = {
        ...(capabilities.experimental as object | undefined),
        vlieInputRequest: true,
      };
    },
    initialize() {
      features = Features.initialize(client.initializeResult);
      filterCommands(client.initializeResult, features);
      description = serverDescription(
        client.initializeResult?.serverInfo?.version ?? found.version,
        found.source,
        found.daemon,
        address,
      );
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
      inputRequest = client.onRequest(
        "vlie/inputRequest",
        async (params: { title: string; label: string; default?: string }) => {
          // coc.nvim answers an empty string for a dismissed input.
          const answer = await window.requestInput(
            `${params.title}: ${params.label}`,
            params.default,
          );
          return answer || null;
        },
      );
    },
    dispose() {
      messageRequest?.dispose();
      messageRequest = undefined;
      inputRequest?.dispose();
      inputRequest = undefined;
    },
  });

  // coc.nvim's `restart` starts again without stopping the old connection.
  const restart = async (): Promise<void> => {
    await client.stop();
    const running = client.start();
    subscriptions.push(running);
    context.subscriptions.push(running);
  };

  subscriptions.push(
    services.registLanguageClient(client),
    commands.registerCommand("vlie.restartServer", () => {
      void restart().catch((error: unknown) => {
        void window.showErrorMessage(String(error));
      });
    }),
    commands.registerCommand("vlie.showOutput", () => output.show()),
    commands.registerCommand("vlie.info", () => {
      void window.showInformationMessage(description);
    }),
    workspace.onDidChangeConfiguration((event) => {
      if (client.started && event.affectsConfiguration("vlie")) {
        client.sendNotification("workspace/didChangeConfiguration", {
          settings: { vlie: advertisedSettings(readSection(), features) },
        });
      }
    }),
  );

  context.subscriptions.push(...subscriptions);

  void client
    .onReady()
    .then(async () => {
      if (!compatible(features.protocol)) {
        await client.stop();
        const message = `Vlie at ${found.path} reported incompatible protocol ${String(features.protocol)}.`;
        if (!remote && !fallback && found.source !== "release" && source === "auto") {
          if (!warned.has(message)) {
            warned.add(message);
            void window.showWarningMessage(message);
          }
          for (const subscription of subscriptions) {
            subscription.dispose();
            const index = context.subscriptions.indexOf(subscription);
            if (index >= 0) context.subscriptions.splice(index, 1);
          }
          await startClient(context, true, warned);
        } else {
          void window.showErrorMessage(message);
        }
      }
    })
    .catch((error: unknown) => {
      void window.showErrorMessage(String(error));
    });
}
