-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Finding the `vlie` binary: the configured path, `PATH`, then the release
-- downloaded for this plugin's version (SPC-0880).
local config = require('vlie.config')
local platform = require('vlie.platform')

local M = {}

---@class vlie.Server
---@field path string
---@field source 'setting'|'path'|'download'
---@field version string
---@field setting? string The configured path this answer was found with.

---@class vlie.Tried
---@field source string
---@field path string
---@field reason string

--- The server the last resolution found.
---@type vlie.Server?
M.current = nil
--- What the last resolution skipped.
---@type vlie.Tried[]
M.tried = {}

local function exe(name)
  return platform.windows() and (name .. '.exe') or name
end

--- Where a downloaded release of this plugin's version lives.
function M.download_dir()
  return vim.fs.joinpath(vim.fn.stdpath('data'), 'vlie', 'server', require('vlie.version'))
end

--- `vlie` in every absolute `PATH` directory, whether it is there or not.
local function path_candidates()
  local found = {}
  local seen = {}
  local separator = platform.windows() and ';' or ':'
  for _, dir in ipairs(vim.split(vim.env.PATH or '', separator, { plain = true, trimempty = true })) do
    -- A relative entry would let the current project choose the binary.
    local absolute = vim.startswith(dir, '/') or dir:match('^%a:[/\\]') or vim.startswith(dir, '\\\\')
    local path = vim.fs.joinpath(dir, exe('vlie'))
    if absolute and not seen[path] then
      seen[path] = true
      found[#found + 1] = { source = 'path', path = path }
    end
  end
  return found
end

--- Every place to look, in order.
---@param setting? string The configured server path.
function M.candidates(setting)
  local found = {}
  if setting and setting ~= '' then
    found[#found + 1] = { source = 'setting', path = vim.fs.normalize(setting) }
  end
  vim.list_extend(found, path_candidates())
  found[#found + 1] = { source = 'download', path = vim.fs.joinpath(M.download_dir(), exe('vlie')) }
  return found
end

--- The version `path version` prints, or why the binary can't be used.
function M.probe(path)
  local stat = vim.uv.fs_stat(path)
  if not stat or stat.type ~= 'file' then return nil, "doesn't exist" end
  local ok, result = pcall(function()
    return vim.system({ path, 'version' }, { text = true }):wait(5000)
  end)
  if not ok or result.code ~= 0 then return nil, "doesn't run" end
  local version = vim.trim(result.stdout or ''):match('^vlie (%d+%.%d+%.%d+[%w%.%+%-]*)$')
  if not version then return nil, "doesn't print `vlie <version>`" end
  -- `vlie` runs the engine beside itself, behind a symlink on Unix.
  local client = platform.windows() and path or (vim.uv.fs_realpath(path) or path)
  local engine = vim.uv.fs_stat(vim.fs.joinpath(vim.fs.dirname(client), exe('vlied')))
  if not engine or engine.type ~= 'file' then return nil, 'has no sibling `vlied`' end
  return version
end

--- Take the first usable candidate.
---@param setting? string
---@return vlie.Server?
function M.locate(setting)
  M.tried = {}
  M.current = nil
  for _, candidate in ipairs(M.candidates(setting)) do
    local version, reason = M.probe(candidate.path)
    local own = require('vlie.version')
    -- A download is of this plugin's release or it is not used.
    if version and candidate.source == 'download' and version ~= own then
      version, reason = nil, ('is version %s, not %s'):format(version, own)
    end
    if version then
      M.current = {
        source = candidate.source,
        path = candidate.path,
        version = version,
        setting = setting,
      }
      return M.current
    end
    M.tried[#M.tried + 1] = { source = candidate.source, path = candidate.path, reason = reason }
  end
end

--- The configured path: the option, or `settings.vlie.server.path`.
---@param settings? table
function M.configured(settings)
  local option = config.get().server.path
  if type(option) == 'string' and option ~= '' then return option end
  return vim.tbl_get(require('vlie.settings').sanitize(settings), 'vlie', 'server', 'path')
end

--- The environment added to every `vlie` process of a workspace with
--- `settings`: the server, and `vlie trust`.
---@param settings? table
---@return table<string, string>?
function M.env(settings)
  local env = vim.tbl_extend('force', {},
    require('vlie.settings').environment(config.get().server.env),
    vim.tbl_get(require('vlie.settings').sanitize(settings), 'vlie', 'server', 'env') or {})
  return next(env) and env or nil
end

--- Find the server, downloading it when the option allows and nothing else
--- is found. `done` gets the server, or nothing and the report.
---@param setting? string
---@param done fun(server?: vlie.Server, report?: string)
function M.ensure(setting, done)
  -- Each new buffer asks; don't run `vlie version` again for the same answer.
  if M.current and M.current.setting == setting and vim.uv.fs_stat(M.current.path) then
    return done(M.current)
  end
  local found = M.locate(setting)
  if found then return done(found) end
  if not config.get().server.download then return done(nil, M.report()) end
  require('vlie.download').run(function(failure)
    local downloaded = not failure and M.locate(setting) or nil
    if downloaded then return done(downloaded) end
    done(nil, M.report() .. (failure and ('\nThe download failed: ' .. failure) or ''))
  end)
end

--- Every location searched, for a missing server.
function M.report()
  local version = require('vlie.version')
  local lines = { 'Vlie found no server it could run. It looked at:' }
  local on_path = false
  for _, tried in ipairs(M.tried) do
    on_path = on_path or tried.source == 'path'
    lines[#lines + 1] = ('  %s: %s (%s)'):format(tried.source, tried.path, tried.reason)
  end
  if not on_path then lines[#lines + 1] = '  path: `PATH` holds no absolute directory' end
  lines[#lines + 1] = ('Install vlie %s from https://github.com/vlie-dev/vlie/releases/tag/v%s,')
    :format(version, version)
  lines[#lines + 1] = 'set server.path, or set server.download = true.'
  return table.concat(lines, '\n')
end

return M
