// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { readFileSync, mkdtempSync, mkdirSync, symlinkSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Features } from "../src/protocol.ts";
import * as resolver from "../src/server.ts";
import { resolve } from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { parseShowReferences, syncArguments } from "../src/commands.ts";
import { releaseFiles, workspaceVersion } from "../scripts/check-package.mts";

interface Middleware {
  executeCommand(
    command: string,
    args: unknown[],
    next: (command: string, args: unknown[]) => unknown,
  ): Promise<unknown>;
  workspace: { configuration(params: { items: { section?: string }[] }): unknown[] };
}

interface ClientOptions {
  documentSelector: unknown;
  initializationOptions: unknown;
  middleware: Middleware;
}

const coc = vi.hoisted(() => {
  const state = {
    clients: [] as {
      id: string;
      serverOptions: { command: string; args: string[]; options?: { env?: NodeJS.ProcessEnv } };
      clientOptions: ClientOptions;
      stop: ReturnType<typeof vi.fn>;
      start: ReturnType<typeof vi.fn>;
      sendNotification: ReturnType<typeof vi.fn>;
      requests: Map<string, (params: unknown) => unknown>;
      features: { fillClientCapabilities(capabilities: object): void }[];
      started: boolean;
      initializeResult: { serverInfo?: { version: string } };
    }[],
    registered: [] as Record<string, (...args: unknown[]) => unknown>[],
    disposed: [] as string[],
    errors: [] as string[],
    warnings: [] as string[],
    choose: undefined as string | undefined,
    showOutput: vi.fn(),
    executed: [] as unknown[][],
    highlights: [] as string[],
    configChange: undefined as
      ((event: { affectsConfiguration(s: string): boolean }) => void) | undefined,
    setting: undefined as string | undefined,
    download: false,
    serverVersion: "0.0.1",
    serverProtocol: 2,
    remote: undefined as string | undefined,
    information: [] as string[],
    input: "",
    asked: [] as unknown[][],
  };
  return state;
});

vi.mock("coc.nvim", () => {
  class LanguageClient {
    id: string;
    started = false;
    features: {
      fillClientCapabilities(capabilities: object): void;
      initialize(): void;
      dispose(): void;
    }[] = [];
    stop = vi.fn(() => {
      this.started = false;
      this.features.forEach((feature) => feature.dispose());
      return Promise.resolve();
    });
    start = vi.fn(() => {
      this.connect();
      return { dispose: () => undefined };
    });
    sendNotification = vi.fn();
    requests = new Map<string, (params: unknown) => unknown>();
    registerFeature(feature: (typeof this.features)[number]) {
      this.features.push(feature);
    }
    connect() {
      this.started = true;
      this.features.forEach((feature) => feature.initialize());
    }
    onRequest(method: string, handler: (params: unknown) => unknown) {
      if (!this.started) throw new Error("Language client is not ready yet");
      this.requests.set(method, handler);
      return { dispose: () => this.requests.delete(method) };
    }
    initializeResult = {
      serverInfo: { version: coc.serverVersion },
      capabilities: {
        experimental: {
          vlie: {
            protocol: coc.serverProtocol,
            commands: ["vlie.sync", "vlie.restart", "vlie.showReferences"],
          },
        },
      },
    };
    constructor(
      id: string,
      _name: string,
      public serverOptions: {
        command: string;
        args: string[];
        options?: { env?: NodeJS.ProcessEnv };
      },
      public clientOptions: ClientOptions,
    ) {
      this.id = id;
      coc.clients.push(this);
    }
    ready = Promise.resolve();
    onReady() {
      return this.ready;
    }
  }
  const commandTable: Record<string, (...args: unknown[]) => unknown> = {};
  coc.registered.push(commandTable);
  return {
    LanguageClient,
    commands: {
      registerCommand(id: string, run: (...args: unknown[]) => unknown) {
        commandTable[id] = run;
        return { dispose: () => coc.disposed.push(id) };
      },
      executeCommand(...args: unknown[]) {
        coc.executed.push(args);
        return Promise.resolve();
      },
    },
    services: {
      registLanguageClient: (client: LanguageClient) => {
        client.connect();
        return { dispose: () => coc.disposed.push("client") };
      },
    },
    window: {
      createOutputChannel: () => ({
        show: coc.showOutput,
        dispose: () => coc.disposed.push("output"),
      }),
      showErrorMessage: (message: string, ...actions: { title: string }[]) => {
        coc.errors.push(message);
        return Promise.resolve(actions.find((item) => item.title === coc.choose));
      },
      showWarningMessage: (message: string) => coc.warnings.push(message),
      showInformationMessage: (message: string) => coc.information.push(message),
      requestInput: (...args: unknown[]) => {
        coc.asked.push(args);
        return Promise.resolve(coc.input);
      },
    },
    workspace: {
      document: Promise.resolve({ uri: "file:///w/A.java" }),
      nvim: { command: (command: string) => coc.highlights.push(command) },
      getConfiguration: () => ({
        get: (key: string, fallback?: unknown) =>
          key === "server.download" ? coc.download : fallback,
        inspect: (key: string) =>
          key === "server.path"
            ? { globalValue: coc.setting }
            : key === "daemon.address"
              ? { globalValue: coc.remote }
              : {},
      }),
      onDidChangeConfiguration(listener: typeof coc.configChange) {
        coc.configChange = listener;
        return { dispose: () => coc.disposed.push("configuration") };
      },
    },
  };
});

