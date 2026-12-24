// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it, vi } from "vitest";
import { closedHandler, missingServerMessage, releaseUrl } from "../src/messages.ts";

describe("the missing-binary error (REQ-0927)", () => {
  it("names each place looked and the release page of the extension's version", () => {
    const message = missingServerMessage(
      [
        { source: "setting", path: "/opt/vlie", reason: "doesn't run" },
        { source: "bundled", path: "/ext/server/vlie", reason: "doesn't run" },
        { source: "path", path: "/usr/bin/vlie", reason: "doesn't print `vlie <version>`" },
      ],
      "0.2.0",
    );
    expect(message).toContain("/opt/vlie");
    expect(message).toContain("/ext/server/vlie");
    expect(message).toContain("`vlie` on PATH");
    expect(message).toContain(releaseUrl("0.2.0"));
  });

  it("reports the missing engine when a client on PATH prints a valid version", () => {
    const message = missingServerMessage(
      [{ source: "path", path: "/usr/bin/vlie", reason: "has no sibling engine" }],
      "0.2.0",
    );
    expect(message).toContain("`vlie` on PATH (a client is missing its sibling `vlied`)");
    expect(message).not.toContain("doesn't print");
  });

  it("reports both causes when clients on PATH fail for different reasons", () => {
    const message = missingServerMessage(
      [
        { source: "path", path: "/usr/bin/vlie", reason: "has no sibling engine" },
        { source: "path", path: "/usr/local/bin/vlie", reason: "doesn't print `vlie <version>`" },
      ],
      "0.2.0",
    );
    expect(message).toContain("missing its sibling `vlied`");
    expect(message).toContain("doesn't print `vlie <version>`");
    expect(message.match(/`vlie` on PATH/g)).toHaveLength(1);
  });

  it("links the release tagged with the extension's own version", () => {
    expect(releaseUrl("0.2.0")).toBe("https://github.com/vlie-dev/vlie/releases/tag/v0.2.0");
  });
});

describe("the server exit (REQ-0928)", () => {
  it("never restarts the server and reports the exit once", () => {
    const onExit = vi.fn();
    const handler = closedHandler({ doNotRestart: "DO_NOT_RESTART" }, onExit);
    expect(handler()).toEqual({ action: "DO_NOT_RESTART", handled: true });
    expect(onExit).toHaveBeenCalledTimes(1);
  });
});

describe("the missing-binary error with a long PATH (BUG-0861, REQ-0927)", () => {
  const tried = [
    { source: "setting" as const, path: "/opt/vlie", reason: "doesn't run" as const },
    { source: "bundled" as const, path: "/ext/server/vlie", reason: "doesn't run" as const },
    ...Array.from({ length: 60 }, (_, i) => ({
      source: "path" as const,
      path: `/dir${i}/vlie`,
      reason: "doesn't run" as const,
    })),
  ];
  const message = missingServerMessage(tried, "0.2.0");

  it("names the path setting and the bundled binary", () => {
    expect(message).toContain("/opt/vlie");
    expect(message).toContain("/ext/server/vlie");
  });

  it("names vlie on PATH once and lists none of its directories", () => {
    expect(message).toContain("`vlie` on PATH");
    expect(message).not.toContain("/dir0/vlie");
    expect(message).not.toContain("/dir59/vlie");
  });

  it("keeps the release page and the path setting hint", () => {
    expect(message).toContain(releaseUrl("0.2.0"));
    expect(message).toContain("vlie.server.path");
  });
});
