-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

local function run()
  vim.opt.runtimepath:append(assert(vim.env.VLIE_NVIM_LSPCONFIG))
  vim.opt.runtimepath:append(assert(vim.env.VLIE_NVIM_CLIENT))
  vim.cmd('runtime plugin/vlie.lua')
  vim.cmd('filetype on')
  local sync_result
  local sync_tokens = {}
  local function progress(err, value, context)
    if value.value.kind == 'begin' and value.value.title:match('^Syncing ') then
      sync_tokens[value.token] = true
    elseif value.value.kind == 'end' and sync_tokens[value.token] then
      sync_result = value.value.message
    end
    vim.lsp.handlers['$/progress'](err, value, context)
  end
  require('lspconfig').vlie.setup({
    init_options = { trusted = true },
    settings = { vlie = { captureBuildDiagnostics = false } },
    handlers = { ['$/progress'] = progress },
  })
  vim.cmd.edit(vim.fn.fnameescape(vim.env.VLIE_E2E_PROJECT .. '/src/main/java/example/App.java'))
  local buffer = vim.api.nvim_get_current_buf()
  assert(vim.wait(60000, function()
    local clients = vim.lsp.get_clients({ bufnr = buffer, name = 'vlie' })
    return #clients == 1 and clients[1].initialized
  end, 100), 'Vlie did not attach')
  local client = vim.lsp.get_clients({ bufnr = buffer, name = 'vlie' })[1]
  local executable = vim.fn.fnamemodify(client.config.cmd[1], ':t'):lower()
  assert((executable == 'vlie' or executable == 'vlie.exe') and client.config.cmd[2] == 'lsp', vim.inspect(client.config.cmd))
  if vim.env.VLIE_E2E_BINARY then
    assert(vim.fn.exepath(client.config.cmd[1]) == vim.env.VLIE_E2E_BINARY, 'Unexpected release CLI')
  end
  assert(vim.fn.filereadable(vim.env.VLIE_E2E_PROJECT .. '/.vlie/project.json') == 0)
  client:request('workspace/executeCommand', { command = 'vlie.sync', arguments = {} }, function(err)
    assert(not err, vim.inspect(err))
  end, buffer)
  assert(vim.wait(180000, function() return sync_result ~= nil end, 100), 'Project sync did not finish')
  assert(sync_result == 'Synced', 'Project sync ended with: ' .. sync_result)
  print('Vlie project sync completed')
  local position = {
    textDocument = vim.lsp.util.make_text_document_params(buffer),
    position = { line = 8, character = 24 },
  }
  local function await_answer(method, predicate)
    local deadline = vim.uv.hrtime() + 180 * 1000000000
    repeat
      local response = client:request_sync(method, position, 3000, buffer)
      if response and predicate(response.result) then return end
      vim.wait(250)
    until vim.uv.hrtime() >= deadline
    error('No dependency answer for ' .. method)
  end
  await_answer('textDocument/definition', function(targets)
    if type(targets) ~= 'table' then return false end
    if targets.uri or targets.targetUri then targets = { targets } end
    for _, target in ipairs(targets) do
      if (target.uri or target.targetUri):match('/StringUtils%.java$') then return true end
    end
    return false
  end)
  print('Vlie dependency definition arrived')
  await_answer('textDocument/hover', function(hover)
    return type(hover) == 'table' and vim.inspect(hover.contents):match('StringUtils')
  end)
  local diagnostic_arrived = vim.wait(180000, function()
    local diagnostics = vim.diagnostic.get(buffer)
    return #diagnostics == 1 and diagnostics[1].code == 'J08001' and
      diagnostics[1].lnum == 9 and diagnostics[1].severity == vim.diagnostic.severity.ERROR
  end, 250)
  assert(diagnostic_arrived, 'Expected only J08001, got ' .. vim.inspect(vim.diagnostic.get(buffer)))
end

local ok, failure = xpcall(run, debug.traceback)
if not ok then
  io.stderr:write(failure .. '\n')
  vim.cmd('cquit')
else
  print('Vlie dependency navigation and the deliberate diagnostic arrived')
  vim.cmd('qa!')
end
