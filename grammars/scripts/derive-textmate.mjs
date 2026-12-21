// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Writes each TextMate grammar from its upstream file at the commit
// `textmate/sources.toml` records, with the changes listed there. With
// `--check`, writes nothing and exits 1 when a committed grammar differs from
// what the script derives, so a hand edit or a stale grammar fails CI.
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

import CSON from "cson-parser";

import { Report, readToml, root } from "./lib.mjs";

const check = process.argv.includes("--check");

function rawUrl(repository, commit, path) {
  const slug = new URL(repository).pathname.replace(/^\/|\.git$/g, "");
  return `https://raw.githubusercontent.com/${slug}/${commit}/${path}`;
}

async function fetchUpstream(source) {
  const url = rawUrl(source.repository, source.commit, source.path);
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`${url} answered ${response.status}`);
  }
  const text = await response.text();
  return source.path.endsWith(".cson") ? CSON.parse(text) : JSON.parse(text);
}

// Java text blocks (JLS 3.10.6). The upstream grammar was archived before
// Java 15, so a `"""` opens a double-quoted string and closes it at once.
const javaTextBlock = {
  begin: '"""',
  beginCaptures: {
    0: { name: "punctuation.definition.string.begin.java" },
  },
  end: '"""',
  endCaptures: {
    0: { name: "punctuation.definition.string.end.java" },
  },
  name: "string.quoted.triple.java",
  patterns: [
    {
      match: "\\\\.",
      name: "constant.character.escape.java",
    },
  ],
};

