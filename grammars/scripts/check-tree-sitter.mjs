// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// For each pin in tree-sitter/pins.toml: fetches exactly that commit from the
// upstream repository, which fails when the commit doesn't exist there; runs
// `tree-sitter generate` and, where upstream ships a test corpus,
// `tree-sitter test`; then parses every file of corpus/<language> and fails
// on any ERROR or MISSING node. Grammars are fetched into a temporary
// directory, never into this repository.
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { Report, readToml, root } from "./lib.mjs";

const EXTENSIONS = { java: [".java"], kotlin: [".kt", ".kts"] };
const treeSitter = join(root, "node_modules", ".bin", "tree-sitter");
// Limits the time of a download and tries it again.
const attempt = join(root, "..", "tools", "attempt.sh");

const pins = await readToml("tree-sitter/pins.toml");
const report = new Report("check-tree-sitter");
const work = mkdtempSync(join(tmpdir(), "vlie-grammars-"));

function run(label, command, args, cwd) {
  console.log(`$ (${label}) ${command} ${args.join(" ")}`);
  const result = spawnSync(command, args, { cwd, stdio: "inherit" });
  if (result.status !== 0) {
    report.fail(`${label}: ${command} ${args.join(" ")} exited ${result.status ?? result.signal}`);
    return false;
  }
  return true;
}

try {
  for (const [language, pin] of Object.entries(pins.grammars)) {
    if (!/^[0-9a-f]{40}$/.test(pin.commit)) {
      report.fail(`${language}: commit ${pin.commit} isn't a full 40-character SHA`);
      continue;
    }
    if (!existsSync(join(root, pin.license_file))) {
      report.fail(`${language}: ${pin.license_file} is missing`);
    }
    const checkout = join(work, language);
    const ok =
      run(language, "git", ["init", "--quiet", checkout], root) &&
      run(language, "git", ["remote", "add", "origin", pin.repository], checkout) &&
      run(
        language,
        attempt,
        [`${language} grammar`, "git", "fetch", "--quiet", "--depth", "1", "origin", pin.commit],
        checkout,
      ) &&
      run(language, "git", ["checkout", "--quiet", "--detach", pin.commit], checkout);
    if (!ok) continue;

    if (!run(language, treeSitter, ["generate"], checkout)) continue;

    if (existsSync(join(checkout, "test", "corpus"))) {
      run(language, treeSitter, ["test"], checkout);
    } else {
      console.log(`(${language}) upstream ships no test/corpus; tree-sitter test skipped`);
    }

    const known = new Set((pin.known_failures ?? []).map((failure) => failure.file));
    const directory = join(root, "corpus", language);
    const files = readdirSync(directory)
      .filter((name) => EXTENSIONS[language].some((extension) => name.endsWith(extension)))
      .sort()
      .map((name) => `corpus/${language}/${name}`);
    for (const file of known) {
      if (!files.includes(file)) {
        report.fail(`${language}: known failure ${file} isn't in corpus/${language}`);
      }
    }
    const expectedToParse = files.filter((file) => !known.has(file));
    if (expectedToParse.length === 0) {
      report.fail(`${language}: corpus/${language} holds no file expected to parse`);
      continue;
    }
    // `parse` exits nonzero when any file has an ERROR or MISSING node, and
    // `--quiet` prints only those files.
    run(language, treeSitter, ["parse", "--quiet", "--grammar-path", checkout, ...expectedToParse], root);
    for (const file of known) {
      const result = spawnSync(treeSitter, ["parse", "--quiet", "--grammar-path", checkout, file], {
        cwd: root,
        encoding: "utf8",
      });
      if (result.status === 0) {
        report.fail(
          `${language}: ${file} now parses at ${pin.commit}; remove it from known_failures in tree-sitter/pins.toml`,
        );
      } else {
        console.log(`(${language}) ${file} still fails, as known_failures records: ${result.stdout.trim()}`);
      }
    }
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}

report.finish(
  `${Object.keys(pins.grammars).length} pins resolve, generate, pass upstream's tests and parse the corpus`,
);
