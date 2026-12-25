// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Highlight groups for what the server's semantic token legend has beyond LSP
// 3.17 (SPC-0320). coc.nvim names a token's group after its type and all its
// modifiers joined, `CocSemTypeModVariableReadonlySmartCast`, so each
// combination is linked when the server first sends it. The links are default
// ones, which the user's own `:highlight` and color scheme override.

/**
 * The server's semantic token legend (SPC-0320), which the server registers
 * after `initialize`; `editor_legend.rs` fails when this copy differs.
 */
export const TOKEN_TYPES = [
  "namespace",
  "type",
  "class",
  "enum",
  "interface",
  "typeParameter",
  "parameter",
  "variable",
  "property",
  "enumMember",
  "function",
  "method",
  "keyword",
  "comment",
  "string",
  "number",
  "operator",
  "decorator",
  "label",
];
export const TOKEN_MODIFIERS = [
  "declaration",
  "definition",
  "readonly",
  "static",
  "deprecated",
  "abstract",
  "async",
  "modification",
  "documentation",
  "defaultLibrary",
  "smartCast",
  "mutable",
  "extension",
  "nullable",
  "platformType",
];

/** Each Vlie modifier with its group, the one that wins first. */
export const MODIFIER_GROUPS: readonly (readonly [string, string])[] = [
  ["smartCast", "Special"],
  ["mutable", "CocUnderline"],
  ["extension", "Function"],
  ["nullable", "CocItalic"],
  ["platformType", "CocItalic"],
];

/** The group of the `label` token type, which coc.nvim has no default for. */
export const LABEL_LINK = "hi default link CocSemTypeLabel Label";

/** coc.nvim's spelling of a name inside a highlight group. */
function part(name: string): string {
  return name.charAt(0).toUpperCase() + name.slice(1).replace(/[^0-9A-Za-z_]/g, "_");
}

/**
 * The commands that link the groups of the tokens in `data`, five numbers
 * each, that are not in `seen` yet, which they are added to.
 */
export function links(data: readonly number[], seen: Set<string>): string[] {
  const commands: string[] = [];
  for (let at = 0; at + 4 < data.length; at += 5) {
    const type = TOKEN_TYPES[data[at + 3] ?? 0];
    const bits = data[at + 4] ?? 0;
    const modifiers = TOKEN_MODIFIERS.filter((_, bit) => (bits & (1 << bit)) !== 0);
    const found = MODIFIER_GROUPS.find(([modifier]) => modifiers.includes(modifier));
    if (type === undefined || found === undefined) continue;
    const group = `CocSemTypeMod${part(type)}${modifiers.map(part).join("")}`;
    if (seen.has(group)) continue;
    seen.add(group);
    commands.push(`hi default link ${group} ${found[1]}`);
  }
  return commands;
}

/** A `full`, `range` or `full/delta` answer. */
export type TokensAnswer =
  { data?: readonly number[]; edits?: readonly { data?: readonly number[] }[] } | null | undefined;

/**
 * Passes each answer through once the groups of its tokens are linked with
 * `run`. The server's edits insert whole tokens, so an edit's data reads
 * like a result's.
 */
export function highlighter(run: (command: string) => void) {
  const seen = new Set<string>();
  return async <T>(answer: T): Promise<Awaited<T>> => {
    const result = (await answer) as TokensAnswer;
    const data = [result?.data, ...(result?.edits ?? []).map((edit) => edit.data)];
    for (const tokens of data) {
      for (const command of links(tokens ?? [], seen)) run(command);
    }
    return result as Awaited<T>;
  };
}
