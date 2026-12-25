-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The `vim.lsp.Config` of the `vlie` server.
local config = require('vlie.config')

local M = {}

local warned_version = false
local reported = {}

local function major_minor(version)
  return version and version:match('^v?(%d+%.%d+)%.')
end

--- The warning for a server whose major or minor version differs from the
--- plugin's, or nothing.
function M.version_warning(server, reported_version, own)
  if reported_version and major_minor(reported_version) == major_minor(own) then return nil end
  return ('Vlie %s started the server at %s, which reports version %s. Their major or minor '
    .. 'versions differ, so some features can behave differently.')
    :format(own, server.path, reported_version or 'none')
end

local function is_sync_prompt(params)
  local actions = params.actions or {}
  return #actions == 2 and actions[1].title == 'Sync' and actions[2].title == 'Not now'
end

local function is_retry_prompt(params)
  local actions = params.actions or {}
  return params.type == 1 and #actions == 2 and actions[1].title == 'Show Log'
    and actions[2].title == 'Retry'
end

local function root_of(client)
  return client and client.root_dir or client and client.config.root_dir
end

local function show_message_request(err, params, ctx)
  local client = vim.lsp.get_client_by_id(ctx.client_id)
  if is_sync_prompt(params) then
    local root = root_of(client)
    local trust = require('vlie.trust')
    if trust.state(root, client and client.settings) ~= true then
      vim.notify(trust.REFUSED .. ' Trust it with :Vlie trust.', vim.log.levels.WARN)
      return vim.NIL
    end
    if not trust.explained(root) then
      return params.actions[trust.explain(root, params.message) and 1 or 2]
    end
  elseif is_retry_prompt(params) then
    local choice = vim.fn.confirm(params.message, '&Show Log\n&Retry', 0, 'Error')
    if choice == 1 then vim.schedule(function() require('vlie.commands').log() end) end
    return params.actions[choice] or vim.NIL
  end
  return vim.lsp.handlers['window/showMessageRequest'](err, params, ctx)
end

local function configuration(err, params, ctx)
  local answers = vim.lsp.handlers['workspace/configuration'](err, params, ctx)
  local client = vim.lsp.get_client_by_id(ctx.client_id)
  if type(answers) ~= 'table' or not client then return answers end
  local trust = require('vlie.trust')
  for i, item in ipairs(params.items or {}) do
    if item.section == 'vlie' then
      local root = item.scopeUri and vim.uri_to_fname(item.scopeUri) or root_of(client)
      local section = require('vlie.settings').sanitize({ vlie = answers[i] }).vlie
      answers[i] = require('vlie.settings').gate(section,
        trust.state(root, client.settings) == true, trust.explained(root))
    end
  end
  return answers
end

local function handlers()
  return {
    ['window/showMessageRequest'] = show_message_request,
    ['workspace/configuration'] = configuration,
    ['$/progress'] = function(err, params, ctx)
      require('vlie.progress').update(ctx.client_id, params)
      return vim.lsp.handlers['$/progress'](err, params, ctx)
    end,
    ['vlie/syncStatus'] = function(_, params, ctx)
      require('vlie.progress').sync_status(ctx.client_id, params)
    end,
    ['workspace/textDocumentContent/refresh'] = function(_, params, ctx)
      local client = vim.lsp.get_client_by_id(ctx.client_id)
      if client then
        vim.schedule(function() require('vlie.library').refresh(client, params.uri) end)
      end
      return vim.NIL
    end,
  }
end

local function show_references(command, ctx)
  local client = vim.lsp.get_client_by_id(ctx.client_id)
  local locations = command.arguments and command.arguments[3]
  if not client or type(locations) ~= 'table' or #locations == 0 then return end
  local items = vim.lsp.util.locations_to_items(locations, client.offset_encoding)
  vim.fn.setqflist({}, ' ', { title = command.title, items = items })
  vim.cmd('copen')
end

