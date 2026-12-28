// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import {
  SYNC_EXPLANATION,
  adjustSettings,
  answerSyncPrompt,
  isSyncPrompt,
  syncConfirmation,
  syncPromptAnswer,
} from "../src/trust.ts";

const section = { telemetry: true, sync: "automatic", inlayHints: { types: true } };
const open = { trusted: true, syncExplained: true, telemetry: true };

describe("what the server reads in Restricted Mode (REQ-0912)", () => {
  it("passes the user's settings through in a trusted workspace once sync was explained", () => {
    expect(adjustSettings(section, open)).toEqual(section);
  });

  it("answers vlie.sync as ask while the workspace is untrusted", () => {
    expect(adjustSettings(section, { ...open, trusted: false })).toMatchObject({ sync: "ask" });
  });

  it("answers vlie.sync as ask until the first sync was explained (REQ-0921)", () => {
    expect(adjustSettings(section, { ...open, syncExplained: false })).toMatchObject({
      sync: "ask",
    });
  });

  it("leaves a value that isn't the vlie section alone", () => {
    expect(adjustSettings(null, { ...open, trusted: false })).toBeNull();
  });
});

describe("the server's telemetry (REQ-0922)", () => {
  it("answers vlie.telemetry as false while VS Code's telemetry is off", () => {
    expect(adjustSettings(section, { ...open, telemetry: false })).toMatchObject({
      telemetry: false,
    });
  });
});

describe("the server's sync prompt (REQ-0913)", () => {
  const prompt = {
    type: 3,
    message: "build.gradle.kts changed. Sync the project model?",
    actions: [{ title: "Sync" }, { title: "Not now" }],
  };

  it("is recognized by the action titles SPC-0880 states", () => {
    expect(isSyncPrompt(prompt)).toBe(true);
    expect(isSyncPrompt({ ...prompt, actions: [{ title: "Sync" }] })).toBe(false);
    expect(isSyncPrompt({ ...prompt, actions: [{ title: "OK" }, { title: "Not now" }] })).toBe(
      false,
    );
  });

  it("is answered with no choice in an untrusted workspace, so no sync runs", () => {
    expect(syncPromptAnswer({ trusted: false, syncExplained: true })).toBe("refuse");
  });

  it("needs the first-sync explanation in a trusted workspace that hasn't seen it (REQ-0921)", () => {
    expect(syncPromptAnswer({ trusted: true, syncExplained: false })).toBe("explain");
  });

  it("goes to the user in a trusted workspace that has seen the explanation", () => {
    expect(syncPromptAnswer({ trusted: true, syncExplained: true })).toBe("ask");
  });
});

describe("the first-sync confirmation (REQ-0921)", () => {
  const unexplained = { trusted: true, syncExplained: false };
  const offer = (folder: string) => ({
    message: `${folder} has not been synced; its dependencies are unknown.`,
    actions: [{ title: "Sync" }, { title: "Not now" }],
  });

  it("is the explanation alone for a sync command", () => {
    expect(syncConfirmation()).toEqual({ message: SYNC_EXPLANATION });
  });

  it("explains what sync runs and writes without claiming Maven installs into ~/.m2", () => {
    expect(SYNC_EXPLANATION).not.toMatch(/installs/i);
    expect(SYNC_EXPLANATION).not.toContain("~/.m2");
    expect(SYNC_EXPLANATION).toMatch(/JDK/);
    expect(SYNC_EXPLANATION).toMatch(/Maven or Gradle/);
    expect(SYNC_EXPLANATION).toMatch(/dependencies/i);
    expect(SYNC_EXPLANATION).toMatch(/cache/i);
    expect(SYNC_EXPLANATION).toMatch(/compile/i);
  });

  it("names each offered folder and applies the choice to that folder", async () => {
    const shown: unknown[] = [];
    const ui = {
      refuse: () => {},
      confirm: (confirmation: { message: string; detail?: string }) => {
        shown.push(confirmation);
        return Promise.resolve(confirmation.message.startsWith("/w/b "));
      },
      ask: () => Promise.resolve(null),
    };
    const answers = await Promise.all(
      ["/w/a", "/w/b"].map((folder) => answerSyncPrompt(offer(folder), unexplained, ui)),
    );
    expect(answers).toEqual([{ title: "Not now" }, { title: "Sync" }]);
    expect(shown).toEqual(
      ["/w/a", "/w/b"].map((folder) => ({
        message: offer(folder).message,
        detail: SYNC_EXPLANATION,
      })),
    );
  });
});
