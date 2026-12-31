// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { afterAll } from "vitest";

/**
 * Builds the real dispatcher once, before the packaging tests start timing their commands, and
 * returns its path.
 */
export function useReleaseXtask(offline = false): string {
  const messages = execFileSync(
    "cargo",
    ["build", "--locked", "-p", "vlie-xtask", "--message-format=json"],
    { cwd: join(import.meta.dirname, "../../.."), encoding: "utf8" },
  );
  const executable = messages
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line) as { executable?: string; target?: { name: string } })
    .find((message) => message.executable && message.target?.name === "xtask")?.executable;
  if (!executable) {
    throw new Error("Cargo did not report the xtask executable");
  }

  // The packaging scripts retain their Cargo invocation. The fixture forwards
  // its arguments to the real, already built binary without acquiring Cargo locks.
  const directory = mkdtempSync(join(tmpdir(), "vlie-release-cargo-"));
  const oldPath = process.env.PATH;
  const quoted = "'" + executable.replaceAll("'", "'\\''") + "'";
  writeFileSync(
    join(directory, "cargo"),
    `#!/bin/sh
set -eu
test "$1 $2" = "--locked xtask"
${offline ? 'test "$CARGO_NET_OFFLINE" = true\n' : ""}shift 2
exec ${quoted} "$@"
`,
    { mode: 0o755 },
  );
  process.env.PATH = [directory, oldPath].join(delimiter);
  afterAll(() => {
    if (oldPath === undefined) delete process.env.PATH;
    else process.env.PATH = oldPath;
    rmSync(directory, { recursive: true, force: true });
  });
  return executable;
}
