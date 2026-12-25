-- SPDX-FileCopyrightText: 2026 Vlie Development Team
-- SPDX-License-Identifier: Apache-2.0

-- What every spec shares. A spec runs in its own headless Neovim, with its own
-- XDG directories, and exits non-zero when a case fails.
local H = {}

H.root = assert(vim.env.VLIE_TEST_ROOT)
H.work = assert(vim.env.VLIE_TEST_WORK)
H.binary = vim.env.VLIE_TEST_BINARY

local cases = {}

function H.case(name, run)
  cases[#cases + 1] = { name = name, run = run }
end

--- Stop every server and wait for its process to end. A server that outlives
--- its spec writes its cache into the work directory while that is removed.
function H.stop_servers()
  local function clients() return vim.lsp.get_clients({ _uninitialized = true }) end
  local function stopped()
    return vim.wait(10000, function() return #clients() == 0 end, 20)
  end
  for _, client in ipairs(clients()) do client:stop() end
  if stopped() then return end
  for _, client in ipairs(clients()) do client:stop(true) end
  assert(stopped(), 'a server is still running')
end

function H.run()
  local failed = 0
  for _, case in ipairs(cases) do
    local ok, failure = xpcall(case.run, debug.traceback)
    print(('%s %s'):format(ok and 'ok  ' or 'FAIL', case.name))
    if not ok then
      failed = failed + 1
      print(failure)
      for _, note in ipairs(H.notes) do print('  notified: ' .. note.message) end
    end
  end
  H.stop_servers()
  if failed > 0 then vim.cmd('cquit 1') end
  -- A prompt that reads the end of input quits with status 0; this says that
  -- every case ran.
  print(('\nSPEC-DONE %d'):format(#cases))
  vim.cmd('qa!')
end

function H.eq(actual, expected, what)
  if not vim.deep_equal(actual, expected) then
    error(('%s: expected %s, got %s'):format(what or 'value', vim.inspect(expected),
      vim.inspect(actual)), 2)
  end
end

function H.wait(what, predicate, seconds)
  if not vim.wait((seconds or 60) * 1000, predicate, 50) then error('timed out: ' .. what, 2) end
end

function H.write(path, text)
  vim.fn.mkdir(vim.fs.dirname(path), 'p')
  local file = assert(io.open(path, 'w'))
  file:write(text)
  file:close()
  return path
end

--- Record every notification.
H.notes = {}
vim.notify = function(message, level)
  H.notes[#H.notes + 1] = { message = message, level = level }
end

function H.noted(pattern)
  for _, note in ipairs(H.notes) do
    if note.message:find(pattern, 1, true) then return note end
  end
end

--- Load the plugin as a plugin manager would.
function H.load()
  vim.opt.runtimepath:prepend(H.root)
  vim.opt.runtimepath:append(H.root .. '/after')
  vim.cmd('runtime plugin/vlie.lua')
  vim.cmd('filetype plugin indent on')
end

--- A project without a build, in a repository of its own.
function H.project(name, files)
  local root = H.work .. '/' .. name
  vim.fn.mkdir(root .. '/.git', 'p')
  for path, text in pairs(files) do H.write(root .. '/' .. path, text) end
  return vim.uv.fs_realpath(root)
end

--- Open `path` and wait for a server that has finished indexing.
function H.open(path)
  vim.cmd.edit(vim.fn.fnameescape(path))
  local buffer = vim.api.nvim_get_current_buf()
  H.wait('the server attaches', function()
    local found = vim.lsp.get_clients({ bufnr = buffer, name = 'vlie' })[1]
    return found ~= nil and found.initialized
  end)
  return vim.lsp.get_clients({ bufnr = buffer, name = 'vlie' })[1], buffer
end

--- The position after `marker` on the first line that holds it.
function H.position(buffer, marker, offset)
  for row, line in ipairs(vim.api.nvim_buf_get_lines(buffer, 0, -1, false)) do
    local column = line:find(marker, 1, true)
    if column then return { line = row - 1, character = column - 1 + (offset or 0) } end
  end
  error('no ' .. marker)
end

function H.request(client, buffer, method, params)
  local response
  -- A change in the server cancels a running request with `ContentModified`,
  -- and the client asks again.
  H.wait(method, function()
    response = assert(client:request_sync(method, params, 30000, buffer))
    return not response.err
      or response.err.code ~= vim.lsp.protocol.ErrorCodes.ContentModified
  end, 30)
  assert(not response.err, vim.inspect(response.err))
  return response.result
end

return H
