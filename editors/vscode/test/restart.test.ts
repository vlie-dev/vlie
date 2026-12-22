// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it, vi } from "vitest";
import { stopForRestart } from "../src/restart.ts";

describe("stopping the server ahead of a restart (REQ-0928)", () => {
  it("resolves without a report when the server stops", async () => {
    const report = vi.fn();
    await stopForRestart({ stop: () => Promise.resolve() }, report);
    expect(report).not.toHaveBeenCalled();
  });

  it("reports a shutdown timeout and resolves so the replacement starts", async () => {
    const report = vi.fn();
    const stop = () => Promise.reject(new Error("Stopping the server timed out"));
    await expect(stopForRestart({ stop }, report)).resolves.toBeUndefined();
    expect(report).toHaveBeenCalledTimes(1);
    expect(report.mock.calls[0]![0]).toContain("Stopping the server timed out");
  });

  it("reports a rejection that is not an Error", async () => {
    const report = vi.fn();
    const stop = () => (Promise.reject as (reason: unknown) => Promise<void>)("gone");
    await stopForRestart({ stop }, report);
    expect(report.mock.calls[0]![0]).toContain("gone");
  });
});
