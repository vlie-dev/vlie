-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The `vlie` settings the plugin accepts: the server's table, which
-- `vlie lsp --settings-schema` prints, and the settings the client reads.
local M = {}

M.schema = {
  ['telemetry'] = 'boolean',
  ['sync'] = { 'ask', 'automatic' },
  ['inlayHints.types'] = 'boolean',
  ['inlayHints.parameterNames'] = 'boolean',
  ['inlayHints.lambdaReceivers'] = 'boolean',
  ['inlayHints.lambdaReturns'] = 'boolean',
  ['formatOnSave'] = 'boolean',
  ['captureBuildDiagnostics'] = 'boolean',
  ['syncEnvironmentFile'] = 'string',
  ['syncLoginShell'] = 'boolean',
}

M.client_schema = {
  ['java.enabled'] = 'boolean',
  ['kotlin.enabled'] = 'boolean',
  ['server.path'] = 'string',
  ['server.env'] = 'table',
  ['server.source'] = { 'auto', 'system', 'bundled' },
  ['daemon.address'] = 'string',
}

local function wrong(value, kind)
  if type(kind) == 'table' then
    if vim.tbl_contains(kind, value) then return nil end
    return 'must be one of ' .. table.concat(kind, ', ')
  end
  if type(value) ~= kind then return 'must be a ' .. kind end
end

--- The problem of `value` under `key`, whose kind is `kind`.
local function problem_of(key, value, kind)
  if key == 'server.env' and type(value) == 'table' then
    for name, entry in pairs(value) do
      if type(name) ~= 'string' or type(entry) ~= 'string' then
        return 'must map variable names to strings'
      end
    end
    return nil
  end
  return wrong(value, kind)
end

--- `env` without what a process environment can't hold.
---@param env any
---@return table<string, string>
function M.environment(env)
  local clean = {}
  for name, value in pairs(type(env) == 'table' and env or {}) do
    if type(name) == 'string' and type(value) == 'string' then clean[name] = value end
  end
  return clean
end

--- `settings` without the `vlie` entries `validate` reports, which nothing
--- consumes.
---@param settings? table
---@return table
function M.sanitize(settings)
  local function walk(value, prefix)
    local kind = M.schema[prefix] or M.client_schema[prefix]
    if kind then
      if problem_of(prefix, value, kind) then return nil end
      return value
    end
    if type(value) ~= 'table' then return nil end
    local clean = vim.empty_dict()
    for key, child in pairs(value) do
      if type(key) == 'string' then
        clean[key] = walk(child, prefix == '' and key or (prefix .. '.' .. key))
      end
    end
    return clean
  end
  local result = vim.tbl_extend('force', {}, type(settings) == 'table' and settings or {})
  if result.vlie ~= nil then result.vlie = walk(result.vlie, '') or vim.empty_dict() end
  return result
end

--- The problems of `settings.vlie`, one line each.
---@param settings? table The client's `settings`.
---@return string[]
function M.validate(settings)
  local problems = {}
  local function walk(value, prefix)
    local kind = M.schema[prefix] or M.client_schema[prefix]
    if kind then
      local problem = problem_of(prefix, value, kind)
      if problem then problems[#problems + 1] = ('vlie.%s %s'):format(prefix, problem) end
      return
    end
    if type(value) ~= 'table' or (prefix ~= '' and vim.islist(value) and #value > 0) then
      problems[#problems + 1] = ('unknown setting vlie.%s'):format(prefix)
      return
    end
    for key, child in pairs(value) do
      walk(child, prefix == '' and key or (prefix .. '.' .. key))
    end
  end
  walk(vim.tbl_get(settings or {}, 'vlie') or {}, '')
  table.sort(problems)
  return problems
end

--- The `vlie` section as the server sees it: `sync` stays `ask` until the
--- folder is trusted and the first sync explained (REQ-0912, REQ-0921).
function M.gate(section, trusted, explained)
  if type(section) ~= 'table' then return section end
  if trusted and explained then return section end
  return vim.tbl_extend('force', section, { sync = 'ask' })
end

return M
