" SPDX-FileCopyrightText: 2026 Vlie Development Team
" SPDX-License-Identifier: Apache-2.0
"
" The coc.nvim tests, run by test/coc.sh: the installed coc-vlie starts the
" real server on Java and Kotlin files, shows its diagnostics, lists the
" commands, and opens references locally.

let s:log = []
let s:failures = 0

function! s:Check(ok, what, ...) abort
    if a:ok
        call add(s:log, 'ok   ' . a:what)
    else
        let s:failures += 1
        call add(s:log, 'FAIL ' . a:what . (a:0 ? ': ' . string(a:1) : ''))
    endif
endfunction

function! s:Finish() abort
    call add(s:log, s:failures ? s:failures . ' failed' : 'all passed')
    call writefile(s:log, $VLIE_VIM_RESULT)
    execute s:failures ? 'cquit' : 'qall!'
endfunction

function! s:Until(seconds, expr) abort
    let l:waited = 0

    while l:waited < a:seconds * 1000
        if eval(a:expr)
            return 1
        endif

        sleep 100m
        let l:waited += 100
    endwhile

    return 0
endfunction

function! s:Open(relative, filetype) abort
    execute 'silent edit ' . fnameescape(g:vlie_fixture . '/' . a:relative)
    execute 'set filetype=' . a:filetype
endfunction

function! s:Codes() abort
    return map(copy(CocAction('diagnosticList')), 'get(v:val, "code", "")')
endfunction

function! s:Activated() abort
    let l:stats = CocAction('extensionStats')

    return type(l:stats) is v:t_list
    \   && !empty(filter(copy(l:stats), 'v:val.id is# "coc-vlie" && v:val.state is# "activated"'))
endfunction

" coc.nvim starts on VimEnter, after this script is sourced, so the tests
" run from there.
function! s:Run() abort
  try
    call s:Check(s:Until(60, 'get(g:, "coc_service_initialized", 0)'), 'coc.nvim starts')

    call s:Open('src/main/java/app/Main.java', 'java')
    call s:Check(s:Until(60, 's:Activated()'), 'coc-vlie activates for Java')
    call s:Check(s:Until(90, 'index(s:Codes(), "J20004") >= 0'), 'the server''s Java diagnostics reach coc.nvim', s:Codes())

    call s:Open('src/main/kotlin/Main.kt', 'kotlin')
    call s:Check(s:Until(90, 'index(s:Codes(), "K08001") >= 0'), 'the server''s Kotlin diagnostics reach coc.nvim', s:Codes())

    let l:commands = map(copy(CocAction('commands')), 'v:val.id')
    for l:name in ['vlie.restartServer', 'vlie.showOutput']
        call s:Check(index(l:commands, l:name) >= 0, l:name . ' is a coc command', l:commands)
    endfor

    " The server's own commands run by name; an unknown command would throw.
    for l:name in ['vlie.sync', 'vlie.restart']
        try
            call CocAction('runCommand', l:name)
            call s:Check(1, l:name . ' runs')
        catch
            call s:Check(0, l:name . ' runs', v:exception)
        endtry
    endfor

    " vlie.showReferences opens the references locally: the quickfix list
    " lists the locations, with no round trip to the server.
    call s:Open('src/main/java/app/Refs.java', 'java')
    let l:uri = 'file://' . substitute(fnamemodify(bufname('%'), ':p'), ' ', '%20', 'g')
    let l:at = {'line': 3, 'character': 8}
    let l:locations = [
    \   {'uri': l:uri, 'range': {'start': {'line': 8, 'character': 15}, 'end': {'line': 8, 'character': 19}}},
    \   {'uri': l:uri, 'range': {'start': {'line': 8, 'character': 25}, 'end': {'line': 8, 'character': 29}}},
    \]
    call setqflist([], 'r')
    call CocAction('runCommand', 'vlie.showReferences', l:uri, l:at, l:locations)
    call s:Check(s:Until(20, 'len(getqflist()) == 2'), 'vlie.showReferences lists its two locations', getqflist())
    call s:Check(
    \   len(getqflist()) == 2 && getqflist()[0].lnum == 9 && getqflist()[1].lnum == 9,
    \   'the locations are on the references line'
    \)

    " Restarting the process keeps the diagnostics flowing.
    call CocAction('runCommand', 'vlie.restartServer')
    call s:Open('src/main/java/app/Main.java', 'java')
    call s:Check(s:Until(90, 'index(s:Codes(), "J20004") >= 0'), 'diagnostics return after vlie.restartServer', s:Codes())
catch
    call s:Check(0, 'the test runs to the end', v:exception . ' at ' . v:throwpoint)
  endtry

  call s:Finish()
endfunction

autocmd VimEnter * ++nested call s:Run()
