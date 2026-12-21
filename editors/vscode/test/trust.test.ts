// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { adjustSettings, isSyncPrompt, syncPromptAnswer } from "../src/trust.ts";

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
