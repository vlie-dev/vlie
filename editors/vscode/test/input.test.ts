// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import { declareInput, inputBox } from "../src/input.ts";

describe("vlie/inputRequest", () => {
  it("declares the capability and keeps other experimental ones", () => {
    const capabilities: { experimental?: unknown } = { experimental: { other: true } };
    declareInput(capabilities);
    expect(capabilities.experimental).toEqual({ other: true, vlieInputRequest: true });
  });

  it("starts the input box with the default", () => {
    const params = { title: "Change", key: "name", label: "New name", kind: "text" as const };
    expect(inputBox({ ...params, default: "Old" })).toMatchObject({
      title: "Change",
      prompt: "New name",
      value: "Old",
    });
    expect(inputBox(params).value).toBe("");
  });
});
