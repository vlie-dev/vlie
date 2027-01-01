-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Accepting a completion runs `vlie.completion.accepted` and adds the import,
-- with Neovim's completion and, where `VLIE_TEST_PLUGINS` holds them, nvim-cmp
-- and blink.cmp. A second Neovim is driven by its keys.
local H = dofile(vim.env.VLIE_TEST_ROOT .. '/test/helper.lua')

local plugins = vim.env.VLIE_TEST_PLUGINS

local repo = H.project('completion', {
  -- A four-space body, spelled so that no line here ends in a space.
  ['src/main/java/example/App.java'] = 'package example;\n\nclass App {\n    void run() {\n'
    .. string.rep(' ', 8) .. '\n    }\n}\n',
  -- Two types to import, so that the second one can be ranked first.
  ['src/main/java/example/other/AbAlpha.java'] = 'package example.other;\n\npublic class AbAlpha {}\n',
  ['src/main/java/example/other/AbBeta.java'] = 'package example.other;\n\npublic class AbBeta {}\n',
})
local app = repo .. '/src/main/java/example/App.java'

local SETUP = {
  builtin = [[
    vim.o.completeopt = 'menu,menuone,noselect'
    vim.api.nvim_create_autocmd('LspAttach', { callback = function(event)
      vim.lsp.completion.enable(true, event.data.client_id, event.buf)
    end })
  ]],
  cmp = [[
    local cmp = require('cmp')
    vim.lsp.config('*', { capabilities = require('cmp_nvim_lsp').default_capabilities() })
    require('cmp_nvim_lsp').setup()
    cmp.setup({
      sources = { { name = 'nvim_lsp' } },
      mapping = { ['<C-y>'] = cmp.mapping.confirm({ select = true }),
        ['<C-n>'] = cmp.mapping.select_next_item(),
        ['<C-Space>'] = cmp.mapping.complete() },
    })
  ]],
  blink = [[
    -- An item accepted before its resolve answers loses its import after
    -- blink's 100 ms, which a loaded machine exceeds (see the README).
    require('blink.cmp').setup({ fuzzy = { implementation = 'lua' },
      completion = {
        accept = { resolve_timeout_ms = 30000 },
        -- Previewing intermediate items edits the query and can close the
        -- menu before acceptance. Only <C-y> should change the typed text.
        list = { selection = { auto_insert = false } },
      },
      keymap = { preset = 'default' }, sources = { default = { 'lsp' } } })
  ]],
}

local ADDED = {
  cmp = { 'nvim-cmp', 'cmp-nvim-lsp' },
  blink = { 'blink.cmp' },
  builtin = {},
}

--- The selected label and a key that changes even between identical labels.
--- A closed menu has no next item to select.
local SELECTED = {
  builtin = [[
    if vim.fn.pumvisible() == 0 then return false end
    local info = vim.fn.complete_info({ 'selected', 'items' })
    local item = info.selected >= 0 and info.items[info.selected + 1]
    local label = item and vim.tbl_get(item.user_data, 'nvim', 'lsp', 'completion_item', 'label')
    return { label or '', info.selected }
  ]],
  cmp = [[
    local cmp = require('cmp')
    if not cmp.visible() then return false end
    local entry = cmp.get_selected_entry()
    return entry and { entry.completion_item.label, entry.id } or { '', 0 }
  ]],
  blink = [[
    local blink = require('blink.cmp')
    if not blink.is_menu_visible() then return false end
    local item = blink.get_selected_item()
    return { item and item.label or '', blink.get_selected_item_idx() or 0 }
  ]],
}

