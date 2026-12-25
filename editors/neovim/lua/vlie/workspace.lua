-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Which workspace, and so which client, a buffer belongs to. A command never
-- takes the server of another workspace.
local M = {}

function M.clients()
  return vim.lsp.get_clients({ name = 'vlie' })
end

function M.root_of(client)
  return client.root_dir or client.config.root_dir
end

local function normalize(path)
  return path and vim.fs.normalize(vim.uv.fs_realpath(path) or path)
end

--- The client and root of `buffer`: the client it is attached to, else the one
--- of the root its file has. A buffer without a file takes the only client.
---@param buffer? integer
---@return vim.lsp.Client? client
---@return string? root
function M.of(buffer)
  if not buffer or buffer == 0 then buffer = vim.api.nvim_get_current_buf() end
  local attached = vim.lsp.get_clients({ name = 'vlie', bufnr = buffer })[1]
  if attached then return attached, M.root_of(attached) end
  local running = M.clients()
  local owner = vim.b[buffer].vlie_client
  for _, client in ipairs(running) do
    if client.id == owner then return client, M.root_of(client) end
  end
  local name = vim.api.nvim_buf_get_name(buffer)
  if vim.bo[buffer].buftype == '' and name ~= '' then
    local root = require('vlie.root').find(name)
    for _, client in ipairs(running) do
      if normalize(M.root_of(client)) == normalize(root) then return client, root end
    end
    return nil, root
  end
  if #running == 1 then return running[1], M.root_of(running[1]) end
  return nil, nil
end

return M
