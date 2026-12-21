// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Fails when the package bundles a Java runtime, a .jar or another extension
// (REQ-0926). Run with no arguments, it lists the package `vsce` would build.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

interface Manifest {
  extensionDependencies?: string[];
  extensionPack?: string[];
}

/** Each reason the file list or the manifest breaks REQ-0926. */
export function packageProblems(files: string[], manifest: Manifest): string[] {
  const problems: string[] = [];
  for (const file of files) {
    if (file.toLowerCase().endsWith(".jar")) {
      problems.push(`${file} is a Java archive`);
    } else if (/(^|\/)(jre|jdk)[^/]*\/bin\/java(\.exe)?$/i.test(file)) {
      problems.push(`${file} is a Java runtime`);
    }
  }
  if (manifest.extensionDependencies?.length) {
    problems.push("package.json declares extensionDependencies");
  }
  if (manifest.extensionPack?.length) {
    problems.push("package.json declares extensionPack");
  }
  return problems;
}

if (import.meta.main) {
  const root = resolve(import.meta.dirname, "..");
  const listed = execFileSync("npm", ["exec", "--", "vsce", "ls", "--no-dependencies"], {
    cwd: root,
    encoding: "utf8",
  });
  const manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as Manifest;
  const problems = packageProblems(listed.split("\n").filter(Boolean), manifest);
  if (problems.length > 0) {
    console.error(problems.join("\n"));
    process.exit(1);
  }
}
