-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- The parts that need no server.
local H = dofile(vim.env.VLIE_TEST_ROOT .. '/test/helper.lua')
H.load()

H.case('the root is the outermost build of the repository', function()
  local root = require('vlie.root')
  local repo = H.project('roots', {
    ['gradle/settings.gradle.kts'] = '',
    ['gradle/app/build.gradle.kts'] = '',
    ['gradle/app/src/A.java'] = '',
    ['maven/pom.xml'] = '',
    ['maven/module/pom.xml'] = '',
    ['maven/module/src/B.java'] = '',
    ['loose/build.gradle'] = '',
    ['loose/C.java'] = '',
    ['config/.vlie.toml'] = '',
    ['config/D.java'] = '',
    ['E.java'] = '',
  })
  H.eq(root.find(repo .. '/gradle/app/src/A.java'), repo .. '/gradle', 'settings.gradle')
  H.eq(root.find(repo .. '/maven/module/src/B.java'), repo .. '/maven', 'nested Maven')
  H.eq(root.find(repo .. '/loose/C.java'), repo .. '/loose', 'build.gradle')
  H.eq(root.find(repo .. '/config/D.java'), repo .. '/config', '.vlie.toml')
  H.eq(root.find(repo .. '/E.java'), repo, '.git')
end)

H.case('the archive names follow the release', function()
  local platform = require('vlie.platform')
  local function name(sysname, machine, musl)
    return platform.name({ sysname = sysname, machine = machine }, musl)
  end
  H.eq(name('Linux', 'x86_64', false), 'linux-x64-glibc')
  H.eq(name('Linux', 'aarch64', true), 'linux-arm64-musl')
  H.eq(name('Darwin', 'arm64'), 'darwin-arm64')
  H.eq(name('Windows_NT', 'x86_64'), 'win32-x64')
  H.eq(name('FreeBSD', 'x86_64'), nil)
  H.eq(platform.archive('1.0.0', 'win32-x64'), 'vlie-1.0.0-win32-x64.zip')
  H.eq(platform.archive('1.0.0', 'darwin-x64'), 'vlie-1.0.0-darwin-x64.tar.gz')
end)

H.case('settings are checked against the table', function()
  local settings = require('vlie.settings')
  H.eq(settings.validate({ vlie = {
    sync = 'automatic', inlayHints = { types = false }, java = { enabled = false },
    server = { path = '/x', env = { VLIE_LOG = 'debug' } },
  } }), {})
  H.eq(settings.validate({ vlie = { sync = 'always', formatOnSave = 1, nope = true } }), {
    'unknown setting vlie.nope',
    'vlie.formatOnSave must be a boolean',
    'vlie.sync must be one of ask, automatic',
  })
  H.eq(settings.gate({ sync = 'automatic' }, false, true), { sync = 'ask' })
  H.eq(settings.gate({ sync = 'automatic' }, true, false), { sync = 'ask' })
  H.eq(settings.gate({ sync = 'automatic' }, true, true), { sync = 'automatic' })
end)

H.case('a debug view that a server change cancelled is asked for again', function()
  local debug_views = require('vlie.debug')
  local cancelled = { code = vim.lsp.protocol.ErrorCodes.ContentModified, message = 'changed' }
  local function client(failures)
    local self = { asked = 0, server_capabilities = {
      experimental = { vlie = { requests = { 'vlie/metrics' } } } } }
    function self:is_stopped() return false end
    function self:request(_, _, handler)
      self.asked = self.asked + 1
      if self.asked <= failures then handler(cancelled) else handler(nil, { files = 1 }) end
    end
    return self
  end
  H.notes = {}
  local once = client(1)
  debug_views.show(once, 'metrics')
  H.wait('the view', function() return vim.fn.bufnr('vlie-debug://metrics') ~= -1 end, 10)
  H.eq(once.asked, 2, 'requests')
  H.eq(H.notes, {}, 'notes')
  vim.cmd('bwipeout! vlie-debug://metrics')

  local always = client(math.huge)
  debug_views.show(always, 'metrics')
  H.wait('the report', function() return H.noted('changed') end, 30)
  H.eq(always.asked, 21, 'requests')
  H.eq(vim.fn.bufnr('vlie-debug://metrics'), -1)
end)

