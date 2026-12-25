-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Also after every `lsp/vlie.lua` on the runtime path, so a generic one, such
-- as nvim-lspconfig's, doesn't replace the plugin's server resolution.
return vim.deepcopy(require('vlie.client').config)
