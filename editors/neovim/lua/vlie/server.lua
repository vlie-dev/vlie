-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Compatible server pairs, resolved independently for each workspace (SPC-0880).
local config = require('vlie.config')
local platform = require('vlie.platform')
local uv = vim.uv
local windows = platform.windows()
local function join(...) return vim.fs.joinpath(...) end
local function exe(name) return windows and name .. '.exe' or name end

local M = { minProtocol = 2, maxProtocol = 14, current = nil, tried = {} }
local selected = {}
local warned = {}

local function run(argv, cwd, env)
  local ok, result = pcall(function()
    return vim.system(argv, { cwd = cwd, text = true, env = env }):wait(5000)
  end)
  return ok and result.code == 0 and result.stdout or nil
end

function M.download_dir()
  return join(vim.fn.stdpath('data'), 'vlie', 'server', require('vlie.version'))
end

-- Preserve the version/reason return values used by the downloader, adding the inspection.
function M.probe(path, env)
  local stat = uv.fs_stat(path)
  if not stat or stat.type ~= 'file' then return nil, "doesn't exist" end
  local client = windows and path or uv.fs_realpath(path)
  local engine = client and uv.fs_stat(join(vim.fs.dirname(client), exe('vlied')))
  if not engine or engine.type ~= 'file' then return nil, 'has no sibling `vlied`' end
  local output = run({path, 'version', '--json'}, nil, env)
  if not output then return nil, "doesn't run" end
  local ok, report = pcall(vim.json.decode, output)
  if not ok or type(report) ~= 'table' or report.name ~= 'vlie' or type(report.version) ~= 'string'
      or not report.version:match('^%d+%.%d+%.%d+[%w%.%+%-]*$') then
    return nil, 'invalid version inspection'
  end
  if type(report.editor_features) ~= 'table' or report.editor_protocol ~= report.editor_features.protocol then
    report.editor_protocol = nil
  end
  return report.version, nil, report
end

function M.compatible(protocol, minimum, maximum)
  return type(protocol) == 'number' and protocol % 1 == 0
    and protocol >= (minimum or M.minProtocol) and protocol <= (maximum or M.maxProtocol)
end

function M.has(features, list, name)
  return type(features) == 'table' and type(features[list]) == 'table'
    and vim.tbl_contains(features[list], name)
end

function M.settings(values, features, prefix)
  local result = vim.empty_dict()
  for name, value in pairs(values or {}) do
    local key = (prefix or 'vlie') .. '.' .. name
    if M.has(features, 'settings', key) then result[name] = value
    elseif type(value) == 'table' then
      local nested = M.settings(value, features, key)
      if next(nested) then result[name] = nested end
    end
  end
  return result
end

function M.project_pin(root, tool, configs, resolve_tool, env)
  local directory = root
  while directory do
    for _, name in ipairs(configs) do
      local file = join(directory, name)
      local ok, lines = pcall(vim.fn.readfile, file)
      if ok and table.concat(lines, '\n'):find('%f[%w_]vlie%f[^%w_]') then
        local output = (resolve_tool or M.which)(tool, root, env)
        if output and M.absolute(output) then return output end
      end
    end
    local parent = vim.fn.fnamemodify(directory, ':h')
    if parent == directory or parent == '' then break end
    directory = parent
  end
end

-- Accept absolute paths syntactically; normalization must not reject an alias or trailing slash.
function M.absolute(path, is_windows)
  if type(path) ~= 'string' or path:find('[%z\r\n]') then return false end
  if is_windows == nil then is_windows = windows end
  if is_windows then return path:match('^%a:[/\\]') ~= nil or path:match('^[/\\][/\\][^/\\]+[/\\][^/\\]+') ~= nil end
  return path:sub(1, 1) == '/'
end

function M.which(tool, root, env)
  local home = uv.os_homedir()
  local data = (env or {}).XDG_DATA_HOME or vim.env.XDG_DATA_HOME or join(home, '.local/share')
  local programs = {tool}
  if not windows then
    for _, directory in ipairs({'/opt/homebrew/bin', '/usr/local/bin', '/home/linuxbrew/.linuxbrew/bin', join(home, '.local/bin'), join(home, '.cargo/bin')}) do
      table.insert(programs, join(directory, tool))
    end
  end
  if tool == 'aqua' then table.insert(programs, join((env or {}).AQUA_ROOT_DIR or vim.env.AQUA_ROOT_DIR or join(data, 'aquaproj-aqua'), 'bin', windows and 'aqua.exe' or 'aqua')) end
  for _, program in ipairs(programs) do
    local output = run({program, 'which', 'vlie'}, root, env)
    if output then
      output = vim.trim(output)
      if M.absolute(output) then return output end
    end
  end
