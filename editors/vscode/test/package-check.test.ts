// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { packageProblems } from "../scripts/check-package.ts";

const clean = ["extension/package.json", "extension/dist/extension.js", "extension/server/vlie"];

describe("the package check (REQ-0926)", () => {
  it("passes a package with the client and the server only", () => {
    expect(packageProblems(clean, {})).toEqual([]);
  });

  it("fails on a .jar", () => {
    expect(packageProblems([...clean, "extension/lib/debugger.jar"], {})).toEqual([
      "extension/lib/debugger.jar is a Java archive",
    ]);
  });

  it("fails on a bundled Java runtime", () => {
    expect(packageProblems([...clean, "extension/jre/bin/java"], {})).toHaveLength(1);
    expect(packageProblems([...clean, "extension/jdk/bin/java.exe"], {})).toHaveLength(1);
  });

  it("fails on an extension dependency or an extension pack", () => {
    expect(
      packageProblems(clean, { extensionDependencies: ["vscjava.vscode-java-debug"] }),
    ).toEqual(["package.json declares extensionDependencies"]);
    expect(packageProblems(clean, { extensionPack: ["redhat.java"] })).toEqual([
      "package.json declares extensionPack",
    ]);
  });
});