--- What the editor shows, for a failure that comes from its state.
local STATE = [[
  local blink = package.loaded['blink.cmp'] and require('blink.cmp')
  return vim.inspect({
    mode = vim.fn.mode(1),
    line = vim.api.nvim_get_current_line(),
    popup = vim.fn.pumvisible() == 1,
    blink = blink and {
      visible = blink.is_menu_visible(),
      items = vim.tbl_map(function(item) return item.label end, blink.get_items()),
    },
    wire = vim.tbl_map(function(e)
      return { e.method, e.answered, e.error, e.result and #(e.result.items or e.result) }
    end, _G.wire),
  })
]]

--- Record what crosses the wire for the commands and resolves.
local RECORD = [[
  local client = vim.lsp.get_clients({ name = 'vlie' })[1]
  _G.wire = {}
  local request = client.rpc.request
  client.rpc.request = function(method, params, callback, ...)
    local entry = { method = method, params = vim.deepcopy(params) }
    _G.wire[#_G.wire + 1] = entry
    return request(method, params, function(err, result, ...)
      entry.answered, entry.error, entry.result = true, err, vim.deepcopy(result)
      return callback(err, result, ...)
    end, ...)
  end
]]

local function drive(engine, child)
  local function lua(code, ...)
    return vim.rpcrequest(child, 'nvim_exec_lua', code, { ... })
  end
  local function wait(what, code, seconds)
    H.wait(what, function() return lua(code) == true end, seconds or 60)
  end
  local paths = {}
  for _, name in ipairs(ADDED[engine]) do paths[#paths + 1] = plugins .. '/' .. name end
  lua([[
    local root, paths = ...
    vim.opt.runtimepath:prepend(root)
    vim.opt.runtimepath:append(root .. '/after')
    for _, path in ipairs(paths) do
      vim.opt.runtimepath:append(path)
      for _, file in ipairs(vim.fn.glob(path .. '/plugin/**/*.{lua,vim}', true, true)) do
        vim.cmd.source(file)
      end
    end
    vim.cmd('runtime plugin/vlie.lua')
    require('vlie').setup({server = {path = assert(vim.env.VLIE_TEST_BINARY)}})
    vim.cmd('filetype plugin indent on')
  ]], H.root, paths)
  -- A message prompt (`-- More --`, hit-enter) would hold a request until a
  -- key answered it.
  lua([[
    vim.o.more = false
    pcall(function() vim.o.messagesopt = 'wait:0,history:500' end)
  ]])
  lua(SETUP[engine])
  lua([[
    local file = ...
    vim.lsp.enable('vlie')
    vim.cmd.edit(file)
    vim.api.nvim_win_set_cursor(0, { 5, 8 })
  ]], app)
  wait('attach', [[local c = vim.lsp.get_clients({ name = 'vlie' })[1]
    return c ~= nil and c.initialized == true]])
  -- Ready once indexing has ended and both types are offered. A request that
  -- races indexing is answered "project changed".
  local OFFERED = [[
    local client = vim.lsp.get_clients({ name = 'vlie' })[1]
    if require('vlie').statusline() ~= '' then return false end
    local row = vim.api.nvim_win_get_cursor(0)[1] - 1
    local before = vim.api.nvim_buf_get_lines(0, row, row + 1, false)[1]
    vim.api.nvim_buf_set_lines(0, row, row + 1, false, { '        Ab' })
    local response = client:request_sync('textDocument/completion', {
      textDocument = { uri = vim.uri_from_bufnr(0) },
      position = { line = row, character = 10 } }, 10000, 0)
    vim.api.nvim_buf_set_lines(0, row, row + 1, false, { before })
    local items = response and response.result and (response.result.items or response.result) or {}
    local labels = {}
    for _, item in ipairs(items) do
      if item.label == 'AbAlpha' or item.label == 'AbBeta' then
        labels[#labels + 1] = item.label
        _G.listed = _G.listed or {}
        _G.listed[item.label] = item
      end
    end
    _G.order = labels
    return #labels == 2
  ]]
  wait('the classpath', OFFERED, 180)
  H.eq(lua('return _G.order'), { 'AbAlpha', 'AbBeta' }, 'before')
  local listed = lua('return _G.listed.AbBeta')
  H.eq(listed.additionalTextEdits, nil, 'the import is lazy')
  H.eq(listed.command.command, 'vlie.completion.accepted')
  lua(RECORD)
  lua([[vim.api.nvim_win_set_cursor(0, { 5, 8 })]])
  vim.rpcrequest(child, 'nvim_input', 'AAb')
  wait('the typed text', [[return vim.api.nvim_get_current_line() == '        Ab']], 30)
  if engine == 'builtin' then
    lua([[local get = vim.lsp.completion.get or vim.lsp.completion.trigger
      vim.schedule(get)]])
    local shown = vim.wait(30000, function() return lua([[return vim.fn.pumvisible() == 1]]) end, 100)
    assert(shown, 'no menu: ' .. lua([[return vim.inspect({ mode = vim.fn.mode(),
      line = vim.api.nvim_get_current_line(), wire = vim.tbl_map(function(e)
        return { e.method, e.answered, e.error,
          e.result and #(e.result.items or e.result) }
      end, _G.wire) })]]))
  elseif engine == 'cmp' then
    vim.rpcrequest(child, 'nvim_input', '<C-Space>')
    wait('the menu', [[return require('cmp').visible() and #require('cmp').get_entries() >= 2]], 30)
  else
    wait('the menu', [[return require('blink.cmp').is_menu_visible()]], 30)
  end
  -- nvim_input queues a key. Advance only when the editor has applied the
  -- previous one. Accept the target without waiting for its resolve.
  local visited = {}
  local selected = vim.wait(1000, function()
    local current = lua(SELECTED[engine])
    if not current then error('menu closed during selection: ' .. lua(STATE)) end
    if current[1] == 'AbBeta' then return true end
    if not visited[current[2]] then
      visited[current[2]] = true
      vim.rpcrequest(child, 'nvim_input', '<C-n>')
    end
    return false
  end, 10)
  if not selected then error('could not select AbBeta: ' .. lua(STATE)) end
  if engine == 'blink' then
    H.eq(lua('return vim.api.nvim_get_current_line()'), '        Ab', 'before accepting')
  end
  vim.rpcrequest(child, 'nvim_input', '<C-y>')
  local ok = vim.wait(20000, function()
    return lua([[
      local text = table.concat(vim.api.nvim_buf_get_lines(0, 0, -1, false), '\n')
      return text:find('import example.other.AbBeta;', 1, true) ~= nil
        and text:find('\n        AbBeta\n', 1, true) ~= nil
        and vim.iter(_G.wire):any(function(e)
          return e.method == 'workspace/executeCommand' and e.answered == true
        end)]])
  end, 100)
  local text = lua([[return table.concat(vim.api.nvim_buf_get_lines(0, 0, -1, false), '\n')]])
  local wire = lua([[return vim.tbl_map(function(e)
    return { method = e.method, command = e.params.command, arguments = e.params.arguments,
      answered = e.answered, error = e.error, label = e.params.label }
  end, vim.tbl_filter(function(e)
    return e.method == 'workspace/executeCommand' or e.method == 'completionItem/resolve'
  end, _G.wire))]])
  assert(ok, ('%s\n%s\n%s'):format(text, vim.inspect(wire),
    lua([[return vim.fn.execute('messages')]])))
  local commands = vim.tbl_filter(function(e) return e.method == 'workspace/executeCommand' end, wire)
  H.eq(#commands, 1, 'commands')
  H.eq(commands[1].command, 'vlie.completion.accepted')
  H.eq(commands[1].arguments, listed.command.arguments, 'the accepted symbol')
  H.eq(commands[1].error, nil)
  assert(vim.iter(wire):any(function(e)
    return e.method == 'completionItem/resolve' and e.label == 'AbBeta'
  end), 'the import was not resolved: ' .. vim.inspect(wire))
  -- The server remembers the symbol and ranks it first from now on.
  lua([[
    vim.cmd('stopinsert')
    vim.api.nvim_win_set_cursor(0, { vim.fn.search('void run'), 0 })
    vim.cmd('normal! o')
  ]])
  lua([[vim.api.nvim_win_set_cursor(0, { vim.fn.search('void run') + 1, 0 })]])
  wait('the new ranking', 'if not (function() ' .. OFFERED .. ' end)() then return false end '
    .. [[return _G.order[1] == 'AbBeta']], 60)
end

local function accept(engine)
  -- `-n`: each child is stopped with the file modified, and the next one would
  -- wait at the prompt about the swap file it left.
  local child = vim.fn.jobstart({ vim.v.progpath, '--embed', '--headless', '-n', '-u', 'NONE',
    '-i', 'NONE' }, { rpc = true })
  local passed, failure = xpcall(drive, debug.traceback, engine, child)
  -- A child that waits at a prompt answers no request.
  local stopped, leftover = true, nil
  if not vim.rpcrequest(child, 'nvim_get_mode').blocking then
    stopped, leftover = pcall(vim.rpcrequest, child, 'nvim_exec_lua',
      'dofile(...).stop_servers()', { H.root .. '/test/helper.lua' })
  end
  vim.fn.jobstop(child)
  assert(passed, failure)
  assert(stopped, leftover)
end

H.case('built-in completion adds the import and runs the command', function() accept('builtin') end)
for _, engine in ipairs({ 'cmp', 'blink' }) do
  if plugins then
    H.case(engine .. ' adds the import and runs the command', function() accept(engine) end)
  elseif vim.env.VLIE_TEST_REQUIRE then
    H.case(engine, function() error('VLIE_TEST_PLUGINS is required') end)
  else
    print('skip ' .. engine .. ': VLIE_TEST_PLUGINS is not set')
  end
end

H.run()
