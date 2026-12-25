-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Vlie for Neovim: `require('vlie').setup(opts)` is optional. Enable the server
-- with `vim.lsp.enable('vlie')`.
local M = {}

---@param opts? vlie.Options
function M.setup(opts)
  require('vlie.config').set(opts)
end

--- The indexing or sync state, for a statusline: `''` when there is none.
---@return string
function M.statusline()
  return require('vlie.progress').statusline()
end

return M