local function code_lens(client, buffer, enabled)
  if vim.lsp.codelens.enable then
    vim.lsp.codelens.enable(enabled, { bufnr = buffer })
    return
  end
  -- Neovim 0.11 asks for lenses only when told to.
  local group = vim.api.nvim_create_augroup('vlie.codelens.' .. buffer, {})
  if not enabled then
    vim.lsp.codelens.clear(client.id, buffer)
    return
  end
  -- 0.11 skips a buffer while a refresh of it is unanswered, and a server
  -- stopped mid-request never answers. An empty answer releases the buffer.
  vim.lsp.codelens.on_codelens(nil, {},
    { bufnr = buffer, client_id = client.id, method = 'textDocument/codeLens' })
  vim.api.nvim_create_autocmd({ 'BufEnter', 'InsertLeave', 'BufWritePost' }, {
    group = group,
    buffer = buffer,
    callback = function() vim.lsp.codelens.refresh({ bufnr = buffer }) end,
  })
  if client:supports_method('textDocument/codeLens', buffer) then
    vim.lsp.codelens.refresh({ bufnr = buffer })
  end
end

--- The switches say what a new server's buffers show, over what an earlier one
--- left.
local function on_attach(client, buffer)
  local options = config.get()
  vim.lsp.inlay_hint.enable(options.inlay_hints == true, { bufnr = buffer })
  code_lens(client, buffer, options.code_lens == true)
end

local function on_init(client, result)
  local options = config.get()
  if not options.semantic_tokens then client.server_capabilities.semanticTokensProvider = nil end
  local server = require('vlie.server').current
  if server and not warned_version then
    local message = M.version_warning(server, vim.tbl_get(result, 'serverInfo', 'version'),
      require('vlie.version'))
    if message then
      warned_version = true
      vim.notify(message, vim.log.levels.WARN)
    end
  end
end

local function report_settings(settings)
  for _, problem in ipairs(require('vlie.settings').validate(settings)) do
    if not reported[problem] then
      reported[problem] = true
      vim.notify('Vlie: ' .. problem .. '; it is ignored', vim.log.levels.WARN)
    end
  end
end

local function before_init(params, client_config)
  -- The client sends this very table, so invalid values leave it here.
  local settings = client_config.settings
  if settings and settings.vlie ~= nil then
    report_settings(settings)
    settings.vlie = require('vlie.settings').sanitize(settings).vlie
  end
  local capabilities = params.capabilities
  -- The server sends `vlie-lib:` documents to a client that can fetch them.
  capabilities.workspace = capabilities.workspace or {}
  capabilities.workspace.textDocumentContent = { dynamicRegistration = false }
  -- Pull diagnostics need refresh support when a project sync changes the
  -- classpath; a Neovim without it receives push diagnostics instead.
  local diagnostics = capabilities.workspace.diagnostics
  if not (diagnostics and diagnostics.refreshSupport) and capabilities.textDocument then
    capabilities.textDocument.diagnostic = nil
  end
  local trusted = require('vlie.trust').state(client_config.root_dir, settings)
  if trusted ~= nil then
    params.initializationOptions = vim.tbl_extend('force',
      type(params.initializationOptions) == 'table' and params.initializationOptions or {},
      { trusted = trusted })
  end
end

local function root_dir(buffer, on_dir)
  local name = vim.api.nvim_buf_get_name(buffer)
  if name == '' then return end
  local configured = vim.lsp.config.vlie.settings
  report_settings(configured)
  local settings = require('vlie.settings').sanitize(configured)
  local language = vim.bo[buffer].filetype
  if vim.tbl_get(settings, 'vlie', language, 'enabled') == false then return end
  local server = require('vlie.server')
  server.ensure(server.configured(settings), function(found, report)
    if found then
      on_dir(require('vlie.root').find(name))
    elseif not reported.server then
      reported.server = true
      vim.notify(report, vim.log.levels.ERROR)
    end
  end)
end

local function cmd(dispatchers, client_config)
  local server = require('vlie.server')
  local settings = (client_config or {}).settings
  local found = server.current or server.locate(server.configured(settings))
  if not found then error(server.report(), 0) end
  return vim.lsp.rpc.start({ found.path, 'lsp' }, dispatchers, {
    cwd = client_config and client_config.root_dir or nil,
    env = server.env(settings),
  })
end

---@type vim.lsp.Config
M.config = {
  cmd = cmd,
  filetypes = { 'java', 'kotlin' },
  root_dir = root_dir,
  settings = { vlie = vim.empty_dict() },
  handlers = handlers(),
  commands = { ['vlie.showReferences'] = show_references },
  before_init = before_init,
  on_init = on_init,
  on_attach = on_attach,
  on_exit = function(_, _, client_id)
    vim.schedule(function() require('vlie.progress').forget(client_id) end)
  end,
}

return M
