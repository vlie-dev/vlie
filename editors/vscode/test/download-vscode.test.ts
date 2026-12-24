// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VSCODE_VERSION, downloadVSCode } from "../scripts/download-vscode.ts";

describe("the Visual Studio Code download of the editor tests", () => {
  beforeEach(() => {
    vi.spyOn(console, "warn").mockImplementation(() => undefined);
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("downloads the oldest release the extension supports", async () => {
    const manifest = JSON.parse(
      readFileSync(join(import.meta.dirname, "../package.json"), "utf8"),
    ) as { engines: { vscode: string } };
    expect(manifest.engines.vscode).toBe(`^${VSCODE_VERSION}`);

    const download = vi.fn((version: string) => Promise.resolve(`/vscode-${version}/code`));
    const wait = vi.fn(() => Promise.resolve());
    expect(await downloadVSCode(download, wait)).toBe(`/vscode-${VSCODE_VERSION}/code`);
    expect(download).toHaveBeenCalledTimes(1);
    expect(wait).not.toHaveBeenCalled();
  });

  it("tries again after a network fault", async () => {
    const download = vi
      .fn<(version: string) => Promise<string>>()
      .mockRejectedValueOnce(new Error("connect ETIMEDOUT"))
      .mockResolvedValue("/code");
    const wait = vi.fn<(milliseconds: number) => Promise<void>>().mockResolvedValue();
    expect(await downloadVSCode(download, wait)).toBe("/code");
    expect(download).toHaveBeenCalledTimes(2);
    expect(wait.mock.calls).toEqual([[15_000]]);
  });

  it("fails with the last error when the fault lasts", async () => {
    let attempt = 0;
    const download = vi.fn(() => Promise.reject(new Error(`fault ${String(++attempt)}`)));
    const wait = vi.fn<(milliseconds: number) => Promise<void>>().mockResolvedValue();
    await expect(downloadVSCode(download, wait)).rejects.toThrow("fault 3");
    expect(wait.mock.calls).toEqual([[15_000], [30_000]]);
  });
});
