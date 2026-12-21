// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import {
  DEBUG_VIEWS,
  advertisedRequests,
  debugText,
  unknownDocumentMessage,
} from "../src/debug.ts";

describe("which debug views are offered (REQ-0925)", () => {
  it("reads the requests the server lists under experimental.vlie.requests", () => {
    const result = {
      capabilities: { experimental: { vlie: { requests: ["vlie/syntaxTree", "vlie/metrics"] } } },
    };
    expect([...advertisedRequests(result)].sort()).toEqual(["vlie/metrics", "vlie/syntaxTree"]);
  });

  it("offers nothing for a server that lists no requests", () => {
    expect(advertisedRequests({ capabilities: {} }).size).toBe(0);
    expect(advertisedRequests(undefined).size).toBe(0);
  });

  it("gives each view a context key named after its request", () => {
    expect(DEBUG_VIEWS.map((v) => [v.request, v.contextKey])).toEqual([
      ["vlie/syntaxTree", "vlie.request.syntaxTree"],
      ["vlie/itemTree", "vlie.request.itemTree"],
      ["vlie/metrics", "vlie.request.metrics"],
    ]);
  });
});

describe("what a debug view holds (REQ-0925)", () => {
  it("holds a tree exactly as the server wrote it", () => {
    expect(debugText("vlie/syntaxTree", "SOURCE_FILE 0..10\n  CLASS 0..10\n")).toBe(
      "SOURCE_FILE 0..10\n  CLASS 0..10\n",
    );
  });

  it("holds the metrics as indented JSON", () => {
    expect(debugText("vlie/metrics", { availability: "FullSemantic", files: 2 })).toBe(
      '{\n  "availability": "FullSemantic",\n  "files": 2\n}',
    );
  });
});

describe("a tree request for a document the server doesn't hold (REQ-0933)", () => {
  it("says the server doesn't hold the file, naming it", () => {
    expect(unknownDocumentMessage("Unknown.java")).toBe(
      "The Vlie server doesn't hold Unknown.java, so it has no tree for it.",
    );
  });
});
