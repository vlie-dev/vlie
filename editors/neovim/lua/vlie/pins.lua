-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The Tree-sitter grammars pinned in grammars/tree-sitter/pins.toml, which the
-- published plugin doesn't carry. The tests keep the two equal.
return {
  java = {
    -- The grammar's own name, which its parser exports.
    symbol = 'java_orchard',
    url = 'https://github.com/grammar-orchard/tree-sitter-java-orchard',
    revision = '9f1bf03ceb63be6dc1da6f5b594852932f1b46da',
  },
  kotlin = {
    symbol = 'kotlin',
    url = 'https://github.com/fwcd/tree-sitter-kotlin',
    revision = 'd6af96d2e23ef0a8ff5ab512864378cf08fba311',
  },
}