H.case('editor protocol is inclusive and feature lists gate individual names', function()
  local server = require('vlie.server')
  H.eq(server.compatible(2), true)
  H.eq(server.compatible(3), true)
  H.eq(server.compatible(4), true)
  H.eq(server.compatible(5), true)
  H.eq(server.compatible(6), true)
  H.eq(server.compatible(7), true)
  H.eq(server.compatible(8), true)
  H.eq(server.compatible(9), true)
  H.eq(server.compatible(10), true)
  H.eq(server.compatible(11), true)
  H.eq(server.compatible(12), true)
  H.eq(server.compatible(13), true)
  H.eq(server.compatible(14), true)
  H.eq(server.compatible(15), true)
  H.eq(server.compatible(16), false)
  H.eq(server.compatible('2'), false)
  H.eq(server.compatible(1), false)
  H.eq(server.compatible(3, 2, 4), true)
  H.eq(server.compatible(4, 2, 4), true)
  for _, list in ipairs({'commands', 'requests', 'serverRequests', 'notifications', 'settings', 'initializationOptions', 'uriSchemes'}) do
    assert(server.has({[list] = {'enabled'}}, list, 'enabled'))
    assert(not server.has({[list] = {'enabled'}}, list, 'missing'))
    assert(not server.has({}, list, 'enabled'))
  end
end)

local function inspection(version, protocol, daemon)
  return vim.json.encode({name = 'vlie', version = version, editor_protocol = protocol,
    editor_features = {protocol = protocol}, daemon_state = daemon or 'none'})
end

