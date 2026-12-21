// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Prints the TextMate scopes of every token in a file, for writing scope
// assertions: `npm run scopes -- <file> [first-line] [last-line]`.
import { readFile } from "node:fs/promises";

import { languageOf, loadGrammars, tokenize } from "./textmate.mjs";

const [path, first = "1", last] = process.argv.slice(2);
const language = languageOf(path ?? "");
if (!language) {
  console.error("usage: npm run scopes -- <file.java|file.kt> [first-line] [last-line]");
  process.exit(2);
}
const languages = await loadGrammars();
const { lines } = tokenize(languages[language].grammar, await readFile(path, "utf8"));
const end = last ? Number(last) : lines.length;
for (let index = Number(first) - 1; index < end && index < lines.length; index++) {
  const { line, tokens } = lines[index];
  console.log(`${index + 1}: ${line}`);
  for (const token of tokens) {
    const text = line.slice(token.startIndex, token.endIndex);
    if (text.trim() === "") continue;
    console.log(`    ${JSON.stringify(text)} ${token.scopes.slice(1).join(" ")}`);
  }
}
