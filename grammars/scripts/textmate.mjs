// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Loads the TextMate grammars into vscode-textmate, the engine VS Code runs,
// for the checks that tokenize files.
import vsctm from "vscode-textmate";

import { loadOniguruma, readJson, readToml } from "./lib.mjs";

/** The languages with a grammar, each with its scope and loaded grammar. */
export async function loadGrammars() {
  const onig = await loadOniguruma();
  const sources = await readToml("textmate/sources.toml");
  const grammarsByScope = {};
  for (const source of Object.values(sources.grammars)) {
    grammarsByScope[source.scope] = await readJson(source.output);
  }
  const registry = new vsctm.Registry({
    onigLib: Promise.resolve({
      createOnigScanner: (patterns) => new onig.OnigScanner(patterns),
      createOnigString: (text) => new onig.OnigString(text),
    }),
    loadGrammar: async (scopeName) => grammarsByScope[scopeName] ?? null,
  });
  const languages = {};
  for (const [language, source] of Object.entries(sources.grammars)) {
    languages[language] = {
      scope: source.scope,
      grammar: await registry.loadGrammar(source.scope),
    };
  }
  return languages;
}

/** Tokenizes `text` line by line, returning each line's tokens and the final stack. */
export function tokenize(grammar, text) {
  const lines = text.split(/\r?\n/);
  let stack = vsctm.INITIAL;
  const result = [];
  for (const line of lines) {
    const tokenized = grammar.tokenizeLine(line, stack);
    result.push({ line, tokens: tokenized.tokens, stoppedEarly: tokenized.stoppedEarly });
    stack = tokenized.ruleStack;
  }
  return { lines: result, depth: stack.depth };
}

export const EXTENSIONS = { java: [".java"], kotlin: [".kt", ".kts"] };

export function languageOf(path) {
  for (const [language, extensions] of Object.entries(EXTENSIONS)) {
    if (extensions.some((extension) => path.endsWith(extension))) return language;
  }
  return null;
}
