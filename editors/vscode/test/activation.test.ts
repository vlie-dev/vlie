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
  clients: [] as {
    serverOptions: { command: string; args: string[]; options?: { env?: NodeJS.ProcessEnv } };
    stop: ReturnType<typeof vi.fn>;
    dispose: ReturnType<typeof vi.fn>;
    disposeStateSubscription: ReturnType<typeof vi.fn>;
  }[],
  settings: new Map<string, unknown>(),
  features: [] as { fillClientCapabilities(capabilities: object): void }[],
  requests: new Map<unknown, (params: unknown) => unknown>(),
  inputBox: vi.fn(),
}));
vi.mock("vscode", () => {
  const disposable = () => ({ dispose() {} });
  return {
    window: {
      createOutputChannel: () => ({ info() {}, error() {}, dispose() {} }),
      showWarningMessage: state.warn,
      showErrorMessage: state.error,
      showInformationMessage: vi.fn(),
      showInputBox: state.inputBox,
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
    serverOptions: { command: string; args: string[]; options?: { env?: NodeJS.ProcessEnv } };
    private changed: ((event: { newState: number }) => void) | undefined;
    disposeStateSubscription = vi.fn(() => {
      this.changed = undefined;
    });
    constructor(
      _id: string,
      _name: string,
      serverOptions: { command: string; args: string[]; options?: { env?: NodeJS.ProcessEnv } },
    ) {
      this.serverOptions = serverOptions;
      state.clients.push(this);
    }
    registerFeature(feature: { fillClientCapabilities(capabilities: object): void }) {
      state.features.push(feature);
    }
    onRequest(method: unknown, handler: (params: unknown) => unknown) {
      state.requests.set(method, handler);
    }
    onNotification() {}
    onDidChangeState(callback: (event: { newState: number }) => void) {
      this.changed = callback;
      return { dispose: this.disposeStateSubscription };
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
  serverEnv: (env: NodeJS.ProcessEnv) => ({ ...env }),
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
function context(subscriptions: { dispose(): void }[] = []) {
  return {
    extension: { packageJSON: { vlieVersion: "0.0.2" } },
    extensionPath: "/extension",
    subscriptions,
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
  state.features.length = 0;
  state.requests.clear();
  state.inputBox.mockReset();
});

describe("initialize lifecycle", () => {
  it("disposes retired clients' state subscriptions on restart (REQ-0928)", async () => {
    state.lookup.mockResolvedValue({ found: found("bundled"), tried: [] });
    const subscriptions: { dispose(): void }[] = [];
    await activate(context(subscriptions));
    const initialSubscriptions = [...subscriptions];
    await state.commands.get("vlie.restartServer")?.();
    await state.commands.get("vlie.restartServer")?.();

    expect(subscriptions).toEqual(initialSubscriptions);

    expect(state.clients).toHaveLength(3);
    expect(state.clients[0]?.dispose).toHaveBeenCalledOnce();
    expect(state.clients[1]?.dispose).toHaveBeenCalledOnce();
    expect(state.clients[0]?.disposeStateSubscription).toHaveBeenCalledOnce();
    expect(state.clients[1]?.disposeStateSubscription).toHaveBeenCalledOnce();
    expect(state.clients[2]?.disposeStateSubscription).not.toHaveBeenCalled();
  });
  it("releases the state subscription when client retirement fails", async () => {
    state.lookup.mockResolvedValue({ found: found("bundled"), tried: [] });
    await activate(context());
    state.clients[0]?.stop.mockRejectedValueOnce(new Error("shutdown timed out"));
    state.clients[0]?.dispose.mockRejectedValueOnce(new Error("dispose failed"));
    await state.commands.get("vlie.restartServer")?.();
    expect(state.clients).toHaveLength(2);
    expect(state.clients[0]?.disposeStateSubscription).toHaveBeenCalledOnce();
    expect(state.clients[1]?.disposeStateSubscription).not.toHaveBeenCalled();
  });
  it("falls back after incompatible local initialize and warns only once on repeated discovery", async () => {
    state.protocols.push(1, 2, 1, 2);
    state.lookup.mockImplementation((input: { source: string }) =>
      Promise.resolve({ found: found(input.source === "bundled" ? "bundled" : "path"), tried: [] }),
    );
    await activate(context());
    expect(state.lookup).toHaveBeenCalledTimes(2);
    expect(state.clients[0]?.serverOptions.options?.env?.VLIE_BUNDLED_SERVER).toBeUndefined();
    expect(state.clients[1]?.serverOptions.options?.env?.VLIE_BUNDLED_SERVER).toBe("1");
    expect(state.clients[0]?.stop).toHaveBeenCalledOnce();
    expect(state.clients[0]?.dispose).toHaveBeenCalledOnce();
    expect(state.clients[0]?.disposeStateSubscription).toHaveBeenCalledOnce();
    expect(state.clients[1]?.disposeStateSubscription).not.toHaveBeenCalled();
    expect(state.warn).toHaveBeenCalledOnce();
    await state.commands.get("vlie.restartServer")?.();
    expect(state.lookup).toHaveBeenCalledTimes(4);
    expect(state.clients[1]?.disposeStateSubscription).toHaveBeenCalledOnce();
    expect(state.clients[2]?.disposeStateSubscription).toHaveBeenCalledOnce();
    expect(state.clients[3]?.disposeStateSubscription).not.toHaveBeenCalled();
    expect(state.warn).toHaveBeenCalledOnce();
  });
  it("disposes the state subscription even if deactivation cannot stop the client", async () => {
    state.lookup.mockResolvedValue({ found: found("bundled"), tried: [] });
    await activate(context());
    const failed = new Error("shutdown failed");
    state.clients[0]?.stop.mockRejectedValueOnce(failed);
    await expect(deactivate()).rejects.toThrow(failed);
    expect(state.clients[0]?.disposeStateSubscription).toHaveBeenCalledOnce();
  });
  it("declares vlie/inputRequest and answers or dismisses it", async () => {
    state.lookup.mockResolvedValue({ found: found("bundled"), tried: [] });
    await activate(context());
    const capabilities: { experimental?: unknown } = {};
    state.features.forEach((feature) => feature.fillClientCapabilities(capabilities));
    expect(capabilities.experimental).toEqual({ vlieInputRequest: true });
    const ask = state.requests.get("vlie/inputRequest");
    const params = { title: "Change", key: "name", label: "New name", default: "Old" };
    state.inputBox.mockResolvedValueOnce("New").mockResolvedValueOnce(undefined);
    expect(await ask?.(params)).toBe("New");
    expect(state.inputBox).toHaveBeenLastCalledWith(
      expect.objectContaining({ prompt: "New name", value: "Old" }),
    );
    expect(await ask?.(params)).toBeNull();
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
  it("lets vlie.daemon.address override VLIE_DAEMON_ADDRESS and leaves empty settings to the environment", async () => {
    const previousAddress = process.env.VLIE_DAEMON_ADDRESS;
    const previousAddr = process.env.VLIE_DAEMON_ADDR;
    try {
      process.env.VLIE_DAEMON_ADDRESS = "tcp://env:7450";
      delete process.env.VLIE_DAEMON_ADDR;
      state.settings.set("daemon.address", "tcp://editor:7451");
      state.lookup.mockResolvedValue({ found: found("path", "none"), tried: [] });
      await activate(context());
      const overridden = state.clients[0]?.serverOptions.options?.env;
      expect(overridden?.VLIE_DAEMON_ADDRESS).toBe("tcp://editor:7451");
      expect(overridden?.VLIE_DAEMON_ADDR).toBe("tcp://editor:7451");
      expect(state.lookup).toHaveBeenLastCalledWith(
        expect.objectContaining({ remote: "tcp://editor:7451" }),
      );

      await deactivate();
      state.clients.length = 0;
      state.settings.set("daemon.address", "");
      await activate(context());
      const inherited = state.clients[0]?.serverOptions.options?.env;
      expect(inherited?.VLIE_DAEMON_ADDRESS).toBe("tcp://env:7450");
      expect(inherited?.VLIE_DAEMON_ADDR).toBeUndefined();
      expect(state.lookup).toHaveBeenLastCalledWith(
        expect.objectContaining({ remote: "tcp://env:7450" }),
      );

      await deactivate();
      state.clients.length = 0;
      delete process.env.VLIE_DAEMON_ADDRESS;
      process.env.VLIE_DAEMON_ADDR = "tcp://alias:7452";
      state.settings.set("daemon.address", "  ");
      await activate(context());
      const alias = state.clients[0]?.serverOptions.options?.env;
      expect(alias?.VLIE_DAEMON_ADDRESS).toBeUndefined();
      expect(alias?.VLIE_DAEMON_ADDR).toBe("tcp://alias:7452");
      expect(state.lookup).toHaveBeenLastCalledWith(
        expect.objectContaining({ remote: "tcp://alias:7452" }),
      );
    } finally {
      if (previousAddress === undefined) delete process.env.VLIE_DAEMON_ADDRESS;
      else process.env.VLIE_DAEMON_ADDRESS = previousAddress;
      if (previousAddr === undefined) delete process.env.VLIE_DAEMON_ADDR;
      else process.env.VLIE_DAEMON_ADDR = previousAddr;
    }
  });
});
