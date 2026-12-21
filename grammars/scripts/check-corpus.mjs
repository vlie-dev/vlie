// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Tokenizes every file under corpus/java and corpus/kotlin with its TextMate
// grammar, through vscode-textmate, the engine VS Code runs. A file fails when
// a begin rule is still open after its last line, which is how a TextMate
// grammar shows that it lost its place, or when a token carries an `invalid`
// scope. The Tree-sitter half of the corpus check is in check-tree-sitter.mjs.
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";

import { Report, root } from "./lib.mjs";
import { EXTENSIONS, loadGrammars, tokenize } from "./textmate.mjs";

const languages = await loadGrammars();
const report = new Report("check-corpus");

let files = 0;
for (const [language, { grammar }] of Object.entries(languages)) {
  const directory = join(root, "corpus", language);
  const names = (await readdir(directory))
    .filter((name) => EXTENSIONS[language].some((extension) => name.endsWith(extension)))
    .sort();
  if (names.length === 0) {
    report.fail(`corpus/${language} holds no ${EXTENSIONS[language].join(" or ")} file`);
  }
  for (const name of names) {
    files += 1;
    const path = `corpus/${language}/${name}`;
    const { lines, depth } = tokenize(grammar, await readFile(join(directory, name), "utf8"));
    for (const [index, { line, tokens, stoppedEarly }] of lines.entries()) {
      if (stoppedEarly) {
        report.fail(`${path}:${index + 1}: tokenization stopped early`);
      }
      for (const token of tokens) {
        const invalid = token.scopes.find((scope) => scope.startsWith("invalid"));
        if (invalid) {
          report.fail(
            `${path}:${index + 1}:${token.startIndex + 1}: ${invalid} on ${JSON.stringify(line.slice(token.startIndex, token.endIndex))}`,
          );
        }
      }
    }
    if (depth !== 1) {
      report.fail(`${path}: ${depth - 1} begin rule(s) still open after the last line`);
    }
  }
}

report.finish(`${files} corpus files tokenize in their TextMate grammars`);
