-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The queries compile against the pinned grammars and highlight their corpus.
local H = dofile(vim.env.VLIE_TEST_ROOT .. '/test/helper.lua')
vim.opt.runtimepath:append(assert(vim.env.VLIE_TEST_PARSERS))
-- Reads the indent queries, as it does for a user.
vim.opt.runtimepath:append(assert(vim.env.VLIE_TEST_PLUGINS) .. '/nvim-treesitter')
H.load()

local corpus = H.root .. '/../../grammars/corpus'
local EXPECTED = { java = { 'keyword', 'type', 'function.method', 'string', 'comment' },
  kotlin = { 'keyword', 'type', 'function', 'string', 'comment' } }

for language, expected in pairs(EXPECTED) do
  H.case('the ' .. language .. ' queries highlight the corpus', function()
    local name = 'vlie_' .. language
    H.eq(vim.treesitter.language.get_lang(language), name)
    assert(vim.treesitter.query.get(name, 'indents'), 'no indents query')
    local query = assert(vim.treesitter.query.get(name, 'highlights'))
    local seen = {}
    local files = vim.fn.glob(corpus .. '/**/*.' .. (language == 'java' and 'java' or 'kt'),
      true, true)
    assert(#files > 0, 'no corpus at ' .. corpus)
    for _, file in ipairs(files) do
      local source = table.concat(vim.fn.readfile(file), '\n')
      local root = vim.treesitter.get_string_parser(source, name):parse()[1]:root()
      for id in query:iter_captures(root, source) do seen[query.captures[id]] = true end
    end
    for _, capture in ipairs(expected) do assert(seen[capture], 'nothing captured ' .. capture) end
  end)
end

-- No server is enabled: this is what shows before semantic tokens arrive.
local BUFFERS = {
  java = { file = 'A.java', indented = {
    'class A {',
    '    void run() {',
    '        if (true) {',
    '            run();',
    '        }',
    '    }',
    '}',
  } },
  kotlin = { file = 'A.kt', indented = {
    'class A {',
    '    fun run() {',
    '        if (true) {',
    '            run()',
    '        }',
    '    }',
    '}',
  } },
}

for language, spec in pairs(BUFFERS) do
  H.case('a ' .. language .. ' buffer is highlighted and indented', function()
    local path = H.write(H.work .. '/indent/' .. spec.file, table.concat(spec.indented, '\n') .. '\n')
    vim.cmd.edit(path)
    local buffer = vim.api.nvim_get_current_buf()
    H.wait('highlighting', function() return vim.treesitter.highlighter.active[buffer] ~= nil end, 10)
    H.eq(vim.treesitter.get_parser(buffer):lang(), 'vlie_' .. language)
    vim.treesitter.get_parser(buffer):parse()
    local captures = vim.tbl_map(function(c) return c.capture end,
      vim.treesitter.get_captures_at_pos(buffer, 0, 0))
    assert(vim.iter(captures):any(function(c) return c:find('keyword', 1, true) end),
      vim.inspect(captures))
    local flat = vim.tbl_map(vim.trim, spec.indented)
    vim.api.nvim_buf_set_lines(buffer, 0, -1, false, flat)
    vim.bo[buffer].shiftwidth = 4
    vim.bo[buffer].expandtab = true
    H.wait('the indent expression', function()
      return vim.bo[buffer].indentexpr:find('treesitter', 1, true) ~= nil
    end, 10)
    vim.cmd('silent normal! gg=G')
    H.eq(vim.api.nvim_buf_get_lines(buffer, 0, -1, false), spec.indented)
    vim.cmd('bwipeout!')
  end)
end

H.run()
