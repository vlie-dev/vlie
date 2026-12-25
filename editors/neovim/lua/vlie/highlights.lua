-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Highlight groups for what the server's semantic token legend has beyond the
-- LSP 3.17 one (SPC-0320). They are default links, so a color scheme or the
-- user's own `:highlight` wins.
local M = {}

M.links = {
  ['@lsp.type.label'] = '@label',
  ['@lsp.mod.smartCast'] = 'Special',
  ['@lsp.typemod.variable.smartCast'] = 'Special',
  ['@lsp.typemod.parameter.smartCast'] = 'Special',
  ['@lsp.typemod.property.smartCast'] = 'Special',
  ['@lsp.mod.mutable'] = '@markup.underline',
  ['@lsp.typemod.variable.mutable'] = '@markup.underline',
  ['@lsp.typemod.parameter.mutable'] = '@markup.underline',
  ['@lsp.typemod.property.mutable'] = '@markup.underline',
  ['@lsp.mod.extension'] = '@function.macro',
  ['@lsp.typemod.function.extension'] = '@function.macro',
  ['@lsp.typemod.method.extension'] = '@function.macro',
  ['@lsp.typemod.property.extension'] = '@function.macro',
  ['@lsp.mod.nullable'] = '@markup.italic',
  ['@lsp.typemod.variable.nullable'] = '@markup.italic',
  ['@lsp.typemod.parameter.nullable'] = '@markup.italic',
  ['@lsp.typemod.property.nullable'] = '@markup.italic',
  ['@lsp.typemod.function.nullable'] = '@markup.italic',
  ['@lsp.typemod.method.nullable'] = '@markup.italic',
  ['@lsp.mod.platformType'] = '@markup.italic',
  ['@lsp.typemod.variable.platformType'] = '@markup.italic',
  ['@lsp.typemod.parameter.platformType'] = '@markup.italic',
  ['@lsp.typemod.property.platformType'] = '@markup.italic',
  ['@lsp.typemod.function.platformType'] = '@markup.italic',
  ['@lsp.typemod.method.platformType'] = '@markup.italic',
}

function M.define()
  for group, target in pairs(M.links) do
    vim.api.nvim_set_hl(0, group, { link = target, default = true })
  end
end

--- Define the groups now and after every change of color scheme.
function M.setup()
  M.define()
  vim.api.nvim_create_autocmd('ColorScheme', {
    group = vim.api.nvim_create_augroup('vlie.highlights', {}),
    callback = M.define,
  })
end

return M
