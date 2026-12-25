-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Workspace trust. Neovim has no workspace trust of its own, so the plugin uses
-- the server's per-user list (`vlie trust`, SPC-0160), and the `trusted` option
-- overrides it (REQ-0756).
local config = require('vlie.config')

local M = {}

M.REFUSED = "Sync runs this folder's build scripts, so it runs only in a trusted workspace."
M.EXPLANATION = "A sync runs a JDK and this project's Maven or Gradle build to read its "
  .. "dependencies. A Maven sync also installs the project's modules into the local Maven "
  .. 'repository, ~/.m2 by default.'

local function normalize(path)
  local real = vim.uv.fs_realpath(path) or path
  real = vim.fs.normalize((real:gsub('^\\\\%?\\', '')))
  if vim.fn.has('win32') == 1 or vim.fn.has('mac') == 1 then real = real:lower() end
  return real
end

--- Run `vlie trust` as the server of `root` runs: in the workspace, with its
--- environment.
---@param binary string
---@param arguments string[]
---@param root string
---@param env? table<string, string>
function M.run(binary, arguments, root, env)
  return pcall(function()
    local command = vim.list_extend({ binary, 'trust' }, arguments)
    local cwd = vim.uv.fs_stat(root) and root or nil
    return vim.system(command, { text = true, env = env, cwd = cwd }):wait(10000)
  end)
end

--- Whether `vlie trust` lists `root`.
function M.listed(binary, root, env)
  env = env or {}
  local home = env.HOME or env.USERPROFILE or vim.env.HOME or vim.env.USERPROFILE
  local base = env.XDG_CONFIG_HOME or vim.env.XDG_CONFIG_HOME
  if not base or not require('vlie.server').absolute(base) then base = home and vim.fs.joinpath(home, '.config') end
  if not base then return false end
  local wanted_root = normalize(root)
  local function within(path)
    local location = normalize(path)
    return location == wanted_root or vim.startswith(location, wanted_root .. '/')
      or vim.startswith(location, wanted_root .. '\\')
  end
  local directory = vim.fs.joinpath(base, 'vlie')
  if within(base) or within(directory) or within(vim.fs.joinpath(directory, 'trust.toml')) then return false end
  local ok, result = M.run(binary, {}, root, env)
  if not ok or result.code ~= 0 then return false end
  local wanted = normalize(root)
  for line in (result.stdout or ''):gmatch('[^\r\n]+') do
    local listed = line:match('^(.-)\t')
    if listed then
      -- Vlie records canonical roots. Do not follow a replaced stored symlink.
      listed = vim.fs.normalize((listed:gsub('^\\\\%?\\', '')))
      if vim.fn.has('win32') == 1 or vim.fn.has('mac') == 1 then listed = listed:lower() end
      if listed == wanted then return true end
    end
  end
  return false
end

--- The user's explicit trust choice for this workspace, if any.
function M.option(root)
  local option = config.get().trusted
  if type(option) == 'function' then option = option(root) end
  if option ~= nil then return option == true, 'option' end
  return nil, 'none'
end

--- Trust for a running workspace comes from its own selected server.
function M.state(root, settings)
  if not root then return nil, 'none' end
  local option, source = M.option(root)
  if option ~= nil then return option, source end
  local servers = require('vlie.server')
  local server = servers.for_root(root)
  settings = settings or vim.lsp.config.vlie.settings
  if server and M.listed(server.path, root, servers.env(settings)) then return true, 'list' end
  return nil, 'none'
end

--- Where the accepted first-sync explanations are recorded.
local function explained_file()
  return vim.fs.joinpath(vim.fn.stdpath('data'), 'vlie', 'sync-explained.json')
end

local function read_explained()
  local file = io.open(explained_file())
  if not file then return {} end
  local ok, value = pcall(vim.json.decode, file:read('*a'))
  file:close()
  return ok and type(value) == 'table' and value or {}
end

--- Accepted this session, for when the record can't be written.
local accepted = {}

function M.explained(root)
  local key = normalize(root or '')
  return accepted[key] == true or read_explained()[key] == true
end

--- Show the first-sync explanation once per folder; `true` when accepted.
---@param root string
---@param question? string The server's own question, which heads it.
function M.explain(root, question)
  if M.explained(root) then return true end
  local message = question and (question .. '\n\n' .. M.EXPLANATION) or M.EXPLANATION
  if vim.fn.confirm(message, '&Sync\n&Cancel', 2, 'Question') ~= 1 then return false end
  accepted[normalize(root)] = true
  local explained = read_explained()
  explained[normalize(root)] = true
  local ok, failure = pcall(function()
    vim.fn.mkdir(vim.fs.dirname(explained_file()), 'p')
    local file = assert(io.open(explained_file(), 'w'))
    assert(file:write(vim.json.encode(explained)))
    assert(file:close())
  end)
  if not ok then
    vim.notify('Vlie: the answer is not remembered past this session: ' .. tostring(failure),
      vim.log.levels.WARN)
  end
  return true
end

return M
