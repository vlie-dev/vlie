// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { spawnSync } from "node:child_process";

function check(cwd, tool, input) {
  if (!["edit", "write", "apply_patch", "patch"].includes(tool)) return "";
  const result = spawnSync("vlie", ["agent", "hook"], {
    cwd,
    input: JSON.stringify({ cwd, tool_name: tool, tool_input: input }),
    encoding: "utf8",
    timeout: 2000,
  });
  return result.status === 0 ? result.stdout : "";
}

export default {
  id: "vlie-check",
  async setup(ctx) {
    await ctx.tool.hook("execute.after", (event) => {
      if (event.status !== "completed") return;
      const diagnostics = check(
        event.directory ?? ctx.location.directory,
        event.tool,
        event.input,
      );
      if (!diagnostics) return;
      const content = event.result.content;
      if (typeof content === "string") {
        event.result = {
          ...event.result,
          content: `${content}\n${diagnostics}`,
        };
      } else if (Array.isArray(content)) {
        event.result = {
          ...event.result,
          content: [...content, { type: "text", text: diagnostics }],
        };
      }
    });
  },
  async server({ directory }) {
    return {
      "tool.execute.after": async (input, output) => {
        const diagnostics = check(directory, input.tool, input.args);
        if (diagnostics) output.output += `\n${diagnostics}`;
      },
    };
  },
};