end

function M.system_candidates(os_name, env, home, resolve_tool, mason_data)
  os_name = os_name or (windows and 'win32' or vim.fn.has('mac') == 1 and 'darwin' or 'linux')
  env = env or vim.env
  home = home or uv.os_homedir()
  resolve_tool = resolve_tool or M.which
  local is_windows = os_name == 'win32'
  local name = is_windows and 'vlie.exe' or 'vlie'
  local paths = {}
  local function add(source, directory)
    if directory and M.absolute(directory, is_windows) then table.insert(paths, {source, join(directory, name)}) end
  end
  for _, dir in ipairs(vim.split(env.PATH or '', is_windows and ';' or ':', {plain = true, trimempty = true})) do add('path', dir) end
  local data = env.XDG_DATA_HOME or join(home, '.local/share')
  if os_name == 'darwin' then
    add('Homebrew', '/opt/homebrew/bin')
    add('Homebrew', '/usr/local/bin')
  elseif is_windows then
    add('Scoop', join(env.SCOOP or join(home, 'scoop'), 'apps/vlie/current'))
    add('winget', join(env.LOCALAPPDATA or join(home, 'AppData/Local'), 'Microsoft/WinGet/Links'))
  else add('Homebrew', '/home/linuxbrew/.linuxbrew/bin') end
  for _, tool in ipairs({'mise', 'aqua'}) do
    local installed = resolve_tool(tool, home, env)
    if M.absolute(installed, is_windows) then table.insert(paths, {tool, installed})
    elseif tool == 'mise' then add(tool, join(env.MISE_DATA_DIR or join(data, 'mise'), 'shims'))
    else add(tool, join(env.AQUA_ROOT_DIR or join(data, 'aquaproj-aqua'), 'bin')) end
  end
  add('Mason', join(mason_data or vim.fn.stdpath('data'), 'mason/bin'))
  add('cargo', join(env.CARGO_HOME or join(home, '.cargo'), 'bin'))
  return paths
end


local function nonblank(value)
  return type(value) == 'string' and vim.trim(value) ~= '' and vim.trim(value) or nil
end

function M.configured(settings)
  return nonblank(config.get().server.path)
    or nonblank(vim.tbl_get(require('vlie.settings').sanitize(settings), 'vlie', 'server', 'path'))
end

function M.source(settings)
  local source = vim.tbl_get(require('vlie.settings').sanitize(settings), 'vlie', 'server', 'source')
    or config.get().server.source
  return (source == 'system' or source == 'bundled') and source or 'auto'
end

function M.env(settings)
  local options = config.get()
  local clean = require('vlie.settings').sanitize(settings)
  local env = vim.tbl_extend('force', {}, require('vlie.settings').environment(options.server.env),
    vim.tbl_get(clean, 'vlie', 'server', 'env') or {})
  local configured = nonblank(vim.tbl_get(options, 'daemon', 'address'))
    or nonblank(vim.tbl_get(clean, 'vlie', 'daemon', 'address'))
  if configured then
    env.VLIE_DAEMON_ADDRESS = configured
    env.VLIE_DAEMON_ADDR = configured
  end
  local env_address = env.VLIE_DAEMON_ADDRESS
  if env_address == nil then env_address = vim.env.VLIE_DAEMON_ADDRESS end
  local env_addr = env.VLIE_DAEMON_ADDR
  if env_addr == nil then env_addr = vim.env.VLIE_DAEMON_ADDR end
  local address = configured
    or nonblank(env_address)
    or (env_address == nil and nonblank(env_addr))
    or nil
  return next(env) and env or nil, address
end