const { activate, trustedWorkspaceRoots } = await import("../src/index.ts");

beforeEach(() => {
  vi.restoreAllMocks();
  coc.clients.length = 0;
  coc.disposed.length = 0;
  coc.errors.length = 0;
  coc.warnings.length = 0;
  coc.choose = undefined;
  coc.showOutput.mockClear();
  coc.executed.length = 0;
  coc.setting = undefined;
  coc.download = false;
  coc.serverVersion = "0.0.1";
  coc.serverProtocol = 2;
  coc.remote = undefined;
  coc.information.length = 0;
});

function context(): {
  storagePath: string;
  extensionPath: string;
  subscriptions: { dispose(): void }[];
} {
  return { storagePath: "/nonexistent-storage", extensionPath: "/no-extension", subscriptions: [] };
}

describe("activation", () => {
  it("refuses to start, naming where it looked, when no server is found", async () => {
    coc.setting = "/no/such/vlie";
    const original = process.env["PATH"];
    process.env["PATH"] = "/no/such/dir";
    try {
      await activate(context() as never);
    } finally {
      process.env["PATH"] = original;
    }
    expect(coc.clients).toEqual([]);
    expect(coc.errors[0]).toContain("/no/such/vlie");
    expect(coc.errors[0]).toContain("releases/tag/v");
  });

  describe("with a server", () => {
    const stub = resolve(import.meta.dirname, "fixtures/stub-vlie.sh");

    it("declares and answers the input request of a refactoring", async () => {
      coc.setting = stub;
      await activate(context() as never);
      const client = coc.clients[0]!;
      const capabilities = { experimental: { other: true } };
      client.features[0]!.fillClientCapabilities(capabilities);
      expect(capabilities.experimental).toEqual({ other: true, vlieInputRequest: true });
      const request = client.requests.get("vlie/inputRequest")!;
      const params = { title: "Change", key: "name", label: "New name", default: "Old" };
      coc.input = "Fresh";
      expect(await request(params)).toBe("Fresh");
      expect(coc.asked.at(-1)).toEqual(["Change: New name", "Old"]);
      coc.input = "";
      expect(await request(params)).toBeNull();
    });

    it("opens the log for Show Log and returns the selected failure action", async () => {
      coc.setting = stub;
      await activate(context() as never);
      const request = coc.clients[0]!.requests.get("window/showMessageRequest")!;
      const actions = [{ title: "Show Log" }, { title: "Retry" }];
      const params = { type: 1, message: "no Maven wrapper or system Maven found", actions };
      coc.choose = "Show Log";
      expect(await request(params)).toBe(actions[0]);
      expect(coc.errors).toEqual([params.message]);
      expect(coc.showOutput).toHaveBeenCalledOnce();

      coc.choose = "Retry";
      expect(await request(params)).toBe(actions[1]);
      expect(coc.showOutput).toHaveBeenCalledOnce();

      coc.registered[0]?.["vlie.restartServer"]?.();
      await vi.waitFor(() => expect(coc.clients[0]?.start).toHaveBeenCalledOnce());
      const restarted = coc.clients[0]!.requests.get("window/showMessageRequest")!;
      coc.choose = "Show Log";
      expect(await restarted(params)).toBe(actions[0]);
      expect(coc.showOutput).toHaveBeenCalledTimes(2);
    });

    it("accepts a compatible server with a different release version (REQ-9968)", async () => {
      coc.setting = stub;
      coc.serverVersion = "0.2.0";
      await activate(context() as never);
      expect(coc.warnings).toEqual([]);
      expect(coc.clients).toHaveLength(1);
      coc.registered[0]?.["vlie.info"]?.();
      expect(coc.information[0]).toContain("Vlie 0.2.0 (setting)");
    });

    it("lets vlie.daemon.address override VLIE_DAEMON_ADDRESS and leaves empty settings to the environment", async () => {
      const previousAddress = process.env["VLIE_DAEMON_ADDRESS"];
      const previousAddr = process.env["VLIE_DAEMON_ADDR"];
      try {
        coc.setting = stub;
        process.env["VLIE_DAEMON_ADDRESS"] = "tcp://env:7450";
        delete process.env["VLIE_DAEMON_ADDR"];
        coc.remote = "tcp://editor:7451";
        await activate(context() as never);
        const overridden = coc.clients[0]?.serverOptions.options?.env;
        expect(overridden?.["VLIE_DAEMON_ADDRESS"]).toBe("tcp://editor:7451");
        expect(overridden?.["VLIE_DAEMON_ADDR"]).toBe("tcp://editor:7451");

        coc.clients.length = 0;
        coc.remote = "";
        await activate(context() as never);
        const inherited = coc.clients[0]?.serverOptions.options?.env;
        expect(inherited?.["VLIE_DAEMON_ADDRESS"]).toBe("tcp://env:7450");
        expect(inherited?.["VLIE_DAEMON_ADDR"]).toBeUndefined();

        coc.clients.length = 0;
        delete process.env["VLIE_DAEMON_ADDRESS"];
        process.env["VLIE_DAEMON_ADDR"] = "tcp://alias:7452";
        coc.remote = "  ";
        await activate(context() as never);
        const alias = coc.clients[0]?.serverOptions.options?.env;
        expect(alias?.["VLIE_DAEMON_ADDRESS"]).toBeUndefined();
        expect(alias?.["VLIE_DAEMON_ADDR"]).toBe("tcp://alias:7452");
      } finally {
        if (previousAddress === undefined) delete process.env["VLIE_DAEMON_ADDRESS"];
        else process.env["VLIE_DAEMON_ADDRESS"] = previousAddress;
        if (previousAddr === undefined) delete process.env["VLIE_DAEMON_ADDR"];
        else process.env["VLIE_DAEMON_ADDR"] = previousAddr;
      }
    });

    it("refuses an incompatible remote initialize even with a compatible local proxy", async () => {
      coc.setting = stub;
      coc.remote = "remote:123";
      coc.serverProtocol = 1;
      await activate(context() as never);
      await vi.waitFor(() => expect(coc.clients[0]?.stop).toHaveBeenCalledOnce());
      expect(coc.errors[0]).toContain("incompatible protocol 1");
    });

    it("refuses remote initialize inferred from version inspection without trying a local fallback", async () => {
      coc.serverProtocol = 1;
      const lookup = vi.spyOn(resolver, "locateServer").mockResolvedValue({
        found: {
          source: "path",
          path: "/remote/vlie",
          version: "0.0.1",
          protocol: 1,
          features: new Features({ protocol: 1 }),
          daemon: "remote",
        },
        tried: [],
      });
      await activate(context() as never);
      await vi.waitFor(() => expect(coc.clients[0]?.stop).toHaveBeenCalledOnce());
      expect(lookup).toHaveBeenCalledOnce();
      expect(coc.errors[0]).toContain("incompatible protocol 1");
    });

    it("falls back after incompatible local initialize, warning once for a repeated skipped installation", async () => {
      coc.serverProtocol = 1;
      const skipped = {
        source: "path" as const,
        path: "/bad/vlie",
        reason: "incompatible protocol 1",
      };
      const lookup = vi.spyOn(resolver, "locateServer").mockImplementation((input) => {
        const fallback = input.source === "bundled";
        if (fallback) coc.serverProtocol = 2;
        return Promise.resolve({
          found: {
            source: fallback ? "release" : "path",
            path: fallback ? "/release/vlie" : "/system/vlie",
            version: "0.0.1",
            protocol: 2,
            features: new Features({ protocol: 2 }),
            daemon: "none",
          },
          tried: [skipped],
        });
      });
      await activate(context() as never);
      await vi.waitFor(() => expect(coc.clients).toHaveLength(2));
      expect(lookup).toHaveBeenCalledTimes(2);
      expect(coc.clients[0]?.serverOptions.options?.env?.VLIE_BUNDLED_SERVER).toBeUndefined();
      expect(coc.clients[1]?.serverOptions.options?.env?.VLIE_BUNDLED_SERVER).toBe("1");
      expect(coc.clients[0]?.stop).toHaveBeenCalledOnce();
      expect(coc.warnings.filter((message) => message.includes("/bad/vlie"))).toHaveLength(1);
      expect(coc.warnings.some((message) => message.includes("/system/vlie"))).toBe(true);
    });
    it("says nothing about a server of its own version", async () => {
      coc.setting = stub;
      await activate(context() as never);
      await new Promise((done) => setImmediate(done));
      expect(coc.warnings).toEqual([]);
    });

    it("starts `vlie lsp` for Java, Kotlin and Kotlin scripts", async () => {
      coc.setting = stub;
      const ctx = context();
      await activate(ctx as never);
      const [client] = coc.clients;
      expect(client?.serverOptions.command).toBe(stub);
      expect(client?.serverOptions.args).toEqual(["lsp"]);
      expect(client?.clientOptions.documentSelector).toEqual([
        { language: "java" },
        { language: "kotlin" },
        { scheme: "file", pattern: "**/*.kts" },
      ]);
      expect(client?.clientOptions.initializationOptions).toEqual({ telemetry: false });
    });

    it("handles vlie.showReferences locally and forwards the other commands", async () => {
      coc.setting = stub;
      await activate(context() as never);
      const middleware = coc.clients[0]?.clientOptions.middleware;
      if (!middleware) throw new Error("no client");
      const next = vi.fn(() => Promise.resolve("server"));
      const location = {
        uri: "file:///w/B.java",
        range: { start: { line: 1, character: 2 }, end: { line: 1, character: 5 } },
      };
      const position = { line: 3, character: 4 };
      await middleware.executeCommand(
        "vlie.showReferences",
        ["file:///w/A.java", position, [location]],
        next,
      );
      expect(next).not.toHaveBeenCalled();
      expect(coc.executed).toEqual([
        ["editor.action.showReferences", "file:///w/A.java", position, [location]],
      ]);

      coc.executed.length = 0;
      await middleware.executeCommand("vlie.showReferences", ["file:///w/A.java", "bad", []], next);
      expect(coc.executed).toEqual([]);

      await middleware.executeCommand("vlie.sync", [], next);
      expect(next).toHaveBeenLastCalledWith("vlie.sync", ["file:///w/A.java"]);
      await middleware.executeCommand("vlie.restart", [], next);
      expect(next).toHaveBeenLastCalledWith("vlie.restart", []);
    });

    it("answers workspace/configuration with the server's section only", async () => {
      coc.setting = stub;
      await activate(context() as never);
      const middleware = coc.clients[0]?.clientOptions.middleware;
      if (!middleware) throw new Error("no client");
      const answer = middleware.workspace.configuration({
        items: [{ section: "vlie" }, { section: "other" }],
      });
      expect(answer[1]).toBeNull();
      expect(Object.keys(answer[0] as object)).not.toContain("server");
    });

    it("restarts the process, shows output, and disposes everything on shutdown", async () => {
      coc.setting = stub;
      const ctx = context();
      await activate(ctx as never);
      const commands = coc.registered[0] ?? {};
      commands["vlie.restartServer"]?.();
      await vi.waitFor(() => expect(coc.clients[0]?.start).toHaveBeenCalledOnce());
      expect(coc.clients[0]?.stop).toHaveBeenCalledOnce();
      expect(Object.keys(commands)).toEqual(
        expect.arrayContaining(["vlie.restartServer", "vlie.showOutput"]),
      );
      for (const subscription of ctx.subscriptions) {
        subscription.dispose();
      }
      expect(coc.disposed).toEqual(
        expect.arrayContaining([
          "client",
          "vlie.restartServer",
          "vlie.showOutput",
          "configuration",
          "output",
        ]),
      );
    });

    it("forwards a settings change as didChangeConfiguration, only for vlie", async () => {
      coc.setting = stub;
      await activate(context() as never);
      coc.configChange?.({ affectsConfiguration: () => false });
      expect(coc.clients[0]?.sendNotification).not.toHaveBeenCalled();
      coc.configChange?.({ affectsConfiguration: (s) => s === "vlie" });
      expect(coc.clients[0]?.sendNotification).toHaveBeenCalledWith(
        "workspace/didChangeConfiguration",
        { settings: { vlie: {} } },
      );
    });
  });
});

