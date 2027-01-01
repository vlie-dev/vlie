// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import type { PluginAPI } from "@ampcode/plugin";
import { spawnSync } from "node:child_process";

export default function (amp: PluginAPI) {
  amp.on("tool.result", (event) => {
    if (
      event.status !== "done" ||
      event.calledByPlugin ||
      !amp.system.workspaceRoot
    )
      return;
    const files = amp.helpers.filesModifiedByToolCall(event);
    if (!files?.length) return;
    const cwd = amp.helpers.filePathFromURI(amp.system.workspaceRoot);
    const paths = files.map((file) => amp.helpers.filePathFromURI(file));
    const result = spawnSync("vlie", ["agent", "hook"], {
      cwd,
      input: JSON.stringify({ cwd, paths, tool_input: event.input }),
      encoding: "utf8",
      timeout: 2000,
    });
    if (result.status !== 0 || !result.stdout) return;
    const previous = event.output;
    if (Array.isArray(previous)) {
      return {
        status: "done",
        output: [...previous, { type: "text", text: result.stdout }],
      };
    }
    const text =
      typeof previous === "string"
        ? previous
        : (JSON.stringify(previous) ?? "");
    return { status: "done", output: `${text}\n${result.stdout}` };
  });
}
