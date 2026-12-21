// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it, vi } from "vitest";
import { executeCommandMiddleware } from "../src/references.ts";

const converter = {
  asUri: (value: string) => `uri:${value}`,
  asPosition: (value: { line: number; character: number }) =>
    `pos:${value.line}:${value.character}`,
  asLocations: (values: { uri: string }[]) => values.map((v) => `loc:${v.uri}`),
};

describe("the vlie.showReferences middleware (REQ-0904)", () => {
  it("opens the references view on the given locations without sending the command to the server", async () => {
    const show = vi.fn(() => Promise.resolve());
    const next = vi.fn();
    const middleware = executeCommandMiddleware(converter, show);

    await middleware(
      "vlie.showReferences",
      ["file:///a.java", { line: 3, character: 7 }, [{ uri: "file:///b.java" }]],
      next,
    );

    expect(show).toHaveBeenCalledWith("uri:file:///a.java", "pos:3:7", ["loc:file:///b.java"]);
    expect(next).not.toHaveBeenCalled();
  });

  it("passes every other command to the server unchanged", async () => {
    const show = vi.fn(() => Promise.resolve());
    const next = vi.fn(() => Promise.resolve("done"));
    const middleware = executeCommandMiddleware(converter, show);

    await expect(middleware("vlie.sync", ["file:///a.java"], next)).resolves.toBe("done");
    expect(next).toHaveBeenCalledWith("vlie.sync", ["file:///a.java"]);
    expect(show).not.toHaveBeenCalled();
  });

  it("rejects showReferences arguments of the wrong shape without calling the server", async () => {
    const show = vi.fn(() => Promise.resolve());
    const next = vi.fn();
    const middleware = executeCommandMiddleware(converter, show);

    await expect(middleware("vlie.showReferences", ["file:///a.java"], next)).rejects.toThrow(
      /vlie.showReferences/,
    );
    expect(next).not.toHaveBeenCalled();
    expect(show).not.toHaveBeenCalled();
  });
});