local function candidates_for_system(env)
  local found = {}
  for _, candidate in ipairs(M.system_candidates(nil, vim.tbl_extend('force', vim.fn.environ(), env or {}))) do
    found[#found + 1] = {source = candidate[1], path = candidate[2]}
  end
  return found
end

function M.for_root(root)
  return selected[root or uv.cwd()]
end

function M.clear()
  selected = {}
  M.current = nil
end

function M.remember(root, found)
  selected[root or uv.cwd()] = found
  M.current = found
  return found
end

--- Resolve a workspace, allowing project/system discovery only after a trust decision.
--- A configured or cached release pair is a safe bootstrap for querying the trust list.
function M.locate(setting, root, settings, forced)
  root = root or uv.cwd()
  local mode = forced and 'bundled' or M.source(settings)
  local env, address = M.env(settings)
  M.tried = {}
  M.remember(root, nil)
  local seen = {}
  local function attempt(candidate, record_failure)
    if seen[candidate.path] then return seen[candidate.path].found end
    local version, reason, report
    if not M.absolute(candidate.path) then reason = 'must be an absolute path'
    else version, reason, report = M.probe(candidate.path, env) end
    local remote = address ~= nil or report and report.daemon_state == 'remote'
    if version and candidate.source == 'download' and version ~= require('vlie.version') then
      version, reason = nil, ('is version %s, not %s'):format(version, require('vlie.version'))
    end
    if version and not remote and not M.compatible(report.editor_protocol) then
      version, reason = nil, 'incompatible protocol ' .. tostring(report.editor_protocol)
    end
    local found = version and {path = candidate.path, source = candidate.source, version = version,
      setting = setting, report = report, remote = remote, address = address} or nil
    seen[candidate.path] = {found = found, reason = reason}
    if not found and record_failure ~= false then
      M.tried[#M.tried + 1] = {source = candidate.source, path = candidate.path, reason = reason}
    end
    return found
  end
  if setting and not forced then
    local found = attempt({source = 'setting', path = setting})
    if found then return M.remember(root, found) end
  end
  local release = {source = 'download', path = join(M.download_dir(), exe('vlie'))}
  local trusted = require('vlie.trust').option(root)
  if trusted == nil and mode ~= 'bundled' then
    local safe = attempt(release, false)
    if safe then trusted = require('vlie.trust').listed(safe.path, root, env) end
  end
  if trusted and mode ~= 'bundled' then
    for _, pin in ipairs({{'mise', {'mise.toml', '.mise.toml', '.tool-versions'}},
        {'aqua', {'aqua.yaml', 'aqua.yml', '.aqua.yaml', '.aqua.yml'}}}) do
      local path = M.project_pin(root, pin[1], pin[2], nil, env)
      local found = path and attempt({source = pin[1], path = path})
      if found then return M.remember(root, found) end
    end
    local system
    for _, candidate in ipairs(candidates_for_system(env)) do
      local found = attempt(candidate)
      if found and (found.remote or found.report.daemon_state == 'local') then
        return M.remember(root, found)
      end
      system = system or found
    end
    if system then return M.remember(root, system) end
  end
  if mode ~= 'system' then
    local previous = seen[release.path]
    local found = attempt(release)
    if found then return M.remember(root, found) end
    if previous then
      M.tried[#M.tried + 1] = {source = release.source, path = release.path, reason = previous.reason}
    end
  end
end

function M.warn(message)
  if not warned[message] then
    warned[message] = true
    vim.notify(message, vim.log.levels.WARN)
  end
end

local function warn_skipped()
  for _, skipped in ipairs(M.tried) do
    if skipped.reason and (skipped.reason:find('incompatible', 1, true)
        or skipped.reason == 'has no sibling `vlied`' or skipped.reason == 'invalid version inspection') then
      M.warn(('Skipped Vlie at %s: %s'):format(skipped.path, skipped.reason))
    end
  end
end

function M.ensure(setting, done, root, settings, forced)
  local found = M.locate(setting, root, settings, forced)
  warn_skipped()
  if found then return done(found) end
  if not config.get().server.download or (not forced and M.source(settings) == 'system') then
    return done(nil, M.report())
  end
  require('vlie.download').run(function(failure)
    local downloaded = not failure and M.locate(setting, root, settings, forced) or nil
    warn_skipped()
    if downloaded then return done(downloaded) end
    done(nil, M.report() .. (failure and ('\nThe download failed: ' .. failure) or ''))
  end)
end

function M.description(found)
  if found.address then return 'remote daemon at ' .. found.address end
  local state = found.report.daemon_state
  if state == 'remote' then return 'remote daemon' end
  if state == 'local' then return 'shared daemon' end
  if state == 'none' then return 'local daemon' end
  return 'daemon status unknown'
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
  if not on_path then lines[#lines + 1] = '  path: no absolute directory searched (trust or source policy may restrict discovery)' end
  lines[#lines + 1] = ('Install vlie %s from https://github.com/vlie-dev/vlie/releases/tag/v%s,')
    :format(version, version)
  lines[#lines + 1] = 'set server.path, or set server.download = true.'
  return table.concat(lines, '\n')
end

return M
