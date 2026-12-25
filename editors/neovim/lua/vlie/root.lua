-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The root of a Java or Kotlin file: the outermost build root, so a module of
-- a nested Gradle or Maven build joins the build that owns it. The search stops
-- at the repository (`.git`) that holds the file.
local M = {}

local SETTINGS = { 'settings.gradle', 'settings.gradle.kts' }
local MAVEN = { 'pom.xml' }
local GRADLE = { 'build.gradle', 'build.gradle.kts' }

local function has(dir, names)
  for _, name in ipairs(names) do
    if vim.uv.fs_stat(vim.fs.joinpath(dir, name)) then return true end
  end
  return false
end

--- The ancestors of `path`, nearest first, ending at the repository root.
local function ancestors(path)
  local home = vim.uv.os_homedir()
  local dirs = {}
  for dir in vim.fs.parents(path) do
    if dir == home then break end
    dirs[#dirs + 1] = dir
    if vim.uv.fs_stat(vim.fs.joinpath(dir, '.git')) then break end
  end
  return dirs
end

--- The outermost directory of the unbroken run of `names` that starts at the
--- nearest directory holding one.
local function outermost_chain(dirs, names)
  local found
  for _, dir in ipairs(dirs) do
    if has(dir, names) then
      found = dir
    elseif found then
      break
    end
  end
  return found
end

---@param path string An absolute file path.
---@return string? root
function M.find(path)
  local dirs = ancestors(path)
  for i = #dirs, 1, -1 do
    if has(dirs[i], SETTINGS) then return dirs[i] end
  end
  local root = outermost_chain(dirs, MAVEN) or outermost_chain(dirs, GRADLE)
  if root then return root end
  for _, dir in ipairs(dirs) do
    if has(dir, { '.vlie.toml' }) then return dir end
  end
  local last = dirs[#dirs]
  if last and vim.uv.fs_stat(vim.fs.joinpath(last, '.git')) then return last end
end

return M
