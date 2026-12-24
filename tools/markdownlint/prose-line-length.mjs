// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Limits prose lines to 72 columns, the width `mise run fmt-md` wraps at.
// The built-in MD013 also reports a line that holds one long code span, such
// as a diagnostic's message, which has no place to break.

const LIMIT = 72;
const EXEMPT = new Set([
  "code_block",
  "fence",
  "heading_open",
  "html_block",
  "table_open",
]);

export default {
  names: ["prose-line-length"],
  description: `Prose lines are at most ${LIMIT} columns; run \`mise run fmt-md\``,
  tags: ["line_length"],
  parser: "markdownit",
  function: (params, onError) => {
    const exempt = new Set();
    for (const token of params.parsers.markdownit.tokens) {
      if (EXEMPT.has(token.type) && token.map) {
        for (let line = token.map[0]; line < token.map[1]; line++) {
          exempt.add(line);
        }
      }
    }
    params.lines.forEach((line, index) => {
      // A code span doesn't break, so its spaces don't count. As in MD013, a
      // line without a space past the limit has no place to break.
      const solid = line.replace(/(`+)(?!`).*?[^`]\1(?!`)/g, (span) =>
        span.replaceAll(" ", "x"),
      );
      if (
        !exempt.has(index) &&
        [...line].length > LIMIT &&
        /\s/.test(solid.trimEnd().slice(LIMIT))
      ) {
        onError({
          lineNumber: index + 1,
          detail: `Expected: ${LIMIT}; Actual: ${[...line].length}`,
        });
      }
    });
  },
};