const changes = {
  java(grammar) {
    const strings = grammar.repository?.strings?.patterns;
    if (!Array.isArray(strings) || strings[0]?.begin !== '"') {
      throw new Error(
        "java: repository.strings no longer opens with the double-quoted string rule",
      );
    }
    strings.unshift(javaTextBlock);

    // Module import declarations (JEP 511, Java 25): `import module java.base;`
    // names a module, so `module` is a modifier and not part of the name.
    const importRule = grammar.patterns.find((rule) => rule.name === "meta.import.java");
    const importBegin = "\\b(import)\\b\\s*\\b(static)?\\b\\s";
    if (importRule?.begin !== importBegin) {
      throw new Error("java: the import rule's begin changed upstream");
    }
    importRule.begin = "\\b(import)\\b\\s*\\b(static|module)?\\b\\s";

    // Compact source files (JEP 512, Java 25) declare fields and methods at
    // the top level, which upstream only recognises inside a class body. The
    // annotation and class rules go first, so an annotated class or record
    // header with parentheses isn't taken for a method.
    const javadoc = grammar.patterns.findIndex((rule) => rule.include === "#comments-javadoc");
    if (javadoc < 0 || !grammar.repository["class-fields-and-methods"]) {
      throw new Error("java: the top level no longer includes #comments-javadoc");
    }
    grammar.patterns.splice(
      javadoc + 1,
      0,
      { include: "#comments" },
      { include: "#annotations" },
      { include: "#enums" },
      { include: "#class" },
      { include: "#class-fields-and-methods" },
    );

    // Patterns in `case` labels (JEP 440, 441 and 456, Java 21 and 22): a
    // record pattern names a type, not a call, `when` opens a guard, `var`
    // declares and `_` is unnamed. The label ends at `->` or at a `:` that
    // isn't half of `::`.
    if (grammar.repository["case-label"] || !Array.isArray(grammar.repository.code?.patterns)) {
      throw new Error("java: the code rule changed upstream");
    }
    grammar.repository["case-label"] = {
      begin: "\\b(case)\\b",
      beginCaptures: { 1: { name: "keyword.control.java" } },
      end: "(->)|(:)(?!:)",
      endCaptures: {
        1: { name: "storage.type.function.arrow.java" },
        2: { name: "punctuation.separator.colon.java" },
      },
      name: "meta.case-label.java",
      patterns: [{ include: "#case-label-patterns" }],
    };
    grammar.repository["case-label-patterns"] = {
      patterns: [
        { match: "\\b(when)\\b", name: "keyword.control.java" },
        { include: "#record-pattern-components" },
      ],
    };
    // A record pattern nests, so its components get these patterns too.
    grammar.repository["record-pattern-components"] = {
      patterns: [
        { match: "\\b(var)\\b", name: "storage.type.local.java" },
        { match: "\\b_\\b", name: "variable.language.wildcard.java" },
        { include: "#record-pattern" },
        { include: "#code" },
      ],
    };
    grammar.repository["record-pattern"] = {
      begin: "\\b([A-Z][\\w$]*)\\s*(\\()",
      beginCaptures: {
        1: { name: "storage.type.java" },
        2: { name: "punctuation.bracket.round.java" },
      },
      end: "\\)",
      endCaptures: { 0: { name: "punctuation.bracket.round.java" } },
      name: "meta.record-pattern.java",
      patterns: [{ include: "#record-pattern-components" }],
    };
    // `o instanceof Pair(var a, var b)` (JEP 440) takes a record pattern too.
    grammar.repository["instanceof-record-pattern"] = {
      begin: "\\b(instanceof)\\b(?=\\s+[A-Z][\\w$]*\\s*\\()",
      beginCaptures: { 1: { name: "keyword.operator.instanceof.java" } },
      end: "(?<=\\))",
      patterns: [{ include: "#record-pattern" }],
    };
    grammar.repository.code.patterns.unshift(
      { include: "#case-label" },
      { include: "#instanceof-record-pattern" },
    );
  },
  kotlin(grammar) {
    // `generic-parameter-list` includes `#built-in-types`, which upstream
    // defines inside `types`, out of its reach, so type arguments such as
    // `List<Int>` lose the built-in color. Hoisting it reaches both users.
    const types = grammar.repository?.types;
    const builtIn = types?.repository?.["built-in-types"];
    if (!builtIn || grammar.repository["built-in-types"]) {
      throw new Error("kotlin: built-in-types is no longer nested in types alone");
    }
    grammar.repository["built-in-types"] = builtIn;
    delete types.repository;

    // `object-literal` includes `#annotation`, a name the grammar never
    // defines; the rule is `annotations`.
    const objectRule = grammar.repository["object-literal"]?.patterns?.[0]?.patterns?.[0];
    if (objectRule?.include !== "#annotation") {
      throw new Error("kotlin: object-literal no longer includes #annotation");
    }
    objectRule.include = "#annotations";

    // The open-ended range `0..<n` (Kotlin 1.9) is one operator; upstream
    // splits it into `..` and a comparison.
    const range = grammar.repository.operators?.patterns?.find(
      (rule) => rule.name === "keyword.operator.range.kotlin",
    );
    if (range?.match !== "(\\.\\.)") {
      throw new Error("kotlin: the range operator rule changed upstream");
    }
    range.match = "(\\.\\.<|\\.\\.)";

    // Context parameters (Kotlin 2.2): `context(logger: Logger)` opens a
    // declaration. It is a soft keyword, so only a `context(` that starts its
    // line is taken for one, never a call to a function named context.
    const keywords = grammar.repository.keywords?.patterns;
    if (!Array.isArray(keywords)) {
      throw new Error("kotlin: the keywords rule changed upstream");
    }
    keywords.unshift({
      match: "^\\s*(context)(?=\\s*\\()",
      captures: { 1: { name: "storage.modifier.kotlin" } },
    });

    // `reified` type parameters: upstream's generic rule only opens on an
    // uppercase name, `*`, `in` or `out`, so `<reified T>` became the
    // function's name.
    const generic = grammar.repository.generic?.patterns?.[0];
    const genericBegin = "(?=\\<(?:[A-Z_]|\\*|in|out))";
    const parameters = grammar.repository.generic?.repository?.["generic-parameter-list"]?.patterns;
    if (generic?.begin !== genericBegin || !Array.isArray(parameters)) {
      throw new Error("kotlin: the generic rule changed upstream");
    }
    generic.begin = "(?=\\<(?:[A-Z_]|\\*|in\\b|out\\b|reified\\b|@))";
    parameters.unshift({ match: "\\b(reified)\\b", name: "storage.modifier.kotlin" });

    // Multi-dollar interpolation (Kotlin 2.2): in `$$"..."` only `$$name` and
    // `$${...}` interpolate, and a single `$` is literal. Two and three
    // dollars are matched, longest first.
    const string = grammar.repository.literals?.repository?.string;
    const escapes = string?.repository?.["string-content"]?.patterns?.slice(0, 2);
    if (!Array.isArray(string?.patterns) || escapes?.length !== 2) {
      throw new Error("kotlin: the string rule changed upstream");
    }
    const multiDollar = [];
    for (const count of [3, 2]) {
      const dollars = "\\$".repeat(count);
      const templates = [
        {
          begin: `${dollars}(\\{)`,
          beginCaptures: { 1: { name: "punctuation.section.block.begin.kotlin" } },
          end: "\\}",
          endCaptures: { 0: { name: "punctuation.section.block.end.kotlin" } },
          name: "entity.string.template.element.kotlin",
          patterns: [{ include: "#code" }],
        },
        { match: `${dollars}[a-zA-Z_]\\w*`, name: "entity.string.template.element.kotlin" },
      ];
      multiDollar.push(
        {
          begin: `${dollars}"""`,
          beginCaptures: { 0: { name: "punctuation.definition.string.begin.kotlin" } },
          end: '"""(?!")',
          endCaptures: { 0: { name: "punctuation.definition.string.end.kotlin" } },
          name: "string.quoted.triple.kotlin",
          patterns: templates,
        },
        {
          begin: `${dollars}"`,
          beginCaptures: { 0: { name: "punctuation.definition.string.begin.kotlin" } },
          end: '"',
          endCaptures: { 0: { name: "punctuation.definition.string.end.kotlin" } },
          name: "string.quoted.double.kotlin",
          patterns: [...escapes, ...templates],
        },
      );
    }
    string.patterns.unshift(...multiDollar);
  },
};

function rename(grammar, source) {
  const { scopeName: _scope, name: _name, ...rest } = grammar;
  return {
    information_for_contributors: [
      `Generated by scripts/derive-textmate.mjs from ${source.repository} at ${source.commit}, ${source.path}.`,
      `Licensed under ${source.license}; see ${source.license_file}${source.notice_file ? ` and ${source.notice_file}` : ""}.`,
      `Changed from upstream: ${source.changes.join("; ")}.`,
      "Edit textmate/sources.toml or the script, never this file.",
    ],
    name: source.name,
    scopeName: source.scope,
    ...rest,
  };
}

const sources = await readToml("textmate/sources.toml");
const report = new Report("derive-textmate");

for (const [language, source] of Object.entries(sources.grammars)) {
  const grammar = await fetchUpstream(source);
  changes[language](grammar);
  const derived = `${JSON.stringify(rename(grammar, source), null, 2)}\n`;
  const output = join(root, source.output);
  if (check) {
    const committed = await readFile(output, "utf8").catch(() => "");
    if (committed !== derived) {
      report.fail(
        `${source.output} differs from what ${source.repository} at ${source.commit} derives; run npm run derive`,
      );
    }
  } else {
    await writeFile(output, derived);
    console.log(`derive-textmate: wrote ${source.output}`);
  }
}

report.finish(
  check
    ? "every TextMate grammar matches its upstream commit"
    : "derived every grammar",
);
