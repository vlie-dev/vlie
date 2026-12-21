// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Checks each TextMate grammar: it parses as JSON, its scopeName is exactly
// the one `textmate/sources.toml` names, every regular expression compiles
// under Oniguruma, every `#name` include resolves, and no include reaches
// another grammar, which a plugin that copies one file wouldn't have.
import { Report, loadOniguruma, readJson, readToml } from "./lib.mjs";

const EXPECTED_SCOPES = {
  java: "source.java.vlie",
  kotlin: "source.kotlin.vlie",
};

const onig = await loadOniguruma();
const sources = await readToml("textmate/sources.toml");
const report = new Report("check-textmate");

function compile(where, pattern) {
  try {
    const scanner = new onig.OnigScanner([pattern]);
    scanner.dispose();
  } catch (error) {
    report.fail(`${where}: ${pattern}: ${error.message}`);
  }
}

// An `end` or `while` may name the `begin` captures as \1, \2 and so on; the
// engine substitutes them before compiling, so the check removes them first.
function withoutBackReferences(pattern) {
  return pattern.replace(/\\(\d+)/g, "");
}

function walk(rule, where, repositories, file) {
  if (rule === null || typeof rule !== "object") {
    report.fail(`${where}: a rule is ${JSON.stringify(rule)}`);
    return;
  }
  const scopes = rule.repository ? [rule.repository, ...repositories] : repositories;
  for (const key of ["match", "begin"]) {
    if (typeof rule[key] === "string") compile(`${where}.${key}`, rule[key]);
  }
  for (const key of ["end", "while"]) {
    if (typeof rule[key] === "string") {
      compile(`${where}.${key}`, withoutBackReferences(rule[key]));
    }
  }
  if (typeof rule.include === "string") {
    const include = rule.include;
    if (include.startsWith("#")) {
      const name = include.slice(1);
      if (!scopes.some((repository) => Object.hasOwn(repository, name))) {
        report.fail(`${where}: include ${include} names no repository rule`);
      }
    } else if (include !== "$self" && include !== "$base") {
      report.fail(`${where}: include ${include} reaches outside ${file}`);
    }
  }
  for (const [index, child] of (rule.patterns ?? []).entries()) {
    walk(child, `${where}.patterns[${index}]`, scopes, file);
  }
  for (const [name, child] of Object.entries(rule.repository ?? {})) {
    walk(child, `${where}.repository.${name}`, scopes, file);
  }
  for (const key of ["captures", "beginCaptures", "endCaptures", "whileCaptures"]) {
    for (const [index, capture] of Object.entries(rule[key] ?? {})) {
      if (capture.patterns) {
        walk(capture, `${where}.${key}.${index}`, scopes, file);
      }
    }
  }
}

const languages = Object.keys(sources.grammars).sort();
if (JSON.stringify(languages) !== JSON.stringify(Object.keys(EXPECTED_SCOPES).sort())) {
  report.fail(`textmate/sources.toml names ${languages.join(", ")}, expected java and kotlin`);
}

for (const [language, source] of Object.entries(sources.grammars)) {
  let grammar;
  try {
    grammar = await readJson(source.output);
  } catch (error) {
    report.fail(`${source.output}: ${error.message}`);
    continue;
  }
  const expected = EXPECTED_SCOPES[language];
  if (grammar.scopeName !== expected || source.scope !== expected) {
    report.fail(
      `${source.output}: scopeName is ${grammar.scopeName}, sources.toml says ${source.scope}, expected ${expected}`,
    );
  }
  walk(grammar, source.output, [], source.output);
}

report.finish(
  `${languages.length} grammars parse, carry ${Object.values(EXPECTED_SCOPES).join(" and ")}, compile and resolve every include`,
);
