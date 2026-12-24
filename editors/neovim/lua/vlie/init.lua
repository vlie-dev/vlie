-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

local M = {}

local function show_message_request(err, params, context)
  local actions = params and params.actions or {}
  if #actions == 2 and actions[1].title == 'Show Log' and actions[2].title == 'Retry'
      and params.type == 1 then
    local choice = vim.fn.confirm(params.message, '&Show Log\n&Retry', 0, 'Error')
    if choice == 1 then vim.schedule(function() vim.cmd('LspLog') end) end
    return actions[choice] or vim.NIL
  end
  local handler = vim.lsp.handlers['window/showMessageRequest']
  if handler then return handler(err, params, context) end
  return nil, { code = -32601, message = 'Method not found' }
end

function M.register()
  local configs = require('lspconfig.configs')
  local util = require('lspconfig.util')
  configs.vlie = configs.vlie or {
    default_config = {
      cmd = { 'vlie', 'lsp' },
      filetypes = { 'java', 'kotlin' },
      root_dir = util.root_pattern('.vlie.toml', 'settings.gradle', 'settings.gradle.kts',
        'build.gradle', 'build.gradle.kts', 'pom.xml', '.git'),
      single_file_support = true,
      handlers = { ['window/showMessageRequest'] = show_message_request },
      -- Pull diagnostics require refresh support when a project sync changes
      -- the classpath or another file changes. Older Neovim pulls only on edits.
      before_init = function(params)
        local capabilities = params.capabilities
        local diagnostics = capabilities.workspace and capabilities.workspace.diagnostics
        if not (diagnostics and diagnostics.refreshSupport) then
          capabilities.textDocument.diagnostic = nil
        end
      end,
    },
  }

  vim.lsp.commands['vlie.showReferences'] = function(command, context)
    local client = vim.lsp.get_client_by_id(context.client_id)
    local locations = command.arguments and command.arguments[3]
    if not client or type(locations) ~= 'table' or #locations == 0 then return end
    local items = vim.lsp.util.locations_to_items(locations, client.offset_encoding)
    vim.fn.setqflist({}, ' ', { title = command.title, items = items })
    vim.cmd('copen')
  end
end

return M
