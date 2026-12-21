// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Checks the scope assertions in textmate/tests/<language>/. An assertion is a
// `//` comment line under the source line it tests:
//
//   import module java.base;
//   // <------ keyword.other.import.java
//   //     ^^^^^^ storage.modifier.java !storage.modifier.import.java
//
// `^` marks the columns it tests, `<-` followed by more dashes the columns
// from 0, one per dash. Every listed scope must be on each marked column's
// token, and a scope written `!scope` must not be. Several assertion lines
// can follow one source line.
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";

import { Report, root } from "./lib.mjs";
import { EXTENSIONS, loadGrammars, tokenize } from "./textmate.mjs";

const ASSERTION = /^\s*\/\/\s*(?:(<-+)|(\^+))\s+(.+)$/;

const languages = await loadGrammars();
const report = new Report("check-scopes");
let assertions = 0;

function scopesAt(tokens, column) {
  const token = tokens.find((candidate) => candidate.startIndex <= column && column < candidate.endIndex);
  return token ? token.scopes : null;
}

for (const [language, { grammar }] of Object.entries(languages)) {
  const directory = join(root, "textmate", "tests", language);
  const names = (await readdir(directory))
    .filter((name) => EXTENSIONS[language].some((extension) => name.endsWith(extension)))
    .sort();
  if (names.length === 0) {
    report.fail(`textmate/tests/${language} holds no test`);
  }
  for (const name of names) {
    const path = `textmate/tests/${language}/${name}`;
    const { lines } = tokenize(grammar, await readFile(join(directory, name), "utf8"));
    let target = null;
    for (const [index, { line, tokens }] of lines.entries()) {
      const assertion = ASSERTION.exec(line);
      if (!assertion) {
        target = { line, tokens, number: index + 1 };
        continue;
      }
      if (!target) {
        report.fail(`${path}:${index + 1}: an assertion with no source line above it`);
        continue;
      }
      assertions += 1;
      let columns;
      if (assertion[1]) {
        columns = [...Array(assertion[1].length - 1).keys()];
      } else {
        const start = line.indexOf("^");
        columns = [...Array(assertion[2].length).keys()].map((offset) => start + offset);
      }
      const expected = assertion[3].trim().split(/\s+/);
      for (const column of columns) {
        const scopes = scopesAt(target.tokens, column);
        const where = `${path}:${target.number}:${column + 1} (${JSON.stringify(target.line[column] ?? "")})`;
        if (!scopes) {
          report.fail(`${where}: no token at this column`);
          continue;
        }
        for (const scope of expected) {
          const negated = scope.startsWith("!");
          const name = negated ? scope.slice(1) : scope;
          if (scopes.includes(name) === negated) {
            report.fail(
              `${where}: ${negated ? "has" : "lacks"} ${name}; scopes are ${scopes.slice(1).join(" ")}`,
            );
          }
        }
      }
    }
  }
}

report.finish(`${assertions} scope assertions hold`);
