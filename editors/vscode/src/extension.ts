// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { homedir } from "node:os";
import * as vscode from "vscode";
import {
  CloseAction,
  DidChangeConfigurationNotification,
  ErrorAction,
  LanguageClient,
  MessageType,
  ShowMessageRequest,
  State,
  type LanguageClientOptions,
  type Location,
  type MessageActionItem,
  type ShowMessageRequestParams,
} from "vscode-languageclient/node";
import { DEBUG_VIEWS, advertisedRequests, debugText, unknownDocumentMessage } from "./debug.ts";
import { closedHandler, missingServerMessage, releaseUrl } from "./messages.ts";
import { protocolUri } from "./library.ts";
import { retireClient } from "./restart.ts";
import { executeCommandMiddleware } from "./references.ts";
import { declareInput, INPUT_REQUEST, inputBox, type InputParams } from "./input.ts";
import { locateServer, serverEnv } from "./server.ts";
import {
  SYNC_STATUS,
  WorkspaceStatusTracker,
  statusFor,
  type ServerState,
  type Status,
} from "./status.ts";
import {
  SYNC_REFUSED,
  adjustSettings,
  answerSyncPrompt,
  isSyncPrompt,
  syncConfirmation,
} from "./trust.ts";
import {
  advertisedSettings,
  compatible,
  daemonAddress,
  Features,
  filterCommands,
  serverDescription,
} from "./protocol.ts";
import type { SourceMode } from "./lookup.ts";

let current: { client: LanguageClient; stateSubscription: vscode.Disposable } | undefined;

