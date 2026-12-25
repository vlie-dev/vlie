-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Two workspaces in one Neovim: which server a command takes, what restart
-- gives back to whom, and the client's switches, against a real `vlie lsp`.
local H = dofile(vim.env.VLIE_TEST_ROOT .. '/test/helper.lua')
H.load()
require('vlie').setup({server = {path = assert(H.binary)}})

local requested = {}
vim.api.nvim_create_autocmd('LspRequest', { callback = function(event)
  local request = event.data.request
  if request.type == 'pending' then
    local seen = requested[event.data.client_id] or {}
    seen[request.method] = (seen[request.method] or 0) + 1
    requested[event.data.client_id] = seen
  end
end })

local APP = [[
package example;

public class App {
    static String greet(String name) {
        return "hi " + name;
    }

    void run() {
        greet("you");
    }
}
]]
local one = H.project('one', { ['src/main/java/example/App.java'] = APP })
local two = H.project('two', { ['src/main/java/example/App.java'] = APP })

vim.lsp.enable('vlie')

local first, first_buffer, second, second_buffer, library

local function same_root(client, root)
  H.eq(vim.uv.fs_realpath(client.root_dir or client.config.root_dir), root, 'root')
end

H.case('each workspace has its own client, and a buffer takes its own', function()
  first, first_buffer = H.open(one .. '/src/main/java/example/App.java')
  second, second_buffer = H.open(two .. '/src/main/java/example/App.java')
  assert(first.id ~= second.id, 'one client for two roots')
  local workspace = require('vlie.workspace')
  H.eq(workspace.of(first_buffer).id, first.id)
  H.eq(workspace.of(second_buffer).id, second.id)
end)

H.case('an unattached buffer never takes another workspace', function()
  local workspace = require('vlie.workspace')
  local third = H.project('three', { ['A.java'] = 'class A {}\n' })
  local loose = vim.fn.bufadd(third .. '/A.java')
  vim.fn.bufload(loose)
  local client, root = workspace.of(loose)
  H.eq(client, nil, 'a file of a third root')
  H.eq(root, third)
  H.eq(workspace.of(vim.api.nvim_create_buf(true, true)), nil, 'a scratch buffer, two servers')
  local unloaded = vim.api.nvim_create_buf(true, false)
  vim.api.nvim_buf_set_name(unloaded, one .. '/Other.java')
  H.eq(workspace.of(unloaded).id, first.id, 'an unattached file of the first root')

  H.notes = {}
  vim.api.nvim_set_current_buf(loose)
  H.eq(workspace.of(0), nil)
  for _, command in ipairs({ 'sync', 'metrics' }) do
    vim.cmd('Vlie ' .. command)
  end
  H.eq(#vim.tbl_filter(function(n) return n.message:find('for this workspace', 1, true) end,
    H.notes), 2, vim.inspect(H.notes))
  local info = table.concat(require('vlie.commands').info_lines(), '\n')
  assert(info:find('Root: ' .. third, 1, true), info)
  vim.api.nvim_set_current_buf(first_buffer)
end)

local function open_library(client, buffer)
  local location
  H.wait('the JDK definition', function()
    -- While the server indexes, a request is answered "project changed".
    local answered, result = pcall(H.request, client, buffer, 'textDocument/definition', {
      textDocument = { uri = vim.uri_from_bufnr(buffer) },
      position = H.position(buffer, 'String greet'),
    })
    if not answered then return false end
    location = result and (result[1] or result)
    return location ~= nil and (location.uri or location.targetUri) ~= nil
  end, 120)
  vim.api.nvim_set_current_buf(buffer)
  assert(vim.lsp.util.show_document(location, client.offset_encoding, { focus = true }))
  return vim.api.nvim_get_current_buf()
end

local function stale(buffer)
  vim.bo[buffer].readonly = false
  vim.bo[buffer].modifiable = true
  vim.api.nvim_buf_set_lines(buffer, 0, -1, false, { 'stale' })
  vim.bo[buffer].modifiable = false
  vim.bo[buffer].modified = false
end

local function refresh(client, buffer)
  client.handlers['workspace/textDocumentContent/refresh'](nil,
    { uri = vim.api.nvim_buf_get_name(buffer) },
    { client_id = client.id, method = 'workspace/textDocumentContent/refresh' })
  vim.wait(1000, function() return vim.api.nvim_buf_line_count(buffer) > 1 end, 20)
  return vim.api.nvim_buf_line_count(buffer)
end

H.case('only the client that owns a library document refreshes it', function()
  library = open_library(second, second_buffer)
  H.eq(vim.b[library].vlie_client, second.id, 'owner')
  stale(library)
  H.eq(refresh(first, library), 1, 'another client')
  assert(refresh(second, library) > 1, 'the owner')
  vim.api.nvim_set_current_buf(first_buffer)
end)

