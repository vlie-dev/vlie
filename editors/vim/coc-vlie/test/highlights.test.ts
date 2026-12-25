// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, it } from "vitest";
import {
  highlighter,
  links,
  MODIFIER_GROUPS,
  TOKEN_MODIFIERS,
  TOKEN_TYPES,
} from "../src/highlights.ts";

const bits = (...names: string[]) =>
  names.reduce((all, name) => all | (1 << TOKEN_MODIFIERS.indexOf(name)), 0);
const token = (type: string, ...names: string[]) => [
  0,
  0,
  1,
  TOKEN_TYPES.indexOf(type),
  bits(...names),
];

describe("semantic token highlight groups", () => {
  it("links every Vlie modifier alone", () => {
    for (const [modifier, group] of MODIFIER_GROUPS) {
      const part = modifier.charAt(0).toUpperCase() + modifier.slice(1);
      expect(links(token("variable", modifier), new Set())).toEqual([
        `hi default link CocSemTypeModVariable${part} ${group}`,
      ]);
    }
  });

  it("names a group after all the modifiers, once", () => {
    const seen = new Set<string>();
    const data = [...token("parameter", "smartCast", "readonly"), ...token("variable", "readonly")];
    expect(links(data, seen)).toEqual([
      "hi default link CocSemTypeModParameterReadonlySmartCast Special",
    ]);
    expect(links(data, seen)).toEqual([]);
  });

  it("reads results and the data edits insert", async () => {
    const commands: string[] = [];
    const highlight = highlighter((command) => commands.push(command));
    const full = { data: token("property", "mutable") };
    await expect(highlight(Promise.resolve(full))).resolves.toBe(full);
    await highlight({ edits: [{ data: token("method", "platformType") }, {}] });
    await highlight(null);
    expect(commands).toHaveLength(2);
  });
});
