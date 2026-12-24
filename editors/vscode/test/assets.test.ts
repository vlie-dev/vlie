// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { languageConfiguration, licencePaths } from "../scripts/assets.ts";
import { PLATFORMS, binaryName, engineName } from "../scripts/release-assets.ts";

const java = {
  comments: { line: "//", block: ["/*", "*/"] as [string, string] },
  brackets: [["{", "}"]] as [string, string][],
  autoClosingPairs: [
    { open: "{", close: "}" },
    { open: '"', close: '"', notIn: ["string"] },
  ],
  surroundingPairs: [["(", ")"]] as [string, string][],
  indentTriggers: ["\n", "}"],
};

describe("the language configuration from the editing rules (REQ-0931)", () => {
  it("maps comments, brackets, auto-closing and surrounding pairs onto VS Code's fields", () => {
    expect(languageConfiguration(java)).toEqual({
      comments: { lineComment: "//", blockComment: ["/*", "*/"] },
      brackets: [["{", "}"]],
      autoClosingPairs: [
        { open: "{", close: "}" },
        { open: '"', close: '"', notIn: ["string"] },
      ],
      surroundingPairs: [["(", ")"]],
    });
  });

  it("writes no indentation rule, because the server indents (REQ-0920)", () => {
    const configuration = languageConfiguration(java) as Record<string, unknown>;
    expect(configuration.indentationRules).toBeUndefined();
    expect(configuration.onEnterRules).toBeUndefined();
  });
});

describe("the grammar licences", () => {
  it("finds each third-party licence a grammar names", () => {
    expect(
      licencePaths([
        "Licensed under MIT; see third-party/atom-language-java/LICENSE.md.",
        "Also see third-party/language-kotlin/NOTICE and third-party/language-kotlin/LICENSE.",
      ]),
    ).toEqual([
      "third-party/atom-language-java/LICENSE.md",
      "third-party/language-kotlin/NOTICE",
      "third-party/language-kotlin/LICENSE",
    ]);
  });
});

describe("bundled release executables (REQ-9967)", () => {
  it("includes both release executables in the VSIX asset list", () => {
    const rules = readFileSync(join(import.meta.dirname, "../.vscodeignore"), "utf8");
    expect(rules.split(/\r?\n/)).toContain("!server/**");
    for (const platform of PLATFORMS) {
      const suffix = platform.startsWith("win32") ? ".exe" : "";
      expect([binaryName(platform), engineName(platform)]).toEqual([
        `vlie${suffix}`,
        `vlied${suffix}`,
      ]);
    }
  });
});
