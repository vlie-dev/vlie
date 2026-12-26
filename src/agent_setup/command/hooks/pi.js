// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { spawnSync } from "node:child_process";

export default function (pi) {
  pi.on("tool_result", (event, ctx) => {
    if (event.isError || !["edit", "write"].includes(event.toolName)) return;
    const result = spawnSync("vlie", ["agent", "hook"], {
      cwd: ctx.cwd,
      input: JSON.stringify({ cwd: ctx.cwd, tool_input: event.input }),
      encoding: "utf8",
      timeout: 2000,
    });
    if (result.status === 0 && result.stdout) {
      return {
        content: [...event.content, { type: "text", text: result.stdout }],
      };
    }
  });
}
