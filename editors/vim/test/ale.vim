" SPDX-FileCopyrightText: 2026 Vlie Development Team
" SPDX-License-Identifier: Apache-2.0
"
" The ALE tests: the check linter's handler on recorded output, then both
" linters against a real `vlie` on the Java and Kotlin fixtures. Run with
"
"   VLIE_BIN=<vlie> VLIE_VIM_ALE=<ale checkout> VLIE_ALE_MODE=check|lsp \
"       vim -Nu test/vimrc -es -S test/ale.vim
"
" `check` runs the unit and `vlie check` tests; `lsp` runs the LSP linter.
" The result lines go to $VLIE_VIM_RESULT and a failure exits non-zero.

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

function! s:Equal(expected, actual, what) abort
    call s:Check(a:expected ==# a:actual, a:what, [a:expected, a:actual])
endfunction

function! s:Finish() abort
    call add(s:log, s:failures ? s:failures . ' failed' : 'all passed')
    call writefile(s:log, !empty($VLIE_VIM_RESULT) ? $VLIE_VIM_RESULT : g:vlie_test_root . '/result.txt')
    execute s:failures ? 'cquit' : 'qall!'
endfunction

function! s:Open(relative, filetype) abort
    execute 'silent edit ' . fnameescape(g:vlie_fixture . '/' . a:relative)
    execute 'set filetype=' . a:filetype
    return bufnr('%')
endfunction

" Waits for ALE to finish with a buffer, or for the deadline.
function! s:Wait(buffer, seconds, until) abort
    let l:waited = 0

    while l:waited < a:seconds * 1000
        if !ale#engine#IsCheckingBuffer(a:buffer) && call(a:until, [a:buffer])
            return 1
        endif

        sleep 100m
        let l:waited += 100
    endwhile

    return 0
endfunction

" What ALE did for a buffer: whether a linter is still at work, and each
" command with its status, exit code and output.
function! s:Linting(buffer) abort
    return {
    \   'checking': ale#engine#IsCheckingBuffer(a:buffer),
    \   'history': getbufvar(a:buffer, 'ale_history', []),
    \}
endfunction

function! s:HasProblems(buffer) abort
    return !empty(ale#engine#GetLoclist(a:buffer))
endfunction

" The server's first report holds syntax findings only; the semantic ones
" follow once it has indexed.
function! s:HasCode(code, buffer) abort
    return index(map(copy(ale#engine#GetLoclist(a:buffer)), 'v:val.code'), a:code) >= 0
endfunction

function! s:Anything(buffer) abort
    return 1
endfunction

function! s:Units() abort
    " Columns: UTF-16 units to bytes.
    call s:Equal(0, ale#vlie#ByteIndex('abc', 0), 'byte index at the start')
    call s:Equal(2, ale#vlie#ByteIndex('abc', 2), 'byte index in ASCII')
    call s:Equal(3, ale#vlie#ByteIndex("a\u00e9b", 2), 'byte index after a two-byte character')
    call s:Equal(5, ale#vlie#ByteIndex("a\U0001F600b", 3), 'byte index after a surrogate pair')
    call s:Equal(3, ale#vlie#ByteIndex('abc', 99), 'byte index past the end')

    let l:buffer = s:Open('src/main/java/app/Main.java', 'java')
    let l:record = {
    \   'file': 'src/main/java/app/Main.java',
    \   'range': {'start': {'line': 5, 'character': 15}, 'end': {'line': 5, 'character': 17}},
    \   'severity': 'error',
    \   'code': 'J00001',
    \   'message': 'bad character',
    \}
    let l:other = extend(copy(l:record), {'file': 'src/main/java/app/Clean.java'})
    let l:warning = extend(copy(l:record), {'severity': 'warning', 'code': 'J1'})
    let l:info = extend(copy(l:record), {'severity': 'hint', 'code': 'J2'})

    let l:found = ale#vlie#Handle(l:buffer, [
    \   json_encode(l:record), json_encode(l:other), '', json_encode(l:warning), json_encode(l:info),
    \])
    call s:Equal(3, len(l:found), 'only the buffer''s records are kept')
    " "        return 😀missing;": the emoji is two UTF-16 units and four bytes.
    call s:Equal(
    \   {'lnum': 6, 'col': 16, 'end_lnum': 6, 'end_col': 19, 'type': 'E', 'code': 'J00001', 'text': 'bad character'},
    \   l:found[0],
    \   'a record becomes a problem at its byte columns'
    \)
    call s:Equal(['E', 'W', 'I'], map(copy(l:found), 'v:val.type'), 'severities map to ALE types')

    call s:Equal([], ale#vlie#Handle(l:buffer, []), 'clean output has no problems')
    call s:Equal([], ale#vlie#Handle(l:buffer, [json_encode(l:other)]), 'other files'' records have no problems')

    let l:notice = {'skipped_extensions': ['own'], 'message': 'Workspace extensions skipped until trusted'}
    let l:warning = ale#vlie#Handle(l:buffer, ['warning: ' . l:notice.message, json_encode(l:notice)])
    call s:Equal([{'lnum': 1, 'col': 1, 'type': 'W', 'text': l:notice.message}], l:warning, 'extension notice is one warning')
    let l:failed = ale#vlie#Handle(l:buffer, ['error: sync refused: untrusted workspace'])
    call s:Equal(1, len(l:failed), 'operational error text becomes one problem')
    call s:Check(l:failed[0].text =~# 'untrusted workspace' && l:failed[0].lnum == 1, 'the problem names the failure at line 1')

    " The root is the project directory, a path with a space in it.
    call s:Equal(g:vlie_fixture, ale#vlie#FindProjectRoot(l:buffer), 'the project root is the .vlie.toml directory')

    " Without a build file it is the repository, whose `.git` can be a file, and
    " without a repository the file's directory.
    let l:scratch = resolve(tempname())
    call mkdir(l:scratch . '/repository/.git', 'p')
    call mkdir(l:scratch . '/repository/src', 'p')
    call mkdir(l:scratch . '/worktree/src', 'p')
    call mkdir(l:scratch . '/plain/src', 'p')
    call writefile(['gitdir: elsewhere'], l:scratch . '/worktree/.git')
    for [l:file, l:root] in [
    \   ['repository/src/App.java', 'repository'],
    \   ['worktree/src/App.java', 'worktree'],
    \   ['plain/src/App.java', 'plain/src'],
    \]
        let l:outside = bufadd(l:scratch . '/' . l:file)
        call s:Equal(l:scratch . '/' . l:root, ale#vlie#FindProjectRoot(l:outside), 'the project root of ' . l:file)
        execute 'bwipeout ' . l:outside
    endfor
    call delete(l:scratch, 'rf')

    let l:command = ale#vlie#CheckCommand(l:buffer)
    call s:Check(l:command =~# '%e check --format json --quiet --limit 0 ', 'the command runs vlie check as JSON, unlimited', l:command)
    let g:ale_vlie_check_options = '--limit=5'
    let l:limited = ale#vlie#CheckCommand(l:buffer)
    call s:Check(l:limited =~# '--quiet --limit=5 ' && l:limited !~# '--limit 0', 'a --limit option replaces the default', l:limited)
    let g:ale_vlie_check_options = ''

    let l:omitted = 'vlie: 3 more diagnostics in 2 files not shown; pass --limit 0 or narrow the paths'
    call s:Equal(
    \   [{'lnum': 1, 'col': 1, 'type': 'W', 'text': l:omitted}],
    \   ale#vlie#Handle(l:buffer, [json_encode(l:other), l:omitted]),
    \   'the omission line is a warning, not an error'
    \)
    call s:Check(l:command =~# 'my\\\? project' || l:command =~# "my project", 'the command quotes the root', l:command)

    " The two modes exclude each other.
    let g:ale_linters = {'java': ['vlie']}
    call s:Equal('' . g:ale_vlie_executable, ale#vlie#CheckExecutable(l:buffer), 'check mode runs vlie check')
    call s:Equal('', ale#vlie#LspExecutable(l:buffer), 'check mode leaves the LSP linter off')
    let g:ale_linters = {'java': ['vlie_lsp']}
    call s:Equal('', ale#vlie#CheckExecutable(l:buffer), 'LSP mode leaves the check linter off')
    call s:Equal('' . g:ale_vlie_executable, ale#vlie#LspExecutable(l:buffer), 'LSP mode runs vlie lsp')
    unlet g:ale_linters
    let g:ale_linters = {}

    " Every way ALE selects a linter: the LSP linter is on exactly when ALE
    " itself would run it.
    for [l:filetype, l:local, l:global, l:on] in [
    \   ['java', ['vlie_lsp'], {}, 1],
    \   ['java', ['vlie'], {'java': ['vlie_lsp']}, 0],
    \   ['java', {'java': ['vlie_lsp']}, {'java': ['vlie']}, 1],
    \   ['java', {'kotlin': ['vlie']}, {'java': ['vlie_lsp']}, 1],
    \   ['java', 'all', {'java': ['vlie_lsp']}, 0],
    \   ['java.spring', v:null, {'java': ['vlie_lsp']}, 1],
    \   ['java.spring', ['vlie_lsp'], {}, 1],
    \   ['java', v:null, {}, 0],
    \]
        let &filetype = l:filetype
        let g:ale_linters = l:global

        if l:local isnot v:null
            let b:ale_linters = l:local
        endif

        let l:case = string([l:filetype, l:local, l:global])
        call s:Equal(l:on, !empty(ale#vlie#LspExecutable(l:buffer)), 'LSP linter selection ' . l:case)
        call s:Equal(!l:on, !empty(ale#vlie#CheckExecutable(l:buffer)), 'check linter selection ' . l:case)

        " With nothing selected ALE runs every linter, and ours stay apart.
        if type(l:local) isnot v:t_string && (l:local isnot v:null || !empty(l:global))
            let l:names = map(ale#linter#Get(&filetype), 'v:val.name')
            call s:Equal(l:on, index(l:names, 'vlie_lsp') >= 0, 'ALE agrees ' . l:case)
        endif

        unlet! b:ale_linters
    endfor

    set filetype=java
    let g:ale_linters = {}

    " The settings ALE forwards are the sections of the server's schema.
    let l:schema = json_decode(join(readfile(g:vlie_test_root . '/coc-vlie/schema/settings.schema.json'), "\n"))
    let l:sections = map(keys(l:schema.properties), 'split(v:val, "\\.")[1]')
    call s:Equal(uniq(sort(l:sections)), sort(ale#vlie#SettingKeys()), 'ALE forwards every server setting')

    " Only the schema's settings go to the server.
    let g:ale_vlie_settings = {'sync': 'ask', 'server': {'path': '/x'}, 'formatOnSave': v:true}
    call s:Equal({'vlie': {'sync': 'ask', 'formatOnSave': v:true}}, ale#vlie#LspConfig(l:buffer), 'only the server''s settings are forwarded')
    let g:ale_vlie_settings = {}
    call s:Equal({'telemetry': v:false}, ale#vlie#InitializationOptions(l:buffer), 'telemetry is off by default')

    for l:filetype in ['java', 'kotlin']
        let l:names = map(ale#linter#GetAll([l:filetype]), 'v:val.name')
        call s:Check(index(l:names, 'vlie') >= 0 && index(l:names, 'vlie_lsp') >= 0, l:filetype . ' has both linters', l:names)
    endfor
endfunction

" `vlie check` on save, on a file with findings and on a clean one.
function! s:Check_mode() abort
    let g:ale_linters = {'java': ['vlie'], 'kotlin': ['vlie']}

    for [l:relative, l:filetype, l:codes] in [
    \   ['src/main/java/app/Main.java', 'java', ['J20004', 'J00001', 'J01073']],
    \   ['src/main/kotlin/Main.kt', 'kotlin', ['K08001']],
    \   ['src/main/java/app/Clean.java', 'java', []],
    \]
        let l:buffer = s:Open(l:relative, l:filetype)
        call ale#Queue(0, 'lint_file', l:buffer)
        let l:done = s:Wait(l:buffer, 60, empty(l:codes) ? 's:Anything' : 's:HasProblems')
        let l:loclist = ale#engine#GetLoclist(l:buffer)
        call s:Check(l:done, l:relative . ' finishes linting', s:Linting(l:buffer))
        call s:Equal(sort(copy(l:codes)), sort(map(copy(l:loclist), 'v:val.code')), l:relative . ' reports its findings')
        for l:item in l:loclist
            call s:Check(l:item.lnum > 0 && l:item.col > 0 && l:item.bufnr == l:buffer, l:relative . ' ' . l:item.code . ' has a position', l:item)
        endfor
    endfor

    " The Kotlin finding sits after "é😀" on its line: byte column, not UTF-16.
    let l:buffer = s:Open('src/main/kotlin/Main.kt', 'kotlin')
    let l:item = ale#engine#GetLoclist(l:buffer)[0]
    call s:Equal(4, l:item.lnum, 'the Kotlin finding is on line 4')
    call s:Equal(stridx(getline(4), 'B()') + 1, l:item.col, 'the Kotlin finding starts at its byte column')
endfunction

" `vlie lsp` as ALE's language server.
function! s:Lsp_mode() abort
    let g:ale_linters = {'java': ['vlie_lsp'], 'kotlin': ['vlie_lsp']}

    let l:buffer = s:Open('src/main/java/app/Main.java', 'java')
    call ale#Queue(0, '', l:buffer)
    let l:done = s:Wait(l:buffer, 90, function('s:HasCode', ['J20004']))
    call s:Check(l:done, 'the language server reports Java diagnostics')
    let l:codes = map(copy(ale#engine#GetLoclist(l:buffer)), 'v:val.code')
    call s:Check(index(l:codes, 'J20004') >= 0, 'the Java diagnostics carry the server''s codes', l:codes)

    let l:buffer = s:Open('src/main/kotlin/Main.kt', 'kotlin')
    call ale#Queue(0, '', l:buffer)
    let l:done = s:Wait(l:buffer, 90, function('s:HasCode', ['K08001']))
    call s:Check(l:done, 'the language server reports Kotlin diagnostics')
    let l:codes = map(copy(ale#engine#GetLoclist(l:buffer)), 'v:val.code')
    call s:Check(index(l:codes, 'K08001') >= 0, 'the Kotlin diagnostics carry the server''s codes', l:codes)
endfunction

try
    if $VLIE_ALE_MODE is# 'lsp'
        call s:Lsp_mode()
    else
        call s:Units()
        call s:Check_mode()
    endif
catch
    call s:Check(0, 'the test runs to the end', v:exception . ' at ' . v:throwpoint)
endtry

call s:Finish()
