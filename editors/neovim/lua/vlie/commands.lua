-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- `:Vlie <subcommand>`, on the `vim.lsp` API.
local M = {}

local workspace = require('vlie.workspace')

--- The client of the current buffer's workspace, or a warning.
local function require_client()
  local found = workspace.of(0)
  if not found then
    vim.notify('Vlie: no server is running for this workspace', vim.log.levels.WARN)
  end
  return found
end

--- The settings of the workspace's client, or what a new one would get.
local function settings_of(found)
  return found and found.settings or vim.lsp.config.vlie.settings
end

local function attach_current(buffer)
  vim.api.nvim_exec_autocmds('FileType', { group = 'nvim.lsp.enable', buffer = buffer })
end

--- Start a new server for `plan.root` and give it back the buffers of the old
--- one, library documents included.
local function start_again(plan)
  local config = vim.deepcopy(vim.lsp.config.vlie)
  config.root_dir = plan.root
  local id = vim.lsp.start(config, { attach = false })
  local client = id and vim.lsp.get_client_by_id(id)
  if not client then return end
  for _, buffer in ipairs(plan.files) do
    if vim.api.nvim_buf_is_valid(buffer) then vim.lsp.buf_attach_client(buffer, id) end
  end
  if #plan.libraries == 0 then return end
  if not vim.wait(10000, function() return client.initialized == true end, 20) then
    vim.notify('Vlie: the new server is not ready for library documents', vim.log.levels.WARN)
    return
  end
  for _, buffer in ipairs(plan.libraries) do
    if vim.api.nvim_buf_is_valid(buffer) then require('vlie.library').attach(buffer, client) end
  end
end

