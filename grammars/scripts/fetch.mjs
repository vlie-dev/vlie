// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Downloads for the scripts that read an upstream file.
import { setTimeout as sleep } from "node:timers/promises";

// The waits before each further attempt at a server that is briefly down.
const retryDelaysMs = [1000, 2000, 4000, 8000];

/**
 * The text at `url`. A network error, a 429 or a 5xx answer is tried again
 * after each of `delaysMs`; any other error status fails at once.
 */
export async function fetchText(url, delaysMs = retryDelaysMs) {
  for (let attempt = 0; ; attempt += 1) {
    let failure;
    try {
      const response = await fetch(url);
      if (response.ok) {
        return await response.text();
      }
      failure = new Error(`${url} answered ${response.status}`);
      if (response.status !== 429 && response.status < 500) {
        throw Object.assign(failure, { final: true });
      }
    } catch (error) {
      if (error.final) {
        throw error;
      }
      failure ??= new Error(`${url} could not be read`, { cause: error });
    }
    if (attempt >= delaysMs.length) {
      throw failure;
    }
    console.warn(`${failure.message}; trying again in ${delaysMs[attempt]} ms`);
    await sleep(delaysMs[attempt]);
  }
}
