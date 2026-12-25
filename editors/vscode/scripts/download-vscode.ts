// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Downloads the Visual Studio Code release the editor tests run in.
import { setTimeout as sleep } from "node:timers/promises";
import { downloadAndUnzipVSCode } from "@vscode/test-electron";

// The oldest release `engines.vscode` accepts.
export const VSCODE_VERSION = "1.91.0";

const ATTEMPTS = 3;

// Returns the path of the downloaded executable. @vscode/test-electron retries
// the archive but not the version lookup before it, so a network fault there
// gets two more attempts. One that lasts still fails the run.
export async function downloadVSCode(
  download: (version: string) => Promise<string> = downloadAndUnzipVSCode,
  wait: (milliseconds: number) => Promise<unknown> = sleep,
): Promise<string> {
  for (let attempt = 1; ; attempt++) {
    try {
      return await download(VSCODE_VERSION);
    } catch (error) {
      if (attempt === ATTEMPTS) throw error;
      console.warn(`Download attempt ${String(attempt)} of ${String(ATTEMPTS)} failed:`, error);
      await wait(attempt * 15_000);
    }
  }
}
