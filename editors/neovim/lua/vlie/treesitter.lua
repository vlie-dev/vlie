-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The pinned grammars are the languages `vlie_java` and `vlie_kotlin`, apart
-- from any other `java` or `kotlin` parser, whose node names differ and would
-- break these queries. A filetype moves to them once its parser is installed.
local M = {}

local LANGUAGES = { 'java', 'kotlin' }

---@param language 'java'|'kotlin'
---@return string? path
function M.parser_path(language)
  return vim.api.nvim_get_runtime_file('parser/vlie_' .. language .. '.*', false)[1]
end

--- Load every installed parser and use it for its filetype.
function M.register()
  for _, language in ipairs(LANGUAGES) do
    local path = M.parser_path(language)
    if path then
      local name = 'vlie_' .. language
      local ok, added = pcall(vim.treesitter.language.add, name,
        { path = path, symbol_name = require('vlie.pins')[language].symbol })
      if ok and added then vim.treesitter.language.register(name, language) end
    end
  end
end

local function spec(language)
  local pin = require('vlie.pins')[language]
  -- The Java fork has no external scanner.
  local files = { 'src/parser.c' }
  if language == 'kotlin' then files[#files + 1] = 'src/scanner.c' end
  return {
    install_info = { url = pin.url, revision = pin.revision, files = files },
    filetype = language,
  }
end

--- Offer `:TSInstall vlie_java` and `:TSInstall vlie_kotlin` to nvim-treesitter,
--- its `main` branch and its `master` one.
function M.offer()
  local function add()
    local ok, parsers = pcall(require, 'nvim-treesitter.parsers')
    if not ok then return end
    local configs = parsers.get_parser_configs and parsers.get_parser_configs() or parsers
    for _, language in ipairs(LANGUAGES) do
      configs['vlie_' .. language] = spec(language)
    end
  end
  vim.api.nvim_create_autocmd('User', {
    group = vim.api.nvim_create_augroup('vlie.treesitter', {}),
    pattern = 'TSUpdate',
    callback = add,
  })
  add()
end

--- Highlight `buffer` with the pinned grammar, and indent it with the plugin's
--- queries where nvim-treesitter is there to read them. Nothing happens until
--- the parser is installed.
function M.start(buffer)
  if not vim.api.nvim_buf_is_valid(buffer) or not require('vlie.config').get().treesitter then
    return
  end
  local language = vim.bo[buffer].filetype
  if not vim.tbl_contains(LANGUAGES, language) or not M.parser_path(language) then return end
  M.register()
  if not pcall(vim.treesitter.start, buffer, 'vlie_' .. language) then return end
  local ok, main = pcall(require, 'nvim-treesitter')
  if ok and main.indentexpr then
    vim.bo[buffer].indentexpr = "v:lua.require'nvim-treesitter'.indentexpr()"
  elseif pcall(require, 'nvim-treesitter.indent') then
    vim.bo[buffer].indentexpr = 'nvim_treesitter#indent()'
  end
end

--- Register the parsers and start them on every Java and Kotlin buffer.
function M.setup()
  M.offer()
  M.register()
  -- After the filetype's own plugins, which set `indentexpr` too.
  local function later(buffer)
    vim.schedule(function() M.start(buffer) end)
  end
  vim.api.nvim_create_autocmd('FileType', {
    group = vim.api.nvim_create_augroup('vlie.treesitter.start', {}),
    pattern = LANGUAGES,
    callback = function(event) later(event.buf) end,
  })
  for _, buffer in ipairs(vim.api.nvim_list_bufs()) do
    if vim.api.nvim_buf_is_loaded(buffer) then later(buffer) end
  end
end

return M