H.case('restart gives each workspace its buffers and library documents back', function()
  local old_first, old_second = first.id, second.id
  vim.cmd('Vlie restart')
  local workspace = require('vlie.workspace')
  H.wait('both servers', function()
    local a, b = workspace.of(first_buffer), workspace.of(second_buffer)
    local lib = vim.lsp.get_clients({ bufnr = library, name = 'vlie' })
    return a ~= nil and b ~= nil and a.initialized and b.initialized and #lib == 1
  end)
  first, second = workspace.of(first_buffer), workspace.of(second_buffer)
  assert(first.id ~= old_first and second.id ~= old_second, 'the clients were not replaced')
  same_root(first, one)
  same_root(second, two)
  H.eq(#vim.lsp.get_clients({ name = 'vlie' }), 2, 'clients')
  H.eq(vim.b[library].vlie_client, second.id, 'owner')
  H.eq(vim.lsp.get_clients({ bufnr = library, name = 'vlie' })[1].id, second.id)
  stale(library)
  assert(refresh(second, library) > 1, 'the new owner refreshes')
  assert(H.request(second, library, 'textDocument/documentSymbol',
    { textDocument = { uri = vim.api.nvim_buf_get_name(library) } }), 'no symbols')
end)

H.case('inlay hints and code lenses follow their switches across a restart', function()
  local workspace = require('vlie.workspace')
  H.wait('a lens request', function()
    return (requested[first.id] or {})['textDocument/codeLens'] ~= nil
  end, 30)
  H.eq(vim.lsp.inlay_hint.is_enabled({ bufnr = first_buffer }), true)

  local function restart_with(options)
    require('vlie.config').set(options)
    local old = workspace.of(first_buffer).id
    vim.api.nvim_set_current_buf(first_buffer)
    vim.cmd('Vlie restart')
    H.wait('the new server', function()
      local client = workspace.of(first_buffer)
      return client ~= nil and client.id ~= old and client.initialized
        and client.attached_buffers[first_buffer] ~= nil
    end)
    first = workspace.of(first_buffer)
    vim.wait(1500)
  end

  restart_with({ inlay_hints = false, code_lens = false })
  H.eq(vim.lsp.inlay_hint.is_enabled({ bufnr = first_buffer }), false, 'inlay hints off')
  vim.api.nvim_exec_autocmds('BufEnter', { buffer = first_buffer })
  vim.wait(500)
  H.eq((requested[first.id] or {})['textDocument/codeLens'], nil, 'lens requests when off')

  restart_with({ inlay_hints = true, code_lens = true })
  H.eq(vim.lsp.inlay_hint.is_enabled({ bufnr = first_buffer }), true, 'inlay hints on')
  H.wait('a lens request again', function()
    vim.api.nvim_exec_autocmds('BufEnter', { buffer = first_buffer })
    return (requested[first.id] or {})['textDocument/codeLens'] ~= nil
  end, 30)
  H.wait('the lenses', function()
    -- 0.11 takes the buffer, later releases a filter.
    local lenses = vim.lsp.codelens.enable and vim.lsp.codelens.get({ bufnr = first_buffer })
      or vim.lsp.codelens.get(first_buffer)
    return #lenses > 0
  end, 60)
end)

H.case('the server reads the settings, and a change of them', function()
  local function hints()
    return H.request(first, first_buffer, 'textDocument/inlayHint', {
      textDocument = { uri = vim.uri_from_bufnr(first_buffer) },
      range = { start = { line = 0, character = 0 }, ['end'] = { line = 11, character = 0 } },
    }) or {}
  end
  H.wait('parameter name hints', function() return #hints() > 0 end, 60)
  first.settings.vlie = { inlayHints = { parameterNames = false, types = false } }
  first:notify('workspace/didChangeConfiguration', { settings = first.settings })
  H.wait('no hints', function() return #hints() == 0 end, 30)
end)

H.case('invalid settings are reported and reach nothing', function()
  local settings = require('vlie.settings')
  local server = require('vlie.server')
  local broken = { vlie = { server = { path = 42, env = { A = 1, B = 'b' } }, sync = 'never',
    formatOnSave = 'yes', java = { enabled = 'no' } } }
  H.eq(#settings.validate(broken), 5, vim.inspect(settings.validate(broken)))
  local clean = settings.sanitize(broken).vlie
  H.eq({ clean.sync, clean.formatOnSave, clean.java.enabled, clean.server.path, clean.server.env },
    {})
  H.eq(server.configured(broken), H.binary)
  H.eq(server.env(broken), nil)
  vim.lsp.config('vlie', { settings = broken })
  H.notes = {}
  local old = first.id
  vim.api.nvim_set_current_buf(first_buffer)
  vim.cmd('Vlie restart')
  local workspace = require('vlie.workspace')
  H.wait('the new server', function()
    local client = workspace.of(first_buffer)
    return client ~= nil and client.id ~= old and client.initialized
  end)
  first = workspace.of(first_buffer)
  H.eq(first.settings.vlie.sync, nil)
  assert(H.noted('vlie.server.path must be a string'), vim.inspect(H.notes))
end)

H.case('a server question is answered with the chosen action', function()
  local params = { type = 3, message = 'Pick one', actions = { { title = 'A' }, { title = 'B' } } }
  local ask = vim.fn.inputlist
  local select = vim.ui.select
  vim.fn.inputlist = function() return 2 end
  vim.ui.select = function(items, _, done) done(items[2], 2) end
  local answer = first.handlers['window/showMessageRequest'](nil, params,
    { client_id = first.id, method = 'window/showMessageRequest' })
  vim.fn.inputlist, vim.ui.select = ask, select
  H.eq(answer, params.actions[2])
end)

H.case('the legend beyond the LSP has highlight links a color scheme keeps', function()
  local links = require('vlie.highlights').links
  local function link(group)
    return vim.api.nvim_get_hl(0, { name = group, link = true }).link
  end
  for group, target in pairs(links) do H.eq(link(group), target, group) end
  for _, modifier in ipairs({ 'smartCast', 'mutable', 'extension', 'nullable', 'platformType' }) do
    H.eq(link('@lsp.mod.' .. modifier) ~= nil, true, modifier)
  end
  vim.cmd('colorscheme default')
  for group, target in pairs(links) do H.eq(link(group), target, group .. ' after a change') end
  vim.api.nvim_set_hl(0, '@lsp.mod.smartCast', { link = 'Error' })
  require('vlie.highlights').define()
  H.eq(link('@lsp.mod.smartCast'), 'Error', 'the user wins')
end)

H.run()
