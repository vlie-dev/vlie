-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- Trust, the sync refusal and the first-sync explanation (REQ-0756, REQ-0921).
local H = dofile(vim.env.VLIE_TEST_ROOT .. '/test/helper.lua')
H.load()
require('vlie').setup({server = {path = assert(H.binary)}})

local POM = [[
<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>example</groupId><artifactId>app</artifactId><version>1</version>
</project>
]]
local repo = H.project('maven', {
  ['pom.xml'] = POM,
  ['src/main/java/A.java'] = 'class A {}\n',
  -- A build that fails at once, so a real sync runs without a network.
  ['mvnw'] = '#!/bin/sh\necho "the build fails" >&2\nexit 1\n',
  ['mvnw.cmd'] = '@echo off\r\nexit /b 1\r\n',
})
vim.uv.fs_chmod(repo .. '/mvnw', tonumber('755', 8))
local file = repo .. '/src/main/java/A.java'

local answers, asked = {}, {}
vim.fn.confirm = function(message)
  asked[#asked + 1] = message
  return table.remove(answers, 1) or 2
end

-- A question of the server that no case answers is dismissed, not typed at.
vim.ui.select = function(_, _, done) done(nil) end

vim.lsp.enable('vlie')
local client, buffer

--- The `vlie.sync` commands the client sends, without running a build.
local function capture_sync()
  local sent = {}
  local request = client.request
  client.request = function(self, method, params, ...)
    if method == 'workspace/executeCommand' and params.command == 'vlie.sync' then
      sent[#sent + 1] = params
      return true, 0
    end
    return request(self, method, params, ...)
  end
  return sent
end

H.case('an untrusted folder refuses the first-sync offer and the command', function()
  client, buffer = H.open(file)
  H.wait('the refusal of the offer', function() return H.noted('only in a trusted workspace') end)
  H.eq(asked, {}, 'questions')
  H.notes = {}
  local sent = capture_sync()
  vim.cmd('Vlie sync')
  assert(H.noted('only in a trusted workspace'), vim.inspect(H.notes))
  H.eq(sent, {})
end)

H.case(':Vlie trust records the folder and restarts, and the offer is explained', function()
  answers = { 1, 2 }
  local old = client.id
  vim.cmd('Vlie trust')
  client, buffer = H.open(file)
  assert(client.id ~= old)
  H.eq({ require('vlie.trust').state(repo) }, { true, 'list' })
  H.wait('the explanation', function() return #asked == 2 end)
  assert(asked[2]:find('has not been synced', 1, true), asked[2])
  assert(asked[2]:find('Maven or Gradle build', 1, true), asked[2])
  assert(asked[2]:find('cache', 1, true), asked[2])
  assert(asked[2]:find('compile', 1, true), asked[2])
  assert(not asked[2]:find('installs', 1, true), asked[2])
  assert(not asked[2]:find('~/.m2', 1, true), asked[2])
  H.eq(require('vlie.trust').explained(repo), false, 'a cancelled explanation')
end)

H.case('an accepted explanation sends the sync', function()
  local sent = capture_sync()
  answers = { 1 }
  vim.cmd('Vlie sync')
  H.eq(#sent, 1)
  H.eq(require('vlie.trust').explained(repo), true)
  vim.cmd('Vlie sync')
  H.eq(#sent, 2)
  H.eq(#asked, 3, 'asked once')
end)

H.case('a real sync shows its progress, fails, and offers the log and a retry', function()
  client.request = nil
  local states, prompts = {}, {}
  vim.api.nvim_create_autocmd('User', {
    pattern = 'VlieStatus',
    callback = function() states[#states + 1] = require('vlie').statusline() end,
  })
  -- 1 is Show Log at the failure's prompt.
  local ask = vim.fn.confirm
  vim.fn.confirm = function(message, buttons)
    prompts[#prompts + 1] = buttons
    return #prompts == 1 and 1 or 0
  end
  vim.cmd('Vlie sync')
  H.wait('the failure', function() return require('vlie').statusline() == 'Vlie: Sync failed' end, 120)
  H.wait('the prompt', function() return #prompts == 1 end, 30)
  H.eq(prompts[1], '&Show Log\n&Retry')
  assert(vim.iter(states):any(function(s) return s:find('Vlie: Syncing', 1, true) end),
    vim.inspect(states))
  H.wait('the log', function()
    return vim.iter(vim.api.nvim_list_bufs()):any(function(b)
      return vim.api.nvim_buf_get_name(b):match('lsp%.log$') ~= nil
    end)
  end, 10)
  vim.fn.confirm = ask
  vim.cmd('only')
  vim.api.nvim_set_current_buf(buffer)
  vim.cmd('Vlie restart')
  client, buffer = H.open(file)
  H.eq(require('vlie').statusline() == 'Vlie: Sync failed', false, 'cleared with its client')
end)

H.case('trust in one workspace does not trust another', function()
  local other = H.project('other', { ['pom.xml'] = POM, ['src/main/java/B.java'] = 'class B {}\n' })
  local untrusted, loose = H.open(other .. '/src/main/java/B.java')
  H.notes = {}
  local sent = 0
  local request = untrusted.request
  untrusted.request = function(self, method, ...)
    if method == 'workspace/executeCommand' then sent = sent + 1 end
    return request(self, method, ...)
  end
  vim.cmd('Vlie sync')
  untrusted.request = nil
  assert(H.noted('only in a trusted workspace'), vim.inspect(H.notes))
  H.eq(sent, 0)
  H.eq({ require('vlie.trust').state(other) }, { nil, 'none' })
  vim.api.nvim_buf_delete(loose, { force = true })
  vim.api.nvim_set_current_buf(buffer)
end)

H.case('trust is kept where the server environment says', function()
  local elsewhere = H.work .. '/elsewhere'
  local repo_env = H.project('env', { ['A.java'] = 'class A {}\n' })
  local settings = { vlie = { server = { env = { XDG_CONFIG_HOME = elsewhere } } } }
  vim.lsp.config('vlie', { settings = settings })
  vim.cmd.edit(repo_env .. '/A.java')
  H.wait('the server', function()
    local found = vim.lsp.get_clients({ bufnr = 0, name = 'vlie' })[1]
    return found ~= nil and found.initialized
  end)
  H.eq({ require('vlie.trust').state(repo_env, settings) }, { nil, 'none' })
  answers = { 1 }
  vim.cmd('Vlie trust')
  assert(vim.uv.fs_stat(elsewhere .. '/vlie/trust.toml'), 'the list is not there')
  H.eq({ require('vlie.trust').state(repo_env, settings) }, { true, 'list' })
  H.eq({ require('vlie.trust').state(repo_env, { vlie = {} }) }, { nil, 'none' })
  vim.lsp.config('vlie', { settings = { vlie = vim.empty_dict() } })
  vim.api.nvim_set_current_buf(buffer)
end)

H.case('an answer that cannot be recorded still holds for the session', function()
  local trust = require('vlie.trust')
  local record = vim.fn.stdpath('data') .. '/vlie/sync-explained.json'
  vim.fn.delete(record)
  vim.fn.mkdir(record, 'p')
  answers = { 1 }
  H.notes = {}
  local unwritable = H.work .. '/unwritable'
  H.eq(trust.explain(unwritable), true)
  H.eq(trust.explained(unwritable), true)
  assert(H.noted('not remembered'), vim.inspect(H.notes))
  vim.fn.delete(record, 'd')
end)

H.case('the trusted option overrides the list and reaches the server', function()
  require('vlie.config').set({ trusted = false })
  H.eq({ require('vlie.trust').state(repo) }, { false, 'option' })
  vim.cmd('Vlie restart')
  client, buffer = H.open(file)
  local messages = {}
  for _, method in ipairs({ 'window/logMessage', 'window/showMessage' }) do
    client.handlers[method] = function(_, params)
      messages[#messages + 1] = params.message
    end
  end
  H.request(client, buffer, 'workspace/executeCommand', { command = 'vlie.sync', arguments = {} })
  -- The folder is in the trust list, so only `trusted = false` can refuse it.
  H.wait('the refusal', function()
    return vim.iter(messages):any(function(m) return m:find('refused', 1, true) end)
  end, 30)
end)

H.run()
