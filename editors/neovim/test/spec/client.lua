-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The client against a real `vlie lsp`, on a project without a build.
local H = dofile(vim.env.VLIE_TEST_ROOT .. '/test/helper.lua')
H.load()
require('vlie').setup({server = {path = assert(H.binary)}})

local statuses = {}
vim.api.nvim_create_autocmd('User', {
  pattern = 'VlieStatus',
  callback = function() statuses[#statuses + 1] = require('vlie').statusline() end,
})

local repo = H.project('app', {
  ['src/main/java/example/App.java'] = [[
package example;

public class App {
    static String greet(String name) {
        return "hi " + name;
    }

    void run() {
        greet("you");
    }
}
]],
  ['src/main/kotlin/example/Main.kt'] = 'package example\n\nfun main() {\n    println("hi")\n}\n',
})
local app = repo .. '/src/main/java/example/App.java'

vim.lsp.config('vlie', { settings = { vlie = { formatOnSave = true } } })
vim.lsp.enable('vlie')

local client, buffer

H.case('the server starts at the root and reports the plugin version', function()
  client, buffer = H.open(app)
  H.eq(client.root_dir or client.config.root_dir, repo, 'root')
  H.eq(client.server_info.version, require('vlie.version'))
  H.eq(require('vlie.server').current.source, 'setting')
  assert(vim.lsp.inlay_hint.is_enabled({ bufnr = buffer }), 'inlay hints are off')
  H.eq(H.noted('Vlie ' .. require('vlie.version') .. ' started'), nil, 'version warning')
end)

H.case('indexing shows in the statusline and ends', function()
  H.wait('indexing ends', function()
    return #statuses > 0 and require('vlie').statusline() == ''
  end)
  assert(vim.iter(statuses):any(function(s) return s:find('Vlie: Indexing', 1, true) end),
    vim.inspect(statuses))
end)

H.case('Kotlin files join the same client', function()
  local kotlin = H.open(repo .. '/src/main/kotlin/example/Main.kt')
  H.eq(kotlin.id, client.id)
  vim.api.nvim_set_current_buf(buffer)
end)

local function definition(marker, offset)
  local result = H.request(client, buffer, 'textDocument/definition', {
    textDocument = { uri = vim.uri_from_bufnr(buffer) },
    position = H.position(buffer, marker, offset),
  })
  if not result then return nil end
  local location = result.uri and result or result[1] or result.targetUri and result
  return location
end

H.case('a library definition opens a read-only buffer that stays served', function()
  local location
  H.wait('the JDK definition', function()
    location = definition('String greet')
    return location ~= nil
  end, 120)
  local uri = location.uri or location.targetUri
  assert(vim.startswith(uri, 'vlie-lib:'), uri)
  assert(vim.lsp.util.show_document(location, client.offset_encoding, { focus = true }))
  local library = vim.api.nvim_get_current_buf()
  H.eq(vim.api.nvim_buf_get_name(library), uri)
  local text = vim.api.nvim_buf_get_lines(library, 0, -1, false)
  assert(table.concat(text, '\n'):find('class String', 1, true), 'no source')
  H.eq(vim.bo[library].modifiable, false)
  H.eq(vim.bo[library].readonly, true)
  H.eq(vim.bo[library].buftype, 'nofile')
  H.eq(vim.bo[library].filetype, 'java')
  H.wait('the library attaches', function()
    return #vim.lsp.get_clients({ bufnr = library, name = 'vlie' }) == 1
  end, 10)
  H.eq(#vim.lsp.get_clients({ name = 'vlie' }), 1, 'clients')
  assert(H.request(client, library, 'textDocument/documentSymbol',
    { textDocument = { uri = uri } }), 'no symbols in the library')

  vim.bo[library].modifiable = true
  vim.api.nvim_buf_set_lines(library, 0, -1, false, { 'stale' })
  vim.bo[library].modifiable = false
  client.handlers['workspace/textDocumentContent/refresh'](nil, { uri = uri },
    { client_id = client.id, method = 'workspace/textDocumentContent/refresh' })
  H.wait('the refresh', function()
    return vim.api.nvim_buf_line_count(library) == #text
  end, 10)
  vim.api.nvim_set_current_buf(buffer)
end)

H.case('the reference lens command fills the quickfix list', function()
  local location = { uri = vim.uri_from_bufnr(buffer),
    range = { start = { line = 3, character = 18 }, ['end'] = { line = 3, character = 23 } } }
  client:exec_cmd({ title = '1 reference', command = 'vlie.showReferences',
    arguments = { location.uri, location.range.start, { location } } }, { bufnr = buffer })
  H.eq(#vim.fn.getqflist(), 1)
  vim.cmd('cclose')
  vim.api.nvim_set_current_buf(buffer)
end)

local function scratch(name)
  local found = vim.fn.bufnr(name)
  return found ~= -1 and table.concat(vim.api.nvim_buf_get_lines(found, 0, -1, false), '\n')
end

H.case('the debug views open in read-only scratch buffers', function()
  local offered = vim.fn.getcompletion('Vlie ', 'cmdline')
  H.eq(offered, { 'info', 'item-tree', 'log', 'metrics', 'restart', 'settings', 'sync',
    'syntax-tree', 'trust' })
  for view, name in pairs({
    ['syntax-tree'] = 'vlie-debug://syntax-tree/App.java',
    ['item-tree'] = 'vlie-debug://item-tree/App.java',
    ['metrics'] = 'vlie-debug://metrics',
  }) do
    vim.api.nvim_set_current_buf(buffer)
    vim.cmd('Vlie ' .. view)
    H.wait(view, function() return (scratch(name) or '') ~= '' end, 30)
    H.eq(vim.bo[vim.fn.bufnr(name)].modifiable, false, view)
    vim.cmd('only')
  end
  assert(scratch('vlie-debug://metrics'):find('"files"', 1, true))
  vim.api.nvim_set_current_buf(buffer)
end)

H.case(':Vlie info, settings and log', function()
  local info = table.concat(require('vlie.commands').info_lines(), '\n')
  for _, part in ipairs({ 'Server: ', '(setting)', 'Running: ' .. require('vlie.version'),
      'Root: ' .. repo, 'Trust: not trusted' }) do
    assert(info:find(part, 1, true), part .. ' is missing from ' .. info)
  end
  vim.cmd('Vlie settings')
  assert(scratch('vlie-settings://'):find('vlie.formatOnSave: boolean = true', 1, true))
  vim.cmd('only')
  vim.cmd('Vlie log')
  H.eq(vim.api.nvim_buf_get_name(0):match('lsp%.log$'), 'lsp.log')
  vim.cmd('only')
  vim.api.nvim_set_current_buf(buffer)
end)

H.case(':checkhealth vlie reports the binary, version, trust, model and parsers', function()
  vim.cmd('checkhealth vlie')
  -- Newer Neovim runs the checks after the command returns.
  local report
  H.wait('the report', function()
    report = table.concat(vim.api.nvim_buf_get_lines(0, 0, -1, false), '\n')
    return report:find('Vlie Tree-sitter', 1, true) ~= nil and report:find('vlie_java', 1, true) ~= nil
  end, 60)
  for _, part in ipairs({ 'server: ', '(setting)', 'version ' .. require('vlie.version'), 'is not trusted',
      'project model: none', 'vlie_java' }) do
    assert(report:find(part, 1, true), part .. ' is missing from ' .. report)
  end
  vim.cmd('bwipeout!')
  vim.api.nvim_set_current_buf(buffer)
end)

H.case('format on save formats through the server', function()
  -- Neovim gives `willSaveWaitUntil` one second and then saves the text as it
  -- is, which a loaded machine can exceed, so the save is repeated.
  H.wait('a formatted save', function()
    vim.api.nvim_buf_set_lines(buffer, 7, 10, false,
      { '    void run() {', '              greet("you");', '    }' })
    vim.cmd('write')
    return vim.api.nvim_buf_get_lines(buffer, 8, 9, false)[1] == '        greet("you");'
  end, 60)
end)

H.case('the show-log prompt of a failed sync offers the log and a retry', function()
  local params = { type = 1, message = 'No Maven wrapper or system Maven found',
    actions = { { title = 'Show Log' }, { title = 'Retry' } } }
  local choice = 2
  local confirm = vim.fn.confirm
  vim.fn.confirm = function(message, buttons)
    H.eq(message, params.message)
    H.eq(buttons, '&Show Log\n&Retry')
    return choice
  end
  local answer = client.handlers['window/showMessageRequest']
  H.eq(answer(nil, params, { client_id = client.id }), params.actions[2])
  choice = 0
  H.eq(answer(nil, params, { client_id = client.id }), vim.NIL)
  vim.fn.confirm = confirm
end)

H.case(':Vlie restart starts a new server and reattaches', function()
  local old = client.id
  vim.cmd('Vlie restart')
  client = H.open(app)
  assert(client.id ~= old, 'the client was not replaced')
end)

H.case('a server of another compatible release starts silently, and the switches apply', function()
  package.loaded['vlie.version'] = '9.9.9'
  require('vlie.config').set({ semantic_tokens = false, inlay_hints = false })
  vim.cmd('Vlie restart')
  client, buffer = H.open(app)
  H.eq(client.server_capabilities.semanticTokensProvider, nil)
  vim.cmd('Vlie restart')
  client = H.open(app)
  local warnings = vim.tbl_filter(function(n) return n.message:find('reports version') end, H.notes)
  H.eq(#warnings, 0, 'compatible version warnings')
end)

H.run()
