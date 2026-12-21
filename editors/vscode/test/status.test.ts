// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { IndexingTracker, statusFor } from "../src/status.ts";

describe("the language status item (REQ-0901)", () => {
  it("shows a busy item while the server starts", () => {
    expect(statusFor("starting")).toMatchObject({
      text: "Vlie: Starting",
      busy: true,
      severity: "information",
    });
  });

  it("shows ready once the server runs", () => {
    expect(statusFor("ready")).toMatchObject({
      text: "Vlie: Ready",
      busy: false,
      severity: "information",
    });
  });

  it("shows stopped after a requested stop", () => {
    expect(statusFor("stopped")).toMatchObject({
      text: "Vlie: Stopped",
      busy: false,
      severity: "information",
    });
  });

  it("shows an error when the server failed", () => {
    expect(statusFor("failed")).toMatchObject({
      text: "Vlie: Error",
      busy: false,
      severity: "error",
    });
  });
});

describe("indexing in the status item (BUG-0862, REQ-0901)", () => {
  it("shows a busy indexing item with the server's progress message", () => {
    expect(statusFor("indexing", "Indexing: 40/114 files")).toMatchObject({
      text: "Vlie: Indexing",
      detail: "Indexing: 40/114 files",
      busy: true,
      severity: "information",
    });
  });

  it("turns the server's Indexing progress into indexing, and its end into ready", () => {
    const tracker = new IndexingTracker();
    expect(tracker.update("t1", { kind: "begin", title: "Indexing" })).toEqual({
      state: "indexing",
    });
    expect(tracker.update("t1", { kind: "report", message: "Indexing: 40/114 files" })).toEqual({
      state: "indexing",
      message: "Indexing: 40/114 files",
    });
    expect(tracker.update("t1", { kind: "end", message: "Indexed 114 files" })).toEqual({
      state: "ready",
    });
  });

  it("ignores every other progress, such as a sync's", () => {
    const tracker = new IndexingTracker();
    expect(tracker.update("s1", { kind: "begin", title: "Syncing" })).toBeUndefined();
    expect(tracker.update("s1", { kind: "end" })).toBeUndefined();
  });

  it("stays indexing when a reload supersedes one indexing with the next", () => {
    const tracker = new IndexingTracker();
    tracker.update("t1", { kind: "begin", title: "Indexing" });
    tracker.update("t2", { kind: "begin", title: "Indexing" });
    expect(tracker.update("t1", { kind: "end", message: "Superseded" })).toEqual({
      state: "indexing",
    });
    expect(tracker.update("t2", { kind: "end", message: "Indexed 114 files" })).toEqual({
      state: "ready",
    });
  });
});