local function fixture(directory, version, protocol, daemon, engine)
  local path = H.write(directory .. '/vlie', '#!/bin/sh\n' .. [[printf '%s\n' ']] .. inspection(version, protocol or 2, daemon) .. "'\n")
  vim.uv.fs_chmod(path, tonumber('755', 8))
  if engine ~= false then H.write(directory .. '/vlied', 'engine') end
  return path
end

H.case('an unusable binary is skipped and every place is reported', function()
  local server = require('vlie.server')
  local dir = H.work .. '/lone'
  fixture(dir, '1.0.0', 2, nil, false)
  local path = vim.env.PATH
  vim.env.PATH = dir .. ':relative'
  require('vlie.config').set({trusted = true})
  H.eq(server.locate(H.work .. '/missing'), nil)
  require('vlie.config').set({trusted = false})
  vim.env.PATH = path
  local report = server.report()
  for _, part in ipairs({ 'setting', dir .. '/vlie (has no sibling `vlied`)',
      "doesn't exist", 'download' }) do
    assert(report:find(part, 1, true), part .. ' is missing from ' .. report)
  end
end)

--- A release of `version` under `base`, holding a shell pair.
local function release(base, version)
  local platform = require('vlie.platform')
  local directory = ('%s/v%s'):format(base, version)
  local stage = base .. '/stage'
  for _, name in ipairs({ 'vlie', 'vlied' }) do
    H.write(stage .. '/' .. name, '#!/bin/sh\n' .. [[printf '%s\n' ']] .. inspection(version, 2) .. "'\n")
    vim.uv.fs_chmod(stage .. '/' .. name, tonumber('755', 8))
  end
  vim.fn.mkdir(directory, 'p')
  local archive = platform.archive(version, platform.name())
  assert(vim.system({ 'tar', '-czf', directory .. '/' .. archive, '-C', stage, 'vlie', 'vlied' })
    :wait().code == 0)
  local digest = vim.system({ 'sha256sum', directory .. '/' .. archive }, { text = true })
    :wait().stdout:match('^%x+')
  return directory, archive, digest
end

H.case('the download is taken only when its checksum matches', function()
  if vim.fn.executable('sha256sum') == 0 then return end
  local server = require('vlie.server')
  local version = require('vlie.version')
  local base = H.work .. '/releases'
  local directory, archive, digest = release(base, version)
  require('vlie.config').set({ server = { download = true, release_url = 'file://' .. base } })
  local path = vim.env.PATH
  -- Keep the tools the download runs, and no `vlie`.
  vim.env.PATH = table.concat(vim.tbl_filter(function(entry)
    return vim.uv.fs_stat(entry .. '/vlie') == nil
  end, vim.split(path, ':', { plain = true, trimempty = true })), ':')
  local function ensure()
    local done, found, report
    server.clear()
    server.ensure(nil, function(f, r) done, found, report = true, f, r end)
    H.wait('the download ends', function() return done end, 30)
    return found, report
  end
  H.write(directory .. '/SHA256SUMS', string.rep('0', 64) .. '  ' .. archive .. '\n')
  local found, report = ensure()
  H.eq(found, nil, 'a wrong checksum')
  assert(report:find('checksum mismatch', 1, true), report)
  H.write(directory .. '/SHA256SUMS', digest .. '  ' .. archive .. '\n')
  found = ensure()
  H.eq(found and found.source, 'download')
  H.eq(found.version, version)
  H.eq(found.path, server.download_dir() .. '/vlie')
  vim.env.PATH = path
  require('vlie.config').set({ server = { download = false } })
end)

H.case('every directory searched is in the report', function()
  local server = require('vlie.server')
  local path = vim.env.PATH
  local first, second = H.work .. '/empty-one', H.work .. '/empty-two'
  vim.env.PATH = table.concat({ first, second, first }, ':')
  vim.fn.delete(server.download_dir(), 'rf')
  require('vlie.config').set({trusted = true})
  H.eq(server.locate(nil), nil)
  require('vlie.config').set({trusted = false})
  local report = server.report()
  vim.env.PATH = path
  for _, part in ipairs({ 'path: ' .. first .. "/vlie (doesn't exist)",
      'path: ' .. second .. "/vlie (doesn't exist)", 'download: ' }) do
    assert(report:find(part, 1, true), part .. ' is missing from ' .. report)
  end
  H.eq(select(2, report:gsub('empty%-one', '')), 1, 'listed once')
end)

local function pair(directory, version)
  for _, name in ipairs({ 'vlie', 'vlied' }) do
    H.write(directory .. '/' .. name, '#!/bin/sh\n' .. [[printf '%s\n' ']] .. inspection(version, 2) .. "'\n")
    vim.uv.fs_chmod(directory .. '/' .. name, tonumber('755', 8))
  end
end

--- Run `action` with no `vlie` on `PATH`.
local function without_vlie(action)
  local path = vim.env.PATH
  vim.env.PATH = table.concat(vim.tbl_filter(function(entry)
    return vim.uv.fs_stat(entry .. '/vlie') == nil
  end, vim.split(path, ':', { plain = true, trimempty = true })), ':')
  local ok, failure = pcall(action)
  vim.env.PATH = path
  require('vlie.config').set({ server = { download = false } })
  assert(ok, failure)
end

local function download(release_url)
  require('vlie.config').set({ server = { download = true, release_url = release_url } })
  local done, failure
  require('vlie.download').run(function(f) done, failure = true, f end)
  H.wait('the download ends', function() return done end, 60)
  return failure
end

H.case('a download of another version is not used, and is replaced', function()
  if vim.fn.executable('sha256sum') == 0 then return end
  local server = require('vlie.server')
  local version = require('vlie.version')
  local base = H.work .. '/good'
  local directory, archive, digest = release(base, version)
  H.write(directory .. '/SHA256SUMS', digest .. '  ' .. archive .. '\n')
  without_vlie(function()
    pair(server.download_dir(), '9.9.9')
    H.eq(server.locate(nil), nil)
    assert(server.report():find('is version 9.9.9, not ' .. version, 1, true), server.report())
    H.eq(download('file://' .. base), nil)
    H.eq(server.locate(nil).version, version)
  end)
end)

H.case('a wrong or failed release leaves a usable install alone', function()
  if vim.fn.executable('sha256sum') == 0 then return end
  local server = require('vlie.server')
  local version = require('vlie.version')
  -- An archive of the right name that holds another version.
  local base = H.work .. '/wrong'
  local directory, archive, digest = release(base, version)
  pair(base .. '/stage', '9.9.9')
  assert(vim.system({ 'tar', '-czf', directory .. '/' .. archive, '-C', base .. '/stage', 'vlie',
    'vlied' }):wait().code == 0)
  digest = vim.system({ 'sha256sum', directory .. '/' .. archive }, { text = true })
    :wait().stdout:match('^%x+')
  H.write(directory .. '/SHA256SUMS', digest .. '  ' .. archive .. '\n')
  without_vlie(function()
    pair(server.download_dir(), version)
    local failure = download('file://' .. base)
    assert(failure and failure:find('does not hold', 1, true), tostring(failure))
    H.eq(server.locate(nil).version, version)
    failure = download('file://' .. H.work .. '/nowhere')
    assert(failure and failure:find('curl', 1, true), tostring(failure))
    H.eq(server.locate(nil).version, version)
  end)
  H.eq(vim.fn.glob(server.download_dir() .. '.download-*', true, true), {}, 'staging left')
end)

H.case('two Neovims downloading at once both end with the pair', function()
  if vim.fn.executable('sha256sum') == 0 then return end
  local server = require('vlie.server')
  local version = require('vlie.version')
  local base = H.work .. '/together'
  local directory, archive, digest = release(base, version)
  H.write(directory .. '/SHA256SUMS', digest .. '  ' .. archive .. '\n')
  vim.fn.delete(server.download_dir(), 'rf')
  local script = H.write(H.work .. '/download.lua', ([==[
    vim.opt.runtimepath:prepend(%q)
    require('vlie.config').set({ server = { download = true, release_url = %q } })
    local done, failure
    require('vlie.download').run(function(f) done, failure = true, f end)
    if not vim.wait(60000, function() return done end, 20) or failure then
      io.stderr:write(tostring(failure))
      vim.cmd('cquit 1')
    end
    vim.cmd('qa!')
  ]==]):format(H.root, 'file://' .. base))
  local runs = {}
  for i = 1, 4 do
    runs[i] = vim.system({ vim.v.progpath, '--headless', '-u', 'NONE', '-i', 'NONE', '-l', script },
      { text = true })
  end
  for _, run in ipairs(runs) do
    local result = run:wait(90000)
    H.eq(result.code, 0, result.stderr)
  end
  without_vlie(function() H.eq(server.locate(nil).version, version) end)
  H.eq(vim.fn.glob(server.download_dir() .. '.download-*', true, true), {}, 'staging left')
end)

H.case('a download published meanwhile by another Neovim stays in place', function()
  if vim.fn.executable('sha256sum') == 0 then return end
  local server = require('vlie.server')
  local version = require('vlie.version')
  local base = H.work .. '/rival'
  local directory, archive, digest = release(base, version)
  H.write(directory .. '/SHA256SUMS', digest .. '  ' .. archive .. '\n')
  local destination = server.download_dir()
  vim.fn.delete(destination, 'rf')
  -- The other one publishes right before the first rename that touches the
  -- destination.
  local rename = vim.uv.fs_rename
  local published, moved = false, false
  vim.uv.fs_rename = function(from, to)
    if not published and (from == destination or to == destination) then
      published = true
      pair(destination, version)
    end
    local ok, failure = rename(from, to)
    moved = moved or (ok and from == destination) or false
    return ok, failure
  end
  local passed, failure = pcall(without_vlie, function()
    H.eq(download('file://' .. base), nil)
    H.eq(server.locate(nil).version, version)
  end)
  vim.uv.fs_rename = rename
  assert(passed, failure)
  H.eq({ published, moved }, { true, false }, 'published, moved aside')
  H.eq(vim.fn.glob(destination .. '.download-*', true, true), {}, 'staging left')
end)

H.case(':checkhealth vlie reports a bad install, model and parser', function()
  local server = require('vlie.server')
  local repo = H.project('health', { ['.vlie/project.json'] = 'not json', ['A.java'] = 'class A {}' })
  local parsers = H.work .. '/broken-parsers'
  H.write(parsers .. '/parser/vlie_java.so', 'not a library')
  vim.opt.runtimepath:append(parsers)
  local path = vim.env.PATH
  local bin = H.work .. '/health-bin'
  pair(bin, '9.9.9')
  require('vlie.config').set({server = {path = bin .. '/vlie'}})
  vim.env.PATH = bin
  server.clear()
  vim.fn.delete(server.download_dir(), 'rf')
  pair(server.download_dir(), '8.8.8')
  vim.cmd.edit(repo .. '/A.java')
  vim.bo.filetype = 'java'
  vim.cmd('checkhealth vlie')
  local report
  H.wait('the report', function()
    report = table.concat(vim.api.nvim_buf_get_lines(0, 0, -1, false), '\n')
    return report:find('vlie_kotlin', 1, true) ~= nil
  end, 30)
  vim.env.PATH = path
  for _, part in ipairs({ 'version 9.9.9', 'workspace: ' .. repo, 'not readable JSON',
      'Tree-sitter parser for java does not load' }) do
    assert(report:find(part, 1, true), part .. ' is missing from ' .. report)
  end
  vim.cmd('bwipeout!')
  -- No Java buffer stays for a later case to attach to.
  vim.cmd('silent! %bwipeout!')
  vim.fn.delete(server.download_dir(), 'rf')
  server.clear()
  require('vlie.config').set({server = {path = ''}})
end)

H.case('the generic lsp file of another plugin does not replace the command', function()
  local other = H.work .. '/lspconfig'
  H.write(other .. '/lsp/vlie.lua', "return { cmd = { 'other', 'lsp' } }\n")
  vim.opt.runtimepath:prepend(other)
  H.eq(type(vim.lsp.config.vlie.cmd), 'function')
end)

H.case('a missing server is reported once and nothing starts', function()
  local path = vim.env.PATH
  vim.env.PATH = ''
  require('vlie.server').clear()
  vim.fn.delete(require('vlie.server').download_dir(), 'rf')
  vim.lsp.enable('vlie')
  local repo = H.project('noserver', { ['A.java'] = 'class A {}\n', ['B.java'] = 'class B {}\n' })
  H.notes = {}
  vim.cmd.edit(repo .. '/A.java')
  vim.cmd.edit(repo .. '/B.java')
  H.wait('the report', function() return H.noted('Vlie found no server') end, 10)
  vim.wait(300)
  H.eq(#vim.lsp.get_clients(), 0, 'clients')
  local reports = vim.tbl_filter(function(n) return n.message:find('found no server') end, H.notes)
  H.eq(#reports, 1, 'reports')
  vim.env.PATH = path
end)

H.case('trusted pins and running daemons outrank a bundled release', function()
  local server = require('vlie.server')
  local root = H.project('pinned', {['mise.toml'] = 'vlie = "9.0.0"', ['aqua.yaml'] = 'vlie'})
  local pinned = fixture(H.work .. '/pinned-bin', '9.0.0', 2)
  local shared = fixture(H.work .. '/shared-bin', '8.0.0', 4, 'local')
  local download = fixture(server.download_dir(), require('vlie.version'), 2)
  local old_which, old_candidates = server.which, server.system_candidates
  server.which = function(tool, cwd) if cwd == root then return pinned end end
  server.system_candidates = function() return {{'path', shared}} end
  local settings = {vlie = {server = {source = 'auto'}}}
  local ok, failure = pcall(function()
    require('vlie.config').set({trusted = true})
    H.eq(server.locate(nil, root, settings).path, pinned)
    server.which = function() return nil end
    H.eq(server.locate(nil, root, settings).path, shared)
    require('vlie.config').set({trusted = false})
    H.eq(server.locate(nil, root, settings).path, download)
    H.eq(server.locate(nil, root, {vlie = {server = {source = 'system'}}}), nil)
    require('vlie.config').set({trusted = true})
    H.eq(server.locate(nil, root, {vlie = {server = {source = 'bundled'}}}).path, download)
  end)
  server.which, server.system_candidates = old_which, old_candidates
  require('vlie.config').set({trusted = false})
  server.clear()
  vim.fn.delete(server.download_dir(), 'rf')
  assert(ok, failure)
end)

H.case('remote inspection bypasses local protocol and paths use platform syntax', function()
  local server = require('vlie.server')
  local remote = fixture(H.work .. '/remote-bin', '9.0.0', 1, 'remote')
  local found = server.locate(remote, H.work, {vlie = {server = {source = 'system'}}})
  assert(found and found.remote)
  H.eq(server.description(found), 'remote daemon')
  assert(server.absolute('C:\\bin', true) and not server.absolute('C:relative', true))
  local candidates = server.system_candidates('darwin', {PATH = '/usr/bin:/tmp/../opt/bin'}, '/home/user', function() end, '/data')
  assert(vim.iter(candidates):any(function(candidate) return candidate[1] == 'Homebrew' and candidate[2] == '/opt/homebrew/bin/vlie' end))
  local bad = fixture(H.work .. '/bad-bin', '9.0.0', 1)
  H.eq(server.locate(bad, H.work, {vlie = {server = {source = 'system'}}}), nil)
  assert(server.report():find('incompatible protocol 1', 1, true))
end)

H.case('daemon.address overrides VLIE_DAEMON_ADDRESS and empty settings leave the environment in charge', function()
  local server = require('vlie.server')
  local config = require('vlie.config')
  local previous_address, previous_addr = vim.env.VLIE_DAEMON_ADDRESS, vim.env.VLIE_DAEMON_ADDR
  local ok, failure = pcall(function()
    vim.env.VLIE_DAEMON_ADDRESS = 'tcp://env:7450'
    vim.env.VLIE_DAEMON_ADDR = nil

    config.set({ daemon = { address = 'tcp://editor:7451' } })
    local env, address = server.env({})
    H.eq(address, 'tcp://editor:7451')
    H.eq(env.VLIE_DAEMON_ADDRESS, 'tcp://editor:7451')
    H.eq(env.VLIE_DAEMON_ADDR, 'tcp://editor:7451')

    config.set({ daemon = { address = '' } })
    env, address = server.env({ vlie = { daemon = { address = 'tcp://lsp-setting:7452' } } })
    H.eq(address, 'tcp://lsp-setting:7452')
    H.eq(env.VLIE_DAEMON_ADDRESS, 'tcp://lsp-setting:7452')
    H.eq(env.VLIE_DAEMON_ADDR, 'tcp://lsp-setting:7452')

    env, address = server.env({ vlie = { daemon = { address = '' } } })
    H.eq(env, nil)
    H.eq(address, 'tcp://env:7450')

    vim.env.VLIE_DAEMON_ADDRESS = nil
    vim.env.VLIE_DAEMON_ADDR = 'tcp://alias:7453'
    env, address = server.env({ vlie = { daemon = { address = '  ' } } })
    H.eq(env, nil)
    H.eq(address, 'tcp://alias:7453')
  end)
  vim.env.VLIE_DAEMON_ADDRESS = previous_address
  vim.env.VLIE_DAEMON_ADDR = previous_addr
  config.set({ daemon = { address = '' } })
  assert(ok, failure)
end)

H.case('only downloaded servers receive the bundled server marker', function()
  local original = vim.lsp.rpc.start
  local env
  vim.lsp.rpc.start = function(_, _, options) env = options.env end
  local ok, failure = pcall(function()
    local cmd = require('vlie.client').config.cmd
    cmd({}, { _vlie_server = { source = 'download', path = '/vlie' } })
    H.eq(env.VLIE_BUNDLED_SERVER, '1')
    cmd({}, { _vlie_server = { source = 'path', path = '/vlie' } })
    H.eq((env or {}).VLIE_BUNDLED_SERVER, nil)
  end)
  vim.lsp.rpc.start = original
  assert(ok, failure)
end)

H.run()
