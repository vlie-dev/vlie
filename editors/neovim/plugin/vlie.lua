-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

if vim.g.loaded_vlie then return end
require('vlie').register()
vim.g.loaded_vlie = true

vim.api.nvim_create_autocmd('LspAttach', {
  callback = function(event)
    local client = vim.lsp.get_client_by_id(event.data.client_id)
    if not client or client.name ~= 'vlie' then return end
    local buf = event.buf
    if vim.fn.has('nvim-0.10') == 1 then
      vim.lsp.inlay_hint.enable(true, { bufnr = buf })
    end
    local function command(name, action)
      vim.api.nvim_buf_create_user_command(buf, name, action, { force = true })
    end
    local function restart()
      vim.cmd('LspRestart ' .. client.id)
    end
    command('VlieRestart', restart)
    command('VlieSync', function()
      vim.fn.jobstart({ 'vlie', 'sync' }, {
        cwd = client.config.root_dir,
        on_exit = vim.schedule_wrap(function(_, status)
          if status == 0 then restart() else vim.notify('Vlie sync failed', vim.log.levels.ERROR) end
        end),
      })
    end)
    command('VlieLog', function() vim.cmd('LspLog') end)
    command('VlieInfo', function() vim.cmd('LspInfo') end)
  end,
})
