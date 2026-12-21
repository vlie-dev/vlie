-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

local M = {}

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
