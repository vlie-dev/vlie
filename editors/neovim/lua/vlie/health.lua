-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- `:checkhealth vlie`.
local M = {}

local function neovim()
  if vim.fn.has('nvim-0.11') == 1 then
    vim.health.ok('Neovim ' .. tostring(vim.version()))
  else
    vim.health.error('Neovim 0.11 or later is required')
  end
end

--- The buffer `:checkhealth` was run from, when it is a Java or Kotlin one.
local function source_buffer()
  for _, buffer in ipairs({ vim.api.nvim_get_current_buf(), vim.fn.bufnr('#') }) do
    if buffer > 0 and vim.api.nvim_buf_is_valid(buffer)
        and (vim.bo[buffer].filetype == 'java' or vim.bo[buffer].filetype == 'kotlin') then
      return buffer
    end
  end
end

local function binary(settings, root)
  local server = require('vlie.server')
  local found = server.for_root(root) or server.locate(server.configured(settings), root, settings)
  for _, tried in ipairs(server.tried) do
    -- A broken install is worth a line; a directory without `vlie` is not.
    if found and tried.reason ~= "doesn't exist" then
      vim.health.warn(('skipped %s: %s (%s)'):format(tried.source, tried.path, tried.reason))
    end
  end
  if not found then
    vim.health.error(server.report())
    return nil
  end
  vim.health.ok(('server: %s (%s)'):format(found.path, found.source))
  vim.health.ok(('version %s, %s'):format(found.version, server.description(found)))
  return found
end

local function model(root)
  local path = vim.fs.joinpath(root, '.vlie', 'project.json')
  if not vim.uv.fs_stat(path) then
    vim.health.info('project model: none; a Maven or Gradle project needs :Vlie sync')
    return
  end
  local ok, value = pcall(function()
    local file = assert(io.open(path))
    local text = file:read('*a')
    file:close()
    return vim.json.decode(text)
  end)
  if ok and type(value) == 'table' then
    vim.health.ok('project model: ' .. path)
  else
    vim.health.warn('project model is not readable JSON: ' .. path, { 'Run :Vlie sync' })
  end
end

--- Each workspace with a server, and the one of the buffer checked from.
local function workspaces()
  local workspace = require('vlie.workspace')
  local found, seen = {}, {}
  local function add(root, settings, running)
    if not root or seen[root] then return end
    seen[root] = true
    found[#found + 1] = { root = root, settings = settings, running = running }
  end
  for _, client in ipairs(workspace.clients()) do
    add(workspace.root_of(client), client.settings, client.server_info)
  end
  local buffer = source_buffer()
  if buffer then
    local client, root = workspace.of(buffer)
    add(root, client and client.settings or vim.lsp.config.vlie.settings, client)
  end
  if #found == 0 then add(vim.uv.cwd(), vim.lsp.config.vlie.settings) end
  return found
end

local function workspace_report(entry)
  vim.health.info('workspace: ' .. entry.root)
  local trusted, source = require('vlie.trust').state(entry.root, entry.settings)
  if trusted then
    vim.health.ok(('%s is trusted (%s)'):format(entry.root, source))
  else
    vim.health.warn(('%s is not trusted: project sync is refused'):format(entry.root),
      { 'Run :Vlie trust' })
  end
  local running = vim.tbl_get(entry, 'running', 'version')
  if running then vim.health.info('running server version: ' .. running) end
  model(entry.root)
end

local function parsers()
  local treesitter = require('vlie.treesitter')
  local pins = require('vlie.pins')
  for _, language in ipairs({ 'java', 'kotlin' }) do
    local name = 'vlie_' .. language
    local path = treesitter.parser_path(language)
    if not path then
      vim.health.info(('no %s Tree-sitter parser; see :help vlie-treesitter'):format(name))
    else
      local ok, failure = pcall(function()
        assert(vim.treesitter.language.add(name,
          { path = path, symbol_name = pins[language].symbol }))
        assert(vim.treesitter.query.get(name, 'highlights'), 'no highlight query')
      end)
      if ok then
        vim.health.ok(('Tree-sitter parser for %s: %s'):format(language, path))
      else
        vim.health.error(('Tree-sitter parser for %s does not load: %s (%s)')
          :format(language, path, tostring(failure)))
      end
    end
  end
end

function M.check()
  vim.health.start('Vlie')
  neovim()
  local entries = workspaces()
  binary(entries[#entries].settings, entries[#entries].root)
  for _, entry in ipairs(entries) do
    workspace_report(entry)
  end
  for _, problem in ipairs(require('vlie.settings').validate(vim.lsp.config.vlie.settings)) do
    vim.health.warn(problem)
  end
  vim.health.start('Vlie Tree-sitter')
  parsers()
end

return M
