// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Writes the Java and Kotlin grammars, language configurations and grammar
// licences from this repository's grammars/ directory (REQ-0917, REQ-0918,
// REQ-0931, ADR-0475).
//
//   node scripts/assets.ts [--check]
//
// --check writes nothing and fails when a committed file differs.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { parseArgs } from "node:util";

interface Rules {
  comments: { line?: string; block?: [string, string] };
  brackets: [string, string][];
  autoClosingPairs: { open: string; close: string; notIn?: string[] }[];
  surroundingPairs: [string, string][];
}

/**
 * One language's VS Code configuration from its editing rules. It carries no
 * indentation or on-enter rule, because the server indents (REQ-0920).
 */
export function languageConfiguration(rules: Rules): unknown {
  return {
    comments: {
      ...(rules.comments.line ? { lineComment: rules.comments.line } : {}),
      ...(rules.comments.block ? { blockComment: rules.comments.block } : {}),
    },
    brackets: rules.brackets,
    autoClosingPairs: rules.autoClosingPairs,
    surroundingPairs: rules.surroundingPairs,
  };
}

/** The `third-party/` licence files a grammar's `information_for_contributors` names. */
export function licencePaths(information: string[]): string[] {
  return information.flatMap((line) =>
    [...line.matchAll(/third-party\/[\w.-]+\/[\w.-]+?(?=[.,;]?(\s|$))/g)].map((m) => m[0]),
  );
}

const LANGUAGES = ["java", "kotlin"] as const;

/** Every generated file, by its path in this extension, from the grammars directory. */
export function generate(checkout: string): Map<string, string> {
  const files = new Map<string, string>();
  const rules = JSON.parse(readFileSync(join(checkout, "editing-rules.json"), "utf8")) as {
    languages: Record<string, Rules>;
  };
  for (const language of LANGUAGES) {
    const grammar = readFileSync(join(checkout, "textmate", `${language}.tmLanguage.json`), "utf8");
    files.set(`syntaxes/${language}.tmLanguage.json`, grammar);
    const languageRules = rules.languages[language];
    if (!languageRules) {
      throw new Error(`editing-rules.json has no rules for ${language}.`);
    }
    files.set(
      `language-configuration/${language}.json`,
      JSON.stringify(languageConfiguration(languageRules), null, 2) + "\n",
    );
    const information = (JSON.parse(grammar) as { information_for_contributors?: string[] })
      .information_for_contributors;
    for (const path of licencePaths(information ?? [])) {
      files.set(`syntaxes/${path}`, readFileSync(join(checkout, path), "utf8"));
    }
  }
  return files;
}

if (import.meta.main) {
  const root = resolve(import.meta.dirname, "..");
  const { values } = parseArgs({ options: { check: { type: "boolean", default: false } } });
  const files = generate(resolve(root, "..", "..", "grammars"));
  const differs = [...files].filter(
    ([path, text]) =>
      !existsSync(join(root, path)) || readFileSync(join(root, path), "utf8") !== text,
  );
  if (values.check) {
    if (differs.length > 0) {
      console.error(
        `These files differ from grammars/: ${differs.map(([p]) => p).join(", ")}. Run npm run assets.`,
      );
      process.exitCode = 1;
    }
  } else {
    for (const [path, text] of files) {
      mkdirSync(dirname(join(root, path)), { recursive: true });
      writeFileSync(join(root, path), text);
    }
  }
}
