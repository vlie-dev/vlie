-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

local configs = {}
package.loaded['lspconfig.configs'] = configs
package.loaded['lspconfig.util'] = { root_pattern = function() end }
dofile('neovim/lua/vlie/init.lua').register()

local handler = configs.vlie.default_config.handlers['window/showMessageRequest']
local params = {
  type = 1,
  message = 'No Maven wrapper or system Maven found',
  actions = { { title = 'Show Log' }, { title = 'Retry' } },
}
local log_opened = false
vim.api.nvim_create_user_command('LspLog', function() log_opened = true end, {})
local choice = 1
vim.fn.confirm = function(message, buttons)
  assert(message == params.message)
  assert(buttons == '&Show Log\n&Retry')
  return choice
end

assert(handler(nil, params, {}) == params.actions[1])
assert(vim.wait(1000, function() return log_opened end))
log_opened = false
choice = 2
assert(handler(nil, params, {}) == params.actions[2])
choice = 0
assert(handler(nil, params, {}) == vim.NIL)
assert(not log_opened)
