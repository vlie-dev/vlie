-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The state of indexing and project sync, from the server's work-done progress
-- and `vlie/syncStatus` (SPC-0880).
local M = {}

---@type table<integer, table<string|integer, { kind: 'Indexing'|'Syncing', message?: string }>>
local active = {}
---@type table<integer, table<string, boolean>>
local failed = {}

local function redraw()
  vim.api.nvim_exec_autocmds('User', { pattern = 'VlieStatus', modeline = false })
  vim.cmd('redrawstatus')
end

--- Follow one `$/progress` notification of a Vlie client.
function M.update(client_id, params)
  local value = params.value
  if type(value) ~= 'table' then return end
  local tokens = active[client_id] or {}
  active[client_id] = tokens
  if value.kind == 'begin' then
    local kind = value.title == 'Indexing' and 'Indexing'
      or value.title:match('^Syncing ') and 'Syncing'
    if not kind then return end
    tokens[params.token] = { kind = kind, message = value.message }
  elseif not tokens[params.token] then
    return
  elseif value.kind == 'report' then
    tokens[params.token].message = value.message
  else
    tokens[params.token] = nil
  end
  redraw()
end

function M.sync_status(client_id, params)
  if type(params) ~= 'table' or type(params.folderUri) ~= 'string' then return end
  local folders = failed[client_id] or {}
  failed[client_id] = folders
  if params.status == 'failed' then
    folders[params.folderUri] = true
  elseif params.status == 'succeeded' or params.status == 'incomplete' then
    folders[params.folderUri] = nil
  else
    return
  end
  redraw()
end

function M.forget(client_id)
  active[client_id] = nil
  failed[client_id] = nil
  redraw()
end

function M.statusline()
  for _, folders in pairs(failed) do
    if next(folders) then return 'Vlie: Sync failed' end
  end
  local indexing
  for _, tokens in pairs(active) do
    for _, progress in pairs(tokens) do
      local text = 'Vlie: ' .. progress.kind
      if progress.message then text = text .. ' (' .. progress.message .. ')' end
      if progress.kind == 'Syncing' then return text end
      indexing = text
    end
  end
  return indexing or ''
end

return M
