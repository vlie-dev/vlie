// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it, vi } from "vitest";
import { retireClient, type Retirable } from "../src/restart.ts";

function fake(overrides: Partial<Retirable> = {}, calls: string[] = []): Retirable {
  return {
    starting: () => false,
    start: () => {
      calls.push("start");
      return Promise.resolve();
    },
    stop: () => {
      calls.push("stop");
      return Promise.resolve();
    },
    dispose: () => {
      calls.push("dispose");
      return Promise.resolve();
    },
    ...overrides,
  };
}

describe("retiring a client ahead of its replacement (REQ-0928)", () => {
  it("stops then disposes a running client without a report", async () => {
    const calls: string[] = [];
    const report = vi.fn();
    await retireClient(fake({}, calls), report);
    expect(calls).toEqual(["stop", "dispose"]);
    expect(report).not.toHaveBeenCalled();
  });

  it("reports a shutdown timeout and still disposes, so the replacement starts", async () => {
    const calls: string[] = [];
    const report = vi.fn();
    const stop = () => {
      calls.push("stop");
      return Promise.reject(new Error("Stopping the server timed out"));
    };
    await expect(retireClient(fake({ stop }, calls), report)).resolves.toBeUndefined();
    expect(calls).toEqual(["stop", "dispose"]);
    expect(report).toHaveBeenCalledTimes(1);
    expect(report.mock.calls[0]![0]).toContain("Stopping the server timed out");
  });

  it("lets a start in flight settle before it stops the client", async () => {
    const calls: string[] = [];
    let initialized!: () => void;
    const start = () =>
      new Promise<void>((resolve) => {
        initialized = () => {
          calls.push("initialized");
          resolve();
        };
      });
    const retiring = retireClient(fake({ starting: () => true, start }, calls), vi.fn());
    await Promise.resolve();
    expect(calls).toEqual([]);
    initialized();
    await retiring;
    expect(calls).toEqual(["initialized", "stop", "dispose"]);
  });

  it("reports a start that fails and still stops the client", async () => {
    const calls: string[] = [];
    const report = vi.fn();
    const start = () => Promise.reject(new Error("initialize failed"));
    await retireClient(fake({ starting: () => true, start }, calls), report);
    expect(calls).toEqual(["stop", "dispose"]);
    expect(report.mock.calls[0]![0]).toContain("initialize failed");
  });

  it("reports a failed dispose", async () => {
    const report = vi.fn();
    const dispose = () => Promise.reject(new Error("disposing"));
    await retireClient(fake({ dispose }), report);
    expect(report.mock.calls[0]![0]).toContain("disposing");
  });

  it("reports a rejection that is not an Error", async () => {
    const report = vi.fn();
    const stop = () => (Promise.reject as (reason: unknown) => Promise<void>)("gone");
    await retireClient(fake({ stop }), report);
    expect(report.mock.calls[0]![0]).toContain("gone");
  });
});