describe("local commands", () => {
  const position = { line: 0, character: 0 };
  const location = { uri: "file:///a", range: { start: position, end: position } };

  it("accepts well-formed references and rejects malformed ones", () => {
    expect(parseShowReferences(["file:///a", position, [location]])).toEqual({
      uri: "file:///a",
      position,
      locations: [location],
    });
    expect(parseShowReferences([1, position, []])).toBeUndefined();
    expect(parseShowReferences(["file:///a", { line: -1, character: 0 }, []])).toBeUndefined();
    expect(parseShowReferences(["file:///a", position, [{ uri: "x" }]])).toBeUndefined();
    expect(parseShowReferences(["file:///a", position, "no"])).toBeUndefined();
    expect(parseShowReferences([])).toBeUndefined();
  });

  it("adds the current document to a bare sync and keeps the caller's arguments", () => {
    expect(syncArguments([], "file:///a")).toEqual(["file:///a"]);
    expect(syncArguments(["file:///b"], "file:///a")).toEqual(["file:///b"]);
    expect(syncArguments([], undefined)).toEqual([]);
  });
});

describe("the manifest", () => {
  const root = resolve(import.meta.dirname, "..");
  const manifest = JSON.parse(readFileSync(resolve(root, "package.json"), "utf8")) as {
    version: string;
    engines: { coc: string };
    activationEvents: string[];
    main: string;
    files: string[];
    contributes: {
      commands: { command: string }[];
      rootPatterns: { filetype: string; patterns: string[] }[];
    };
  };

  it("activates for Java and Kotlin", () => {
    expect(manifest.activationEvents).toEqual([
      "onLanguage:java",
      "onLanguage:kotlin",
      // coc.nvim hides a server's commands from `:CocList commands` unless
      // the manifest names them.
      "onCommand:vlie.sync",
      "onCommand:vlie.restart",
      "onCommand:vlie.openBuildFile",
    ]);
    expect(manifest.engines.coc).toBeDefined();
  });

  it("carries the workspace version", () => {
    const cargo = readFileSync(resolve(root, "../../../Cargo.toml"), "utf8");
    expect(manifest.version).toBe(workspaceVersion(cargo));
  });

  it("ships the bundled entry point, server archives, license, and readme", () => {
    expect(manifest.main).toBe("lib/index.js");
    expect(manifest.files).toEqual(["lib/index.js", "server", "LICENSE", "README.md"]);
  });

  it("roots Java and Kotlin workspaces at the project, not at Vim's directory", () => {
    const patterns = manifest.contributes.rootPatterns;
    expect(patterns.map((p) => p.filetype)).toEqual(["java", "kotlin"]);
    for (const { patterns: files } of patterns) {
      expect(files).toEqual(expect.arrayContaining([".vlie.toml", "settings.gradle", "pom.xml"]));
    }
  });

  it("lists the commands a user runs from :CocCommand", () => {
    const listed = manifest.contributes.commands.map((c) => c.command);
    expect(listed).toEqual(
      expect.arrayContaining([
        "vlie.sync",
        "vlie.restart",
        "vlie.restartServer",
        "vlie.showOutput",
      ]),
    );
  });
});

it("includes the archive and checksum sidecars for all eight release platforms", () => {
  const files = releaseFiles("0.0.2-pre-alpha");
  expect(new Set(files).size).toBe(16);
  expect(files).toContain("server/vlie-0.0.2-pre-alpha-win32-arm64.zip");
  expect(files).toContain("server/vlie-0.0.2-pre-alpha-linux-arm64-musl.tar.gz.sha256");
});

describe("trusted roots", () => {
  it("validates malformed entries and compares canonical filesystem roots", async ({
    onTestFinished,
  }) => {
    const directory = mkdtempSync(join(tmpdir(), "vlie-trust-"));
    onTestFinished(() => rmSync(directory, { recursive: true, force: true }));
    const root = join(directory, "root");
    mkdirSync(root);
    expect(await trustedWorkspaceRoots([root], { root })).toBe(false);
    expect(await trustedWorkspaceRoots([root], [null, 17, "relative"])).toBe(false);
    expect(await trustedWorkspaceRoots([root], [null, root + "/"])).toBe(true);
    if (process.platform !== "win32") {
      const link = join(directory, "alias");
      symlinkSync(root, link);
      expect(await trustedWorkspaceRoots([root], [link])).toBe(true);
    }
  });
});
