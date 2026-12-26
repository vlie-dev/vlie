// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

interface Manifest {
  version: string;
  vlieVersion: string;
  description: string;
  engines: { vscode: string };
  dependencies: Record<string, string>;
  extensionKind: string[];
  capabilities: {
    virtualWorkspaces: { supported: boolean; description: string };
    untrustedWorkspaces: { supported: string; restrictedConfigurations: string[] };
  };
  activationEvents: string[];
  contributes: {
    languages: { id: string; extensions?: string[]; configuration?: string }[];
    grammars: { language: string; scopeName: string; path: string }[];
    configurationDefaults: Record<string, Record<string, unknown>>;
    commands: { command: string }[];
    menus: { commandPalette: { command: string; when: string }[] };
    configuration: {
      title: string;
      properties: Record<string, { type: string; description?: string }>;
    }[];
  };
}

const root = join(import.meta.dirname, "..");
const manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as Manifest;

describe("the manifest (REQ-0901)", () => {
  it("activates on Java and Kotlin documents", () => {
    expect(manifest.activationEvents).toEqual(
      expect.arrayContaining(["onLanguage:java", "onLanguage:kotlin"]),
    );
  });

  it("gives .kt and .kts files the kotlin language, so opening one activates the extension", () => {
    const kotlin = manifest.contributes.languages.find((l) => l.id === "kotlin");
    expect(kotlin?.extensions).toEqual(expect.arrayContaining([".kt", ".kts"]));
  });

  it("offers restart, sync, output, version and settings commands", () => {
    const commands = manifest.contributes.commands.map((c) => c.command);
    expect(commands).toEqual(
      expect.arrayContaining([
        "vlie.restartServer",
        "vlie.sync",
        "vlie.showOutput",
        "vlie.version",
        "vlie.openSettings",
      ]),
    );
  });
});

