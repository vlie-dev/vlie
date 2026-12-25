-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Read-only `vlie-lib:` buffers, filled through `workspace/textDocumentContent`
-- and attached to the client that names them (REQ-9875).
local M = {}

local FILETYPES = { java = 'java', kt = 'kotlin', kts = 'kotlin' }

--- The buffer that holds code and was entered last. A `BufReadCmd` can't see
--- where the user came from: `bufload` runs it in a window of its own.
local entered

--- Note `buffer` when it is Java, Kotlin or a library document.
function M.enter(buffer)
  local filetype = vim.bo[buffer].filetype
  if filetype == 'java' or filetype == 'kotlin' or vim.b[buffer].vlie_client then
    entered = buffer
  end
end

--- The client that answers for a new library document: the one that owns the
--- buffer, else the one of the code the user came from, else the only one.
--- `vim.b.vlie_client` records the owner.
local function client_for(buffer)
  local workspace = require('vlie.workspace')
  local owner = vim.b[buffer].vlie_client
  local client = owner and vim.lsp.get_client_by_id(owner)
  if client then return client end
  if entered and entered ~= buffer and vim.api.nvim_buf_is_valid(entered) then
    local found = workspace.of(entered)
    if found then return found end
  end
  local running = workspace.clients()
  if #running == 1 then return running[1] end
end

local function fill(buffer, client)
  if not require('vlie.server').has(vim.tbl_get(client.server_capabilities or {}, 'experimental', 'vlie'), 'uriSchemes', 'vlie-lib') then
    vim.notify('Vlie: this server does not offer library documents', vim.log.levels.WARN)
    return false
  end
  local name = vim.api.nvim_buf_get_name(buffer)
  local response, failure = client:request_sync('workspace/textDocumentContent',
    { uri = name }, 10000, buffer)
  local text = response and response.result and response.result.text
  if not text then
    local reason = failure or (response and response.err and response.err.message) or 'no content'
    vim.notify(('Vlie: cannot read %s: %s'):format(name, reason), vim.log.levels.ERROR)
    return false
  end
  local lines = vim.split((text:gsub('\r\n', '\n')), '\n', { plain = true })
  if lines[#lines] == '' then table.remove(lines) end
  vim.bo[buffer].readonly = false
  vim.bo[buffer].modifiable = true
  vim.api.nvim_buf_set_lines(buffer, 0, -1, false, lines)
  vim.bo[buffer].modifiable = false
  vim.bo[buffer].readonly = true
  vim.bo[buffer].modified = false
  return true
end

--- Fill `buffer` from `client` and leave it attached to it, as its owner.
function M.attach(buffer, client)
  vim.b[buffer].vlie_client = client.id
  if not fill(buffer, client) then return end
  local extension = vim.api.nvim_buf_get_name(buffer):match('%.(%w+)$')
  vim.bo[buffer].filetype = FILETYPES[extension] or ''
  vim.lsp.buf_attach_client(buffer, client.id)
end

--- `BufReadCmd` of a `vlie-lib:` buffer.
function M.read(buffer)
  local client = client_for(buffer)
  if not client then
    vim.notify('Vlie: no running server owns this library document', vim.log.levels.ERROR)
    return
  end
  -- Not a file: `vim.lsp.enable` leaves it to the attach below.
  vim.bo[buffer].buftype = 'nofile'
  vim.bo[buffer].swapfile = false
  vim.bo[buffer].bufhidden = 'hide'
  M.attach(buffer, client)
end

--- `workspace/textDocumentContent/refresh`: the owning client fetches the
--- document again.
function M.refresh(client, uri)
  local wanted = uri:gsub('^vlie%-lib:/+', '')
  for _, buffer in ipairs(vim.api.nvim_list_bufs()) do
    local name = vim.api.nvim_buf_get_name(buffer)
    if vim.b[buffer].vlie_client == client.id and vim.startswith(name, 'vlie-lib:')
        and name:gsub('^vlie%-lib:/+', '') == wanted and vim.api.nvim_buf_is_loaded(buffer) then
      fill(buffer, client)
    end
  end
end

return M
