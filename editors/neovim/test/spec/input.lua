-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The `vlie/inputRequest` handler in a real client, against a server that only
-- asks it.
local H = dofile(vim.env.VLIE_TEST_ROOT .. '/test/helper.lua')
H.load()

H.case('the client declares input requests and answers or dismisses them', function()
  local report = H.work .. '/input.json'
  local server = H.root .. '/../testing/input_server.py'
  local config = require('vlie.client').config

  -- The real prompt, with the keys a user would type waiting for it: accept
  -- the default the first time, leave with <Esc> the second.
  local input, prompts = vim.fn.input, {}
  local keys = { '\r', vim.keycode('<Esc>') }
  vim.fn.input = function(options)
    prompts[#prompts + 1] = { prompt = options.prompt, default = options.default }
    vim.api.nvim_feedkeys(keys[#prompts], 't', false)
    return input(options)
  end

  local client = assert(vim.lsp.start({
    name = 'vlie',
    cmd = { vim.env.VLIE_TEST_PYTHON, server, report },
    root_dir = H.work,
    before_init = config.before_init,
    on_init = config.on_init,
    handlers = config.handlers,
  }))
  local seen
  H.wait('both questions are answered', function()
    local file = io.open(report)
    if not file then return false end
    local ok, value = pcall(vim.json.decode, file:read('*a'))
    file:close()
    seen = ok and value or seen
    return seen ~= nil and #seen.answers == 2
  end, 30)
  vim.fn.input = input

  H.eq(seen.declared, true, 'capability')
  H.eq(seen.answers, { 'Old', vim.NIL }, 'answers')
  H.eq(prompts[1], { prompt = 'Change header: New name: ', default = 'Old' })
  vim.lsp.get_client_by_id(client):stop()
end)

H.run()
