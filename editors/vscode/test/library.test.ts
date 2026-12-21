// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { protocolUri } from "../src/library.ts";

describe("the URI the client sends for a library class (BUG-0860, REQ-0916)", () => {
  it("restores the empty authority VS Code drops from a vlie-lib URI", () => {
    expect(protocolUri("vlie-lib:/422860ed/java/util/Properties.java")).toBe(
      "vlie-lib:///422860ed/java/util/Properties.java",
    );
  });

  it("leaves a vlie-lib URI that already has it alone", () => {
    expect(protocolUri("vlie-lib:///jdk/java/util/List.java")).toBe(
      "vlie-lib:///jdk/java/util/List.java",
    );
  });

  it("leaves every other URI alone", () => {
    expect(protocolUri("file:///w/A.java")).toBe("file:///w/A.java");
    expect(protocolUri("vlie-debug:/syntaxTree/A.java.txt")).toBe(
      "vlie-debug:/syntaxTree/A.java.txt",
    );
  });
});