--- Stop every Vlie client and start one again for each workspace.
function M.restart()
  local plans = {}
  for _, running in ipairs(workspace.clients()) do
    local plan = { root = workspace.root_of(running), files = {}, libraries = {} }
    for buffer in pairs(running.attached_buffers) do
      if vim.bo[buffer].buftype == '' then plan.files[#plan.files + 1] = buffer end
    end
    for _, buffer in ipairs(vim.api.nvim_list_bufs()) do
      if vim.b[buffer].vlie_client == running.id and vim.api.nvim_buf_is_loaded(buffer) then
        plan.libraries[#plan.libraries + 1] = buffer
      end
    end
    plans[#plans + 1] = plan
    running:stop()
  end
  if not vim.wait(5000, function() return #workspace.clients() == 0 end, 20) then
    for _, running in ipairs(workspace.clients()) do running:stop(true) end
    vim.wait(2000, function() return #workspace.clients() == 0 end, 20)
  end
  require('vlie.server').clear()
  if #plans == 0 then return attach_current(vim.api.nvim_get_current_buf()) end
  for _, plan in ipairs(plans) do
    local server = require('vlie.server')
    local settings = vim.lsp.config.vlie.settings
    server.ensure(server.configured(settings), function(found, report)
      if found then start_again(plan) else vim.notify(report, vim.log.levels.ERROR) end
    end, plan.root, settings)
  end
end

--- Sync the project model, refused untrusted and explained first (REQ-0756).
function M.sync()
  local found = require_client()
  if not found then return end
  local trust = require('vlie.trust')
  local root = workspace.root_of(found)
  if trust.state(root, found.settings) ~= true then
    vim.notify(trust.REFUSED .. ' Trust it with :Vlie trust.', vim.log.levels.WARN)
    return
  end
  if not trust.explained(root) then
    if not trust.explain(root) then return end
    local features = vim.tbl_get(found.server_capabilities or {}, 'experimental', 'vlie')
    local settings = vim.tbl_extend('force', {}, found.settings, {vlie = require('vlie.server').settings(found.settings.vlie, features)})
    found:notify('workspace/didChangeConfiguration', { settings = settings })
  end
  if not require('vlie.server').has(vim.tbl_get(found.server_capabilities or {}, 'experimental', 'vlie'), 'commands', 'vlie.sync') then
    vim.notify('Vlie: this server does not offer sync', vim.log.levels.WARN)
    return
  end
  local buffer = vim.api.nvim_get_current_buf()
  local arguments = found.attached_buffers[buffer] and { vim.uri_from_bufnr(buffer) } or {}
  found:request('workspace/executeCommand', { command = 'vlie.sync', arguments = arguments },
    function(err)
      if err then vim.notify('Vlie: ' .. err.message, vim.log.levels.ERROR) end
    end, found.attached_buffers[buffer] and buffer or nil)
end

--- Add the workspace root to the user's trust list, and restart to apply it.
function M.trust()
  local client, root = workspace.of(0)
  if not root then
    vim.notify('Vlie: this buffer has no workspace folder to trust', vim.log.levels.WARN)
    return
  end
  local server = require('vlie.server')
  local settings = settings_of(client)
  local found = client and client.config._vlie_server or server.for_root(root)
    or server.locate(server.configured(settings), root, settings)
  if not found then
    vim.notify(server.report(), vim.log.levels.ERROR)
    return
  end
  local question = ('Trust %s? A trusted workspace may run its build scripts and extensions.')
    :format(root)
  if vim.fn.confirm(question, '&Trust\n&Cancel', 2, 'Question') ~= 1 then return end
  local ok, result = require('vlie.trust').run(found.path, { '--grant', root }, root,
    server.env(settings))
  if not ok or result.code ~= 0 then
    local reason = not ok and tostring(result) or vim.trim(result.stderr or '')
    vim.notify('Vlie: cannot trust ' .. root .. ': ' .. reason, vim.log.levels.ERROR)
    return
  end
  vim.notify('Vlie: trusted ' .. root)
  M.restart()
end

function M.log()
  local path = vim.lsp.log.get_filename and vim.lsp.log.get_filename() or vim.lsp.get_log_path()
  vim.cmd.split(vim.fn.fnameescape(path))
end

--- What is running, one line each.
function M.info_lines()
  local found, root = workspace.of(0)
  local servers = require('vlie.server')
  local server = found and found.config._vlie_server or servers.for_root(root)
  local trusted, source = require('vlie.trust').state(root, settings_of(found))
  local lines = { 'Vlie plugin ' .. require('vlie.version') }
  lines[#lines + 1] = server
      and ('Server: %s %s (%s), %s'):format(server.path, server.version, server.source, servers.description(server))
      or 'Server: not found'
  if found then
    lines[#lines + 1] = 'Running: ' .. (vim.tbl_get(found.server_info or {}, 'version') or 'yes')
  else
    lines[#lines + 1] = 'Running: no'
  end
  lines[#lines + 1] = 'Root: ' .. (root or 'none')
  lines[#lines + 1] = 'Trust: ' .. (trusted == true and ('trusted (' .. source .. ')')
    or trusted == false and 'untrusted (option)' or 'not trusted')
  return lines
end

function M.info()
  vim.api.nvim_echo({ { table.concat(M.info_lines(), '\n') } }, true, {})
end

--- The settings in force and what each accepts.
function M.settings()
  local settings = require('vlie.settings')
  local configured = vim.tbl_get(vim.lsp.config.vlie.settings or {}, 'vlie') or {}
  local lines = { '# Set these under settings.vlie in vim.lsp.config("vlie", { ... }).' }
  local keys = vim.tbl_keys(vim.tbl_extend('keep', {}, settings.schema, settings.client_schema))
  table.sort(keys)
  for _, key in ipairs(keys) do
    local kind = settings.schema[key] or settings.client_schema[key]
    local value = vim.tbl_get(configured, unpack(vim.split(key, '.', { plain = true })))
    lines[#lines + 1] = ('vlie.%s: %s = %s'):format(key,
      type(kind) == 'table' and table.concat(kind, '|') or kind,
      value == nil and '(default)' or vim.inspect(value, { newline = ' ', indent = '' }))
  end
  vim.list_extend(lines, settings.validate({ vlie = configured }))
  require('vlie.debug').scratch('vlie-settings://', table.concat(lines, '\n'))
end

local function view(name)
  return function()
    local found = require_client()
    if found then require('vlie.debug').show(found, name) end
  end
end

M.subcommands = {
  ['sync'] = M.sync,
  ['restart'] = M.restart,
  ['trust'] = M.trust,
  ['log'] = M.log,
  ['info'] = M.info,
  ['settings'] = M.settings,
  ['syntax-tree'] = view('syntax-tree'),
  ['item-tree'] = view('item-tree'),
  ['metrics'] = view('metrics'),
}

--- The subcommands to offer: a debug view only when the server has it.
function M.complete(lead)
  local debug = require('vlie.debug')
  local found = workspace.of(0)
  local names = vim.tbl_filter(function(name)
    if debug.views[name] then return found ~= nil and debug.advertised(found, name) end
    return true
  end, vim.tbl_keys(M.subcommands))
  table.sort(names)
  return vim.tbl_filter(function(name) return vim.startswith(name, lead) end, names)
end

function M.run(name)
  local run = M.subcommands[name]
  if not run then
    vim.notify('Vlie: unknown subcommand ' .. name, vim.log.levels.ERROR)
    return
  end
  run()
end

return M
