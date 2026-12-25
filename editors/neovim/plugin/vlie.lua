-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

if vim.g.loaded_vlie then return end
vim.g.loaded_vlie = true

if vim.fn.has('nvim-0.11') == 0 then
  vim.notify('Vlie needs Neovim 0.11 or later', vim.log.levels.ERROR)
  return
end

vim.api.nvim_create_user_command('Vlie', function(command)
  require('vlie.commands').run(command.args ~= '' and command.args or 'info')
end, {
  nargs = '?',
  complete = function(lead) return require('vlie.commands').complete(lead) end,
  desc = 'Vlie: sync, restart, trust, log, info, settings and debug views',
})

local library = vim.api.nvim_create_augroup('vlie.library', {})
vim.api.nvim_create_autocmd('BufEnter', {
  group = library,
  callback = function(event) require('vlie.library').enter(event.buf) end,
})
vim.api.nvim_create_autocmd('BufReadCmd', {
  group = library,
  -- A pattern with a slash matches the whole name, not only its tail.
  pattern = 'vlie-lib:/*',
  callback = function(event) require('vlie.library').read(event.buf) end,
})

require('vlie.highlights').setup()

if require('vlie.config').get().treesitter then
  require('vlie.treesitter').setup()
end