describe("the extension's own commands (REQ-0904)", () => {
  it("registers no command named vlie.showReferences", () => {
    const sources = readdirSync(join(root, "src")).map((f) =>
      readFileSync(join(root, "src", f), "utf8"),
    );
    for (const source of sources) {
      expect(source).not.toMatch(/registerCommand\(\s*["'`]vlie\.showReferences/);
      expect(source).not.toMatch(/registerCommand\(\s*SHOW_REFERENCES/);
    }
  });
});

describe("the version (REQ-0903)", () => {
  it("uses the numeric version in the registry and shows the full server version", () => {
    expect(manifest.version).toMatch(/^\d+\.\d+\.\d+$/);
    expect(manifest.version).toBe(manifest.vlieVersion.split("-")[0]);
    expect(manifest.description).toContain(manifest.vlieVersion);
  });
});

// The eight commands SPC-0880 says the server advertises.
const SERVER_COMMANDS = [
  "vlie.sync",
  "vlie.restart",
  "vlie.showReferences",
  "vlie.openBuildFile",
  "vlie.explainActionKind",
  "vlie.applyCodeAction",
  "vlie.refactorWithOptions",
  "vlie.completion.accepted",
];

describe("the commands the extension registers (REQ-0915)", () => {
  it("registers none under a name the server advertises", () => {
    const registered = readdirSync(join(root, "src"))
      .map((f) => readFileSync(join(root, "src", f), "utf8"))
      .flatMap((source) => [...source.matchAll(/registerCommand\(\s*"([^"]+)"/g)].map((m) => m[1]));
    expect(registered).toContain("vlie.restartServer");
    expect(registered.filter((name) => SERVER_COMMANDS.includes(name ?? ""))).toEqual([]);
  });
});

describe("where the extension runs (REQ-0923, REQ-0924)", () => {
  it("runs on the machine that holds the workspace", () => {
    expect(manifest.extensionKind).toEqual(["workspace"]);
  });

  it("refuses a virtual workspace and says why", () => {
    expect(manifest.capabilities.virtualWorkspaces).toEqual({
      supported: false,
      description: "Vlie reads the project's files and build tools from disk.",
    });
  });
});

describe("the protocol (REQ-0910)", () => {
  it("uses vscode-languageclient 12, which speaks LSP 3.18, on the VS Code it supports", () => {
    expect(manifest.dependencies["vscode-languageclient"]).toMatch(/^12\./);
    expect(manifest.engines.vscode).toBe("^1.91.0");
  });
});

describe("the server environment setting (REQ-0909)", () => {
  it("declares vlie.server.env as an object", () => {
    const properties = Object.assign(
      {},
      ...manifest.contributes.configuration.map((c) => c.properties),
    ) as Record<string, { type: string }>;
    expect(properties["vlie.server.env"]?.type).toBe("object");
  });
});

describe("Restricted Mode (REQ-0914)", () => {
  it("runs limited and withholds the workspace's server path, environment and sync", () => {
    expect(manifest.capabilities.untrustedWorkspaces).toEqual({
      supported: "limited",
      description: expect.any(String) as string,
      restrictedConfigurations: [
        "vlie.server.path",
        "vlie.server.env",
        "vlie.sync",
        "vlie.server.source",
        "vlie.daemon.address",
      ],
    });
  });
});

describe("the debug views (REQ-0925)", () => {
  it("shows each debug command only while its request is advertised", () => {
    expect(manifest.contributes.menus.commandPalette).toEqual(
      expect.arrayContaining([
        { command: "vlie.showSyntaxTree", when: "vlie.request.syntaxTree" },
        { command: "vlie.showItemTree", when: "vlie.request.itemTree" },
        { command: "vlie.showMetrics", when: "vlie.request.metrics" },
      ]),
    );
  });
});

describe("the server's stderr (REQ-0932)", () => {
  it("keeps the language client's own stderr pipe into the Vlie output channel", () => {
    const source = readFileSync(join(root, "src", "extension.ts"), "utf8");
    expect(source).not.toMatch(/stdioOptions/);
    expect(source).not.toMatch(/traceOutputChannel/);
    expect(source).toMatch(/outputChannel: output/);
  });
});

describe("Vlie's own languages (REQ-0917, REQ-0918, REQ-0931)", () => {
  it("contributes java and kotlin, each with a configuration from vlie-grammars", () => {
    const java = manifest.contributes.languages.find((l) => l.id === "java");
    const kotlin = manifest.contributes.languages.find((l) => l.id === "kotlin");
    expect(java).toMatchObject({
      extensions: [".java"],
      configuration: "./language-configuration/java.json",
    });
    expect(kotlin).toMatchObject({ configuration: "./language-configuration/kotlin.json" });
  });

  it("contributes the Vlie grammars under their own scope names", () => {
    expect(manifest.contributes.grammars).toEqual([
      { language: "java", scopeName: "source.java.vlie", path: "./syntaxes/java.tmLanguage.json" },
      {
        language: "kotlin",
        scopeName: "source.kotlin.vlie",
        path: "./syntaxes/kotlin.tmLanguage.json",
      },
    ]);
  });
});

describe("indentation from the server (REQ-0920)", () => {
  it("turns on formatOnType for Java and Kotlin only", () => {
    expect(manifest.contributes.configurationDefaults).toEqual({
      "[java]": { "editor.formatOnType": true },
      "[kotlin]": { "editor.formatOnType": true },
    });
  });

  it("registers no formatting provider of its own", () => {
    for (const file of readdirSync(join(root, "src"))) {
      expect(readFileSync(join(root, "src", file), "utf8")).not.toMatch(
        /register\w*FormattingEditProvider/,
      );
    }
  });
});

describe("hiding one language (REQ-0919)", () => {
  it("declares vlie.java.enabled and vlie.kotlin.enabled, on by default", () => {
    const properties = Object.assign(
      {},
      ...manifest.contributes.configuration.map((c) => c.properties),
    ) as Record<string, { type: string; default?: unknown }>;
    expect(properties["vlie.java.enabled"]).toMatchObject({ type: "boolean", default: true });
    expect(properties["vlie.kotlin.enabled"]).toMatchObject({ type: "boolean", default: true });
  });
});

describe("the release installation (REQ-9967)", () => {
  it("documents both sibling executables for the server path setting", () => {
    const configuration = manifest.contributes.configuration.find((c) => c.title === "Vlie");
    expect(configuration?.properties["vlie.server.path"]?.description).toMatch(
      /`vlie`.*sibling `vlied`/,
    );
  });
});

describe("the semantic token contribution (SPC-0320)", () => {
  const contributes = manifest.contributes as unknown as {
    semanticTokenModifiers: { id: string; description: string }[];
    semanticTokenScopes: { language: string; scopes: Record<string, string[]> }[];
  };
  const ids = contributes.semanticTokenModifiers.map((modifier) => modifier.id);

  it("declares each Vlie modifier with a description", () => {
    expect(ids).toEqual(["smartCast", "mutable", "extension", "nullable", "platformType"]);
    for (const modifier of contributes.semanticTokenModifiers) {
      expect(modifier.description).toBeTruthy();
    }
  });

  it("gives each modifier and the label type a TextMate fallback in both languages", () => {
    expect(contributes.semanticTokenScopes.map((entry) => entry.language)).toEqual([
      "java",
      "kotlin",
    ]);
    for (const { scopes } of contributes.semanticTokenScopes) {
      for (const selector of ["label", ...ids.map((id) => `*.${id}`)]) {
        expect(scopes[selector]?.length, selector).toBeGreaterThan(0);
      }
    }
  });
});
