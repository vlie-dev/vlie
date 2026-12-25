-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The plugin's own options. Server settings are not here: they are
-- `settings.vlie` of `vim.lsp.config('vlie', ...)`.
local M = {}

---@class vlie.Options
---@field server? { path?: string, env?: table<string, string>, download?: boolean, release_url?: string, source?: "auto"|"system"|"bundled" }
---@field daemon? { address?: string }
---@field trusted? boolean|fun(root: string): boolean? Sent as `initializationOptions.trusted`.
---@field inlay_hints? boolean
---@field semantic_tokens? boolean
---@field code_lens? boolean
---@field treesitter? boolean
local defaults = {
  server = {
    path = nil,
    env = {},
    download = false,
    source = 'auto',
    release_url = 'https://github.com/vlie-dev/vlie/releases/download',
  },
  trusted = nil,
  inlay_hints = true,
  semantic_tokens = true,
  code_lens = true,
  treesitter = true,
}

local user = {}

--- Merge `opts` over the options given before it.
---@param opts? vlie.Options
function M.set(opts)
  user = vim.tbl_deep_extend('force', user, opts or {})
end

--- The options in force. `vim.g.vlie` is for users who configure before the
--- plugin loads; `setup` wins over it.
---@return vlie.Options
function M.get()
  return vim.tbl_deep_extend('force', vim.deepcopy(defaults), vim.g.vlie or {}, user)
end

return M
