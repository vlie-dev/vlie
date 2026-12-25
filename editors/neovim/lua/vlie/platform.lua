-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The release archive of this machine (`vlie-<version>-<platform>`).
local M = {}

local function musl()
  local ran = vim.system({ 'ldd', '--version' }, { text = true })
  local ok, result = pcall(function() return ran:wait(5000) end)
  if not ok then return false end
  return ((result.stdout or '') .. (result.stderr or '')):lower():find('musl') ~= nil
end

---@param uname? { sysname: string, machine: string }
---@param is_musl? boolean
---@return string? platform
function M.name(uname, is_musl)
  uname = uname or vim.uv.os_uname()
  local machine = uname.machine:lower()
  local arch = ({ x86_64 = 'x64', amd64 = 'x64', arm64 = 'arm64', aarch64 = 'arm64' })[machine]
  if not arch then return nil end
  local system = uname.sysname
  if system == 'Darwin' then return 'darwin-' .. arch end
  if system:find('Windows') or system:find('MINGW') then return 'win32-' .. arch end
  if system ~= 'Linux' then return nil end
  if is_musl == nil then is_musl = musl() end
  return 'linux-' .. arch .. (is_musl and '-musl' or '-glibc')
end

--- The name of the archive of `version` for `platform`.
function M.archive(version, platform)
  local suffix = vim.startswith(platform, 'win32') and '.zip' or '.tar.gz'
  return ('vlie-%s-%s%s'):format(version, platform, suffix)
end

function M.windows()
  return vim.fn.has('win32') == 1
end

return M
