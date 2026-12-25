-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Downloading the release of this plugin's exact version and checking it
-- against the release's `SHA256SUMS`.
local config = require('vlie.config')
local platform = require('vlie.platform')

local M = {}
local waiting

local function utility(name)
  if platform.windows() then return vim.fs.joinpath(vim.env.SystemRoot or 'C:/Windows', 'System32', name .. '.exe') end
  for _, directory in ipairs({'/usr/bin', '/bin'}) do
    local path = vim.fs.joinpath(directory, name)
    if vim.fn.executable(path) == 1 then return path end
  end
  return nil
end

local function run(command)
  local executable = utility(command[1])
  if not executable then error('system utility not found: ' .. command[1], 0) end
  command[1] = executable
  local co = coroutine.running()
  vim.system(command, { text = true }, vim.schedule_wrap(function(result)
    coroutine.resume(co, result)
  end))
  return coroutine.yield()
end

local function checked(command)
  local result = run(command)
  if result.code ~= 0 then
    error(('%s failed: %s'):format(command[1], vim.trim(result.stderr or '')), 0)
  end
  return result.stdout or ''
end

local function sha256(path)
  local command
  if not platform.windows() and utility('sha256sum') then
    command = { 'sha256sum', path }
  elseif not platform.windows() and utility('shasum') then
    command = { 'shasum', '-a', '256', path }
  else
    command = { 'certutil', '-hashfile', path, 'SHA256' }
  end
  for line in checked(command):gmatch('[^\r\n]+') do
    local digest = line:match('^\\?(%x+)')
    if digest and #digest == 64 then return digest:lower() end
  end
  error('no SHA-256 digest for ' .. path, 0)
end

--- The version of the pair in `directory`, when it is this plugin's.
local function holds_release(directory)
  local server = require('vlie.server')
  local name = platform.windows() and 'vlie.exe' or 'vlie'
  local version, _, report = server.probe(vim.fs.joinpath(directory, name))
  return version == require('vlie.version') and report ~= nil
    and (report.daemon_state == 'remote' or server.compatible(report.editor_protocol))
end

--- Put the checked pair at `destination`. Another Neovim can do the same at
--- the same time, so the rename comes first: only what stands in its way and
--- isn't this release is moved aside, and a usable install is never removed.
local function publish(unpacked, destination, staging)
  local failure
  -- Each further attempt means another Neovim changed `destination` meanwhile.
  for attempt = 1, 3 do
    local ok, reason = vim.uv.fs_rename(unpacked, destination)
    if ok or holds_release(destination) then return end
    failure = reason
    local aside = vim.fs.joinpath(staging, 'replaced-' .. attempt)
    -- What was moved can be a release published after the check: put it back.
    if vim.uv.fs_rename(destination, aside) and holds_release(aside) then
      vim.uv.fs_rename(aside, destination)
    end
  end
  if not holds_release(destination) then error(failure, 0) end
end

local function install(staging)
  local version = require('vlie.version')
  local name = platform.name()
  if not name then error('no release archive for this system', 0) end
  local archive = platform.archive(version, name)
  local base = ('%s/v%s/'):format(config.get().server.release_url, version)
  local file = vim.fs.joinpath(staging, archive)
  local sums = vim.fs.joinpath(staging, 'SHA256SUMS')
  checked({ 'curl', '-fsSL', '--retry', '2', '-o', sums, base .. 'SHA256SUMS' })
  checked({ 'curl', '-fsSL', '--retry', '2', '-o', file, base .. archive })
  local expected
  for line in io.lines(sums) do
    local digest, listed = line:match('^(%x+)%s+%*?(.-)%s*$')
    if listed == archive then expected = digest:lower() end
  end
  if not expected then error('SHA256SUMS does not list ' .. archive, 0) end
  if sha256(file) ~= expected then error('checksum mismatch for ' .. archive, 0) end
  local unpacked = vim.fs.joinpath(staging, 'server')
  vim.fn.mkdir(unpacked, 'p')
  checked({ 'tar', '-xf', file, '-C', unpacked })
  if not holds_release(unpacked) then
    error(('%s does not hold a vlie %s pair'):format(archive, version), 0)
  end
  publish(unpacked, require('vlie.server').download_dir(), staging)
end

--- Download once, however many buffers ask. `done` gets the failure, if any.
---@param done fun(failure?: string)
function M.run(done)
  if waiting then
    waiting[#waiting + 1] = done
    return
  end
  waiting = { done }
  coroutine.wrap(function()
    vim.notify('Vlie: downloading the ' .. require('vlie.version') .. ' release')
    local staging
    local ok, failure = pcall(function()
      local destination = require('vlie.server').download_dir()
      vim.fn.mkdir(vim.fs.dirname(destination), 'p')
      -- A directory of this attempt's own, beside the destination.
      staging = assert(vim.uv.fs_mkdtemp(destination .. '.download-XXXXXX'))
      install(staging)
    end)
    if staging then vim.fn.delete(staging, 'rf') end
    local callbacks = waiting
    waiting = nil
    for _, callback in ipairs(callbacks) do
      callback(not ok and tostring(failure) or nil)
    end
  end)()
end

return M
