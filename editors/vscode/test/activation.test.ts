// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { beforeEach, describe, expect, it, vi } from "vitest";
import { Features } from "../src/protocol.ts";

const state = vi.hoisted(() => ({
  lookup: vi.fn(),
  warn: vi.fn(),
  error: vi.fn(),
  commands: new Map<string, () => unknown>(),
  protocols: [] as number[],
  clients: [] as { stop: ReturnType<typeof vi.fn>; dispose: ReturnType<typeof vi.fn> }[],
  settings: new Map<string, unknown>(),
}));
vi.mock("vscode", () => {
  const disposable = () => ({ dispose() {} });
  return {
    window: {
      createOutputChannel: () => ({ info() {}, error() {}, dispose() {} }),
      showWarningMessage: state.warn,
      showErrorMessage: state.error,
      showInformationMessage: vi.fn(),
    },
    languages: { createLanguageStatusItem: disposable },
    LanguageStatusSeverity: { Error: 1, Information: 0 },
    workspace: {
      isTrusted: true,
      getConfiguration: () => ({ get: (key: string) => state.settings.get(key) }),
      onDidChangeWorkspaceFolders: disposable,
      onDidGrantWorkspaceTrust: disposable,
      onDidChangeConfiguration: disposable,
      registerTextDocumentContentProvider: disposable,
    },
    env: { isTelemetryEnabled: false, onDidChangeTelemetryEnabled: disposable },
    commands: {
      registerCommand: (key: string, handler: () => unknown) => {
        state.commands.set(key, handler);
        return disposable();
      },
      executeCommand: vi.fn(),
    },
    EventEmitter: class {
      event = () => undefined;
      fire() {}
    },
  };
});
vi.mock("vscode-languageclient/node", () => ({
  CloseAction: { DoNotRestart: 0 },
  ErrorAction: { Continue: 0 },
  ShowMessageRequest: { type: "showMessage" },
  MessageType: { Error: 1 },
  DidChangeConfigurationNotification: { type: "configuration" },
  State: { Starting: 1, Running: 2, Stopped: 3 },
  LanguageClient: class {
    state = 3;
    initializeResult: unknown;
    stop = vi.fn(() => Promise.resolve());
    dispose = vi.fn(() => Promise.resolve());
    private changed: ((event: { newState: number }) => void) | undefined;
    constructor() {
      state.clients.push(this);
    }
    onRequest() {}
    onNotification() {}
    onDidChangeState(callback: (event: { newState: number }) => void) {
      this.changed = callback;
      return { dispose() {} };
    }
    start() {
      const protocol = state.protocols.shift() ?? 2;
      this.initializeResult = {
        serverInfo: { version: "0.9.0" },
        capabilities: { experimental: { vlie: { protocol } } },
      };
      this.state = 2;
      this.changed?.({ newState: 2 });
      return Promise.resolve();
    }
  },
}));
vi.mock("../src/server.ts", () => ({
  locateServer: state.lookup,
  serverEnv: (env: unknown) => env,
}));
const { activate, deactivate } = await import("../src/extension.ts");

function found(source: string, daemon = "none") {
  return {
    source,
    path: `/${source}/vlie`,
    version: "0.9.0",
    protocol: 2,
    daemon,
    features: new Features({ protocol: 2 }),
  };
}
function context() {
  return {
    extension: { packageJSON: { vlieVersion: "0.0.2" } },
    extensionPath: "/extension",
    subscriptions: [],
    workspaceState: { get: () => false },
  } as never;
}
beforeEach(async () => {
  await deactivate();
  state.lookup.mockReset();
  state.warn.mockReset();
  state.error.mockReset();
  state.clients.length = 0;
  state.protocols.length = 0;
  state.commands.clear();
  state.settings.clear();
});

describe("initialize lifecycle", () => {
  it("falls back after incompatible local initialize and warns only once on repeated discovery", async () => {
    state.protocols.push(1, 2, 1, 2);
    state.lookup.mockImplementation((input: { source: string }) =>
      Promise.resolve({ found: found(input.source === "bundled" ? "bundled" : "path"), tried: [] }),
    );
    await activate(context());
    expect(state.lookup).toHaveBeenCalledTimes(2);
    expect(state.clients[0]?.stop).toHaveBeenCalledOnce();
    expect(state.clients[0]?.dispose).toHaveBeenCalledOnce();
    expect(state.warn).toHaveBeenCalledOnce();
    await state.commands.get("vlie.restartServer")?.();
    expect(state.lookup).toHaveBeenCalledTimes(4);
    expect(state.warn).toHaveBeenCalledOnce();
  });
  it("warns once for a skipped candidate across restarts", async () => {
    state.lookup.mockResolvedValue({
      found: found("bundled"),
      tried: [{ source: "path", path: "/old/vlie", reason: "incompatible protocol 1" }],
    });
    await activate(context());
    await state.commands.get("vlie.restartServer")?.();
    expect(state.warn).toHaveBeenCalledOnce();
    expect(state.warn).toHaveBeenCalledWith(expect.stringContaining("/old/vlie"));
  });
  it.each([false, true])(
    "refuses incompatible remote initialize (explicit address: %s)",
    async (explicit) => {
      state.protocols.push(1);
      if (explicit) state.settings.set("daemon.address", "remote:123");
      state.lookup.mockResolvedValue({
        found: found("path", explicit ? "none" : "remote"),
        tried: [],
      });
      await activate(context());
      expect(state.lookup).toHaveBeenCalledOnce();
      expect(state.clients[0]?.stop).toHaveBeenCalledOnce();
      expect(state.error).toHaveBeenCalledOnce();
      expect(state.commands.get("vlie.version")?.()).toBe("Vlie 0.0.2");
    },
  );
});