/** Starts one language client for Java and Kotlin and registers the extension's commands. */
export async function activate(context: vscode.ExtensionContext): Promise<void> {
  const ownVersion = (context.extension.packageJSON as { vlieVersion: string }).vlieVersion;
  const output = vscode.window.createOutputChannel("Vlie", { log: true });
  output.info(`Vlie ${ownVersion}`);
  const status = vscode.languages.createLanguageStatusItem("vlie.status", [
    { language: "java" },
    { language: "kotlin" },
  ]);
  status.name = "Vlie";
  status.command = { title: "Show Output", command: "vlie.showOutput" };
  const render = (s: Status) => {
    status.text = s.text;
    status.detail = s.detail;
    status.busy = s.busy;
    status.severity =
      s.severity === "error"
        ? vscode.LanguageStatusSeverity.Error
        : vscode.LanguageStatusSeverity.Information;
  };
  const show = (state: ServerState) => render(statusFor(state));
  context.subscriptions.push(output, status);

  const warned = new Set<string>();
  let description = `Vlie ${ownVersion}`;
  let features = new Features(undefined);
  let crashed = false;
  let refreshStatus: (() => void) | undefined;
  let updateStatusFolders: (() => void) | undefined;

  const reportExit = () => {
    crashed = true;
    show("failed");
    void vscode.window
      .showErrorMessage(
        "The Vlie server exited unexpectedly. Its log is in the Vlie output channel.",
        "Restart",
        "Show Output",
      )
      .then((choice) => {
        if (choice === "Restart") {
          void vscode.commands.executeCommand("vlie.restartServer");
        } else if (choice === "Show Output") {
          output.show();
        }
      });
  };

  const EXPLAINED = "vlie.syncExplained";
  const gate = () => ({
    trusted: vscode.workspace.isTrusted,
    syncExplained: context.workspaceState.get<boolean>(EXPLAINED) === true,
    telemetry: vscode.env.isTelemetryEnabled,
  });
  // Shows the first-sync explanation as a modal and records an acceptance (REQ-0921).
  const explainSync = async ({ message, detail } = syncConfirmation()): Promise<boolean> => {
    const choice = await vscode.window.showInformationMessage(
      message,
      { modal: true, ...(detail === undefined ? {} : { detail }) },
      "Sync",
    );
    if (choice !== "Sync") {
      return false;
    }
    await context.workspaceState.update(EXPLAINED, true);
    await current?.client.sendNotification(DidChangeConfigurationNotification.type, {
      settings: null,
    });
    return true;
  };
  let noticeShown = false;
  const syncOffNotice = () => {
    if (!noticeShown) {
      noticeShown = true;
      void vscode.window.showInformationMessage(`${SYNC_REFUSED} Sync is off in Restricted Mode.`);
    }
  };
  // The client's own display of a message request, for every prompt but sync's.
  const askUser = async (params: ShowMessageRequestParams): Promise<MessageActionItem | null> => {
    const show =
      params.type === MessageType.Error
        ? vscode.window.showErrorMessage
        : params.type === MessageType.Warning
          ? vscode.window.showWarningMessage
          : vscode.window.showInformationMessage;
    return (await show(params.message, ...(params.actions ?? []))) ?? null;
  };
  const answerMessageRequest = async (
    params: ShowMessageRequestParams,
  ): Promise<MessageActionItem | null> => {
    if (!isSyncPrompt(params)) {
      return askUser(params);
    }
    return answerSyncPrompt({ message: params.message, actions: params.actions! }, gate(), {
      refuse: syncOffNotice,
      confirm: explainSync,
      ask: () => askUser(params),
    });
  };
  let started: { path: string; env: string; trusted: boolean } | undefined;
  // The vlie-debug documents: each holds the server's last answer, read-only (REQ-0925).
  const debugTexts = new Map<string, string>();
  const debugChanged = new vscode.EventEmitter<vscode.Uri>();
  const debugDocuments = {
    onDidChange: debugChanged.event,
    provideTextDocumentContent: (uri: vscode.Uri) => debugTexts.get(uri.toString()) ?? "",
    set: (uri: vscode.Uri, text: string) => {
      debugTexts.set(uri.toString(), text);
      debugChanged.fire(uri);
    },
  };

  const start = async (fallback = false): Promise<void> => {
    show("starting");
    const config = vscode.workspace.getConfiguration("vlie");
    const trusted = vscode.workspace.isTrusted;
    const env = serverEnv(process.env, config.get("server.env"));
    const configured = daemonAddress(config.get("daemon.address"));
    if (configured) {
      env.VLIE_DAEMON_ADDRESS = configured;
      env.VLIE_DAEMON_ADDR = configured;
    }
    const address =
      configured ?? daemonAddress(undefined, env.VLIE_DAEMON_ADDRESS, env.VLIE_DAEMON_ADDR);
    features = new Features(undefined);
    const { found, tried } = await locateServer({
      setting: fallback ? undefined : config.get<string>("server.path"),
      extensionPath: context.extensionPath,
      envPath: env.PATH,
      platform: process.platform,
      trusted,
      home: homedir(),
      env,
      root: vscode.workspace.workspaceFolders?.[0]?.uri.fsPath,
      source: fallback ? "bundled" : (config.get<SourceMode>("server.source") ?? "auto"),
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
          void vscode.window.showWarningMessage(message);
        }
      }
    }
    if (!found) {
      show("failed");
      const message = missingServerMessage(tried, ownVersion);
      output.error(message);
      const choice = await vscode.window.showErrorMessage(message, "Open Release Page");
      if (choice) {
        await vscode.env.openExternal(vscode.Uri.parse(releaseUrl(ownVersion)));
      }
      return;
    }

    started = { path: found.path, env: JSON.stringify(config.get("server.env") ?? {}), trusted };
    const remote = Boolean(address || found.daemon === "remote");
    features = remote ? new Features(undefined) : found.features;
    const workspaceStatus = new WorkspaceStatusTracker((uri) => vscode.Uri.parse(uri).fsPath);
    const setFolders = () => {
      workspaceStatus.setFolders(
        vscode.workspace.workspaceFolders?.map(({ uri }) => uri.fsPath) ?? [],
      );
    };
    setFolders();
    const refresh = () => {
      const current = workspaceStatus.current();
      render({ ...current, detail: `${current.detail} — ${description}` });
    };
    const references = executeCommandMiddleware(
      {
        asUri: (value: string) => vscode.Uri.parse(value),
        asPosition: (value) => new vscode.Position(value.line, value.character),
        asLocations: (values) =>
          values.map((value) => created.protocol2CodeConverter.asLocation(value as Location)),
      },
      (uri, position, locations) =>
        vscode.commands.executeCommand("editor.action.showReferences", uri, position, locations),
    );
    const languages = (["java", "kotlin"] as const).filter(
      (language) => config.get<boolean>(`${language}.enabled`) !== false,
    );
    const selector = languages.map((language) => ({ scheme: "file", language }));
    const clientOptions: LanguageClientOptions = {
      initializationOptions: {
        ...(found.features.has("initializationOptions", "telemetry") && !remote
          ? {
              telemetry: vscode.env.isTelemetryEnabled && config.get<boolean>("telemetry") === true,
            }
          : {}),
        ...(!trusted || (!remote && found.features.has("initializationOptions", "trusted"))
          ? { trusted }
          : {}),
      },
      // The languages vlie.java.enabled and vlie.kotlin.enabled leave on, in
      // files and in library classes, so server features work inside those
      // too (REQ-0916, REQ-0919).
      documentSelector: selector,
      outputChannel: output,
      uriConverters: {
        code2Protocol: (uri) => protocolUri(uri.toString()),
        protocol2Code: (value) => vscode.Uri.parse(value),
      },
      errorHandler: {
        error: () => ({ action: ErrorAction.Continue }),
        closed: closedHandler({ doNotRestart: CloseAction.DoNotRestart }, () => {
          // A retired client's late exit is not a crash of the current server.
          if (current?.client === created) {
            reportExit();
          }
        }),
      },
      middleware: {
        handleWorkDoneProgress: (token, params, next) => {
          if (current?.client === created && workspaceStatus.updateProgress(token, params)) {
            refreshStatus?.();
          }
          next(token, params);
        },
        workspace: {
          configuration: async (params, token, next) => {
            const result = await next(params, token);
            return Array.isArray(result)
              ? result.map((value: unknown, i) =>
                  params.items[i]?.section === "vlie"
                    ? advertisedSettings(adjustSettings(value, gate()), features)
                    : value,
                )
              : result;
          },
        },
        executeCommand: async (command, args, next) => {
          if (command.startsWith("vlie.") && !features.has("commands", command)) return undefined;
          if (command === "vlie.sync") {
            if (!vscode.workspace.isTrusted) {
              // Not awaited: the refusal is final whether or not the user answers.
              void vscode.window
                .showWarningMessage(SYNC_REFUSED, "Manage Workspace Trust")
                .then((choice) => {
                  if (choice) {
                    void vscode.commands.executeCommand("workbench.trust.manage");
                  }
                });
              return undefined;
            }
            if (!gate().syncExplained && !(await explainSync())) {
              return undefined;
            }
          }
          return references(command, args, next);
        },
      },
    };
    const created = new LanguageClient(
      "vlie",
      "Vlie",
      {
        command: found.path,
        // No `transport`: TransportKind.stdio would add `--stdio`, and the server takes no flags.
        args: ["lsp"],
        options: { env: found.source === "bundled" ? { ...env, VLIE_BUNDLED_SERVER: "1" } : env },
      },
      clientOptions,
    );
    created.registerFeature({
      fillClientCapabilities: declareInput,
      initialize() {},
      getState: () => ({ kind: "static" }),
      clear() {},
    });
    created.onRequest(
      INPUT_REQUEST,
      async (params: InputParams) => (await vscode.window.showInputBox(inputBox(params))) ?? null,
    );
    created.onRequest(ShowMessageRequest.type, async (params) => {
      const answer = await answerMessageRequest(params);
      if (
        current?.client === created &&
        answer?.title === "Show Log" &&
        params.type === MessageType.Error &&
        params.actions?.length === 2 &&
        params.actions[0]?.title === "Show Log" &&
        params.actions[1]?.title === "Retry"
      ) {
        output.show();
      }
      return answer;
    });
    created.onNotification(SYNC_STATUS, (params: unknown) => {
      if (
        current?.client === created &&
        features.has("notifications", SYNC_STATUS) &&
        workspaceStatus.updateSync(params)
      ) {
        refreshStatus?.();
      }
    });
    const stateSubscription = created.onDidChangeState(({ newState }) => {
      if (current?.client !== created) {
        return;
      }
      if (newState === State.Starting) {
        crashed = false;
        show("starting");
      } else if (newState === State.Running) {
        refreshStatus = refresh;
        updateStatusFolders = setFolders;
        setFolders();
        refresh();
        features = Features.initialize(created.initializeResult);
        const capabilities = created.initializeResult?.capabilities;
        if (!compatible(features.protocol)) features = new Features(undefined);
        filterCommands(created.initializeResult, features);
        if (compatible(features.protocol) && features.has("uriSchemes", "vlie-lib")) {
          selector.push(...languages.map((language) => ({ scheme: "vlie-lib", language })));
        } else if (capabilities?.workspace?.textDocumentContent) {
          delete capabilities.workspace.textDocumentContent;
        }
        description = serverDescription(
          created.initializeResult?.serverInfo?.version ?? found.version,
          found.source,
          found.daemon,
          address,
        );
        refresh();
        const requests = compatible(Features.initialize(created.initializeResult).protocol)
          ? advertisedRequests(created.initializeResult)
          : new Set<string>();
        for (const view of DEBUG_VIEWS) {
          void vscode.commands.executeCommand(
            "setContext",
            view.contextKey,
            requests.has(view.request),
          );
        }
      } else {
        refreshStatus = undefined;
        updateStatusFolders = undefined;
        show(crashed ? "failed" : "stopped");
        for (const view of DEBUG_VIEWS) {
          void vscode.commands.executeCommand("setContext", view.contextKey, false);
        }
      }
    });
    current = { client: created, stateSubscription };
    try {
      await created.start();
      if (current?.client !== created) return;
      features = Features.initialize(created.initializeResult);
      if (!compatible(features.protocol)) {
        current = undefined;
        description = `Vlie ${ownVersion}`;
        try {
          await created.stop();
        } finally {
          try {
            await created.dispose();
          } finally {
            stateSubscription.dispose();
          }
        }
        const message = `Vlie at ${found.path} reported incompatible protocol ${String(features.protocol)}.`;
        output.error(message);
        refreshStatus = undefined;
        updateStatusFolders = undefined;
        if (
          !remote &&
          !fallback &&
          found.source !== "bundled" &&
          config.get("server.source") !== "system"
        ) {
          if (!warned.has(message)) {
            warned.add(message);
            void vscode.window.showWarningMessage(message);
          }
          await start(true);
        } else {
          void vscode.window.showErrorMessage(message);
          show("failed");
        }
      }
    } catch (error) {
      refreshStatus = undefined;
      updateStatusFolders = undefined;
      show("failed");
      output.error(String(error));
    }
  };

  // Retires the current client, whatever its state, and starts a new one: a
  // retired client is never started again, since the library kills a server
  // that ignored `shutdown` after the stop rejects and that exit would close a
  // restarted client's connection too (REQ-0928).
  let replacing: Promise<void> = Promise.resolve();
  const replaceNow = async (): Promise<void> => {
    const retiring = current;
    current = undefined;
    refreshStatus = undefined;
    updateStatusFolders = undefined;
    if (retiring) {
      const { client: old, stateSubscription } = retiring;
      try {
        await retireClient(
          {
            starting: () => old.state === State.Starting,
            start: () => old.start(),
            stop: () => old.stop(),
            dispose: () => old.dispose(),
          },
          (message) => output.error(message),
        );
      } finally {
        stateSubscription.dispose();
      }
    }
    await start();
  };
  // One replacement at a time, so two requests never leave two clients.
  const replaceClient = (): Promise<void> => (replacing = replacing.then(replaceNow, replaceNow));

  context.subscriptions.push(
    vscode.workspace.onDidChangeWorkspaceFolders(() => {
      updateStatusFolders?.();
      refreshStatus?.();
    }),
    // The process restart; the server's own `vlie.restart` only reindexes.
    vscode.commands.registerCommand("vlie.restartServer", replaceClient),
    vscode.commands.registerCommand("vlie.showOutput", () => output.show()),
    vscode.commands.registerCommand("vlie.version", () => {
      const message = description;
      void vscode.window.showInformationMessage(message);
      return message;
    }),
    vscode.workspace.registerTextDocumentContentProvider("vlie-debug", debugDocuments),
    ...DEBUG_VIEWS.map((view) =>
      vscode.commands.registerCommand(view.command, async () => {
        const active = vscode.window.activeTextEditor?.document;
        if (
          !current?.client.isRunning() ||
          !features.has("requests", view.request) ||
          (view.document && !active)
        ) {
          return;
        }
        const answer: unknown = await current.client.sendRequest(
          view.request,
          view.document ? { textDocument: { uri: active!.uri.toString() } } : null,
        );
        if (answer === null && view.document) {
          // No view: an empty one would read as an empty tree (REQ-0933).
          void vscode.window.showInformationMessage(
            unknownDocumentMessage(active!.uri.path.split("/").pop() ?? active!.uri.toString()),
          );
          return;
        }
        const name = view.document ? `${active!.uri.path.split("/").pop()}.txt` : "metrics.json";
        const uri = vscode.Uri.from({
          scheme: "vlie-debug",
          path: `/${view.request.slice(5)}/${name}`,
        });
        debugDocuments.set(uri, debugText(view.request, answer));
        await vscode.window.showTextDocument(uri, { preview: false });
      }),
    ),
    vscode.commands.registerCommand("vlie.openSettings", () =>
      vscode.commands.executeCommand("workbench.action.openSettings", "vlie."),
    ),
  );

  context.subscriptions.push(
    // Trust lets the server accept syncs via initializationOptions.trusted, read
    // the real vlie.sync, and use the workspace's own server path and
    // environment, which need a new process when the server started untrusted or
    // those settings changed.
    vscode.workspace.onDidGrantWorkspaceTrust(async () => {
      const config = vscode.workspace.getConfiguration("vlie");
      const now = {
        path: config.get<string>("server.path") ?? "",
        env: JSON.stringify(config.get("server.env") ?? {}),
      };
      if (
        !current ||
        (started &&
          (!started.trusted ||
            now.env !== started.env ||
            (now.path !== "" && now.path !== started.path)))
      ) {
        await replaceClient();
      } else {
        await current?.client.sendNotification(DidChangeConfigurationNotification.type, {
          settings: null,
        });
      }
    }),
    // The client reads its selector once, so a language toggle builds a new one (REQ-0919).
    vscode.workspace.onDidChangeConfiguration(async (event) => {
      if (
        event.affectsConfiguration("vlie.java.enabled") ||
        event.affectsConfiguration("vlie.kotlin.enabled")
      ) {
        await replaceClient();
      }
    }),
    vscode.env.onDidChangeTelemetryEnabled(() =>
      current?.client.sendNotification(DidChangeConfigurationNotification.type, { settings: null }),
    ),
  );

  await start();
}

/** Stops the server when the window closes. */
export async function deactivate(): Promise<void> {
  const retiring = current;
  current = undefined;
  try {
    await retiring?.client.stop();
  } finally {
    retiring?.stateSubscription.dispose();
  }
}
