-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The server's debug views in read-only scratch buffers, offered only for the
-- requests it advertises (REQ-0925).
local M = {}

-- How often a view is asked for again when a change in the server cancels it.
local RETRIES, RETRY_MS = 20, 100

M.views = {
  ['syntax-tree'] = { request = 'vlie/syntaxTree', document = true },
  ['item-tree'] = { request = 'vlie/itemTree', document = true },
  ['metrics'] = { request = 'vlie/metrics', document = false },
}

--- Whether `client` advertises the request of `view`.
function M.advertised(client, view)
  local requests = vim.tbl_get(client.server_capabilities, 'experimental', 'vlie', 'requests')
  return type(requests) == 'table' and vim.tbl_contains(requests, M.views[view].request)
end

local function indent_json(value)
  local text = vim.json.encode(value)
  local out, depth, quoted, escaped = {}, 0, false, false
  for char in text:gmatch('.') do
    local add = char
    if quoted then
      if escaped then escaped = false
      elseif char == '\\' then escaped = true
      elseif char == '"' then quoted = false end
    elseif char == '"' then quoted = true
    elseif char == '{' or char == '[' then
      depth = depth + 1
      add = char .. '\n' .. string.rep('  ', depth)
    elseif char == '}' or char == ']' then
      depth = depth - 1
      add = '\n' .. string.rep('  ', depth) .. char
    elseif char == ',' then add = ',\n' .. string.rep('  ', depth)
    elseif char == ':' then add = ': ' end
    out[#out + 1] = add
  end
  return table.concat(out)
end

--- Fill the scratch buffer `name` with `text` and show it.
function M.scratch(name, text, filetype)
  local buffer = vim.fn.bufnr('^' .. vim.fn.fnameescape(name) .. '$')
  if buffer == -1 then
    buffer = vim.api.nvim_create_buf(true, true)
    vim.api.nvim_buf_set_name(buffer, name)
  end
  vim.bo[buffer].modifiable = true
  vim.api.nvim_buf_set_lines(buffer, 0, -1, false, vim.split(text, '\n', { plain = true }))
  vim.bo[buffer].modifiable = false
  vim.bo[buffer].filetype = filetype or ''
  vim.cmd.sbuffer(buffer)
end

function M.show(client, view)
  local spec = M.views[view]
  if not M.advertised(client, view) then
    vim.notify('Vlie: this server does not offer ' .. view, vim.log.levels.WARN)
    return
  end
  local source = vim.api.nvim_get_current_buf()
  if spec.document and not client.attached_buffers[source] then
    vim.notify('Vlie: ' .. view .. ' needs a Java or Kotlin buffer of the server', vim.log.levels.WARN)
    return
  end
  local params = spec.document and { textDocument = vim.lsp.util.make_text_document_params(source) }
    or nil
  local function ask(retries)
    client:request(spec.request, params or vim.NIL, function(err, result)
      -- A revision change, such as new usage counts, cancels a running request
      -- with `ContentModified`, and the protocol has the client ask again.
      if err and err.code == vim.lsp.protocol.ErrorCodes.ContentModified and retries > 0 then
        vim.defer_fn(function()
          if not client:is_stopped() and (not spec.document or client.attached_buffers[source]) then
            ask(retries - 1)
          end
        end, RETRY_MS)
      elseif err then
        vim.notify('Vlie: ' .. err.message, vim.log.levels.ERROR)
      elseif result == nil or result == vim.NIL then
        -- An empty view would read as an empty tree (REQ-0933).
        vim.notify("Vlie: the server doesn't hold this document, so it has no tree for it",
          vim.log.levels.INFO)
      else
        local text = type(result) == 'string' and result or indent_json(result)
        local tail = spec.document and ('/' .. vim.fs.basename(vim.api.nvim_buf_get_name(source))) or ''
        M.scratch('vlie-debug://' .. view .. tail, text, spec.document and '' or 'json')
      end
    end, source)
  end
  ask(RETRIES)
end

return M
