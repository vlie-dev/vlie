" SPDX-FileCopyrightText: 2026 Vlie Development Team
" SPDX-License-Identifier: Apache-2.0
"
" Description: Vlie for ALE. The `vlie` linter runs `vlie check` when a file is
" saved, and the `vlie_lsp` linter runs `vlie lsp` over stdio. They are
" alternatives: when `g:ale_linters` selects `vlie_lsp` for a filetype, the
" check linter stands down, so a buffer never has both.

call ale#Set('vlie_executable', 'vlie')
call ale#Set('vlie_check_options', '')
call ale#Set('vlie_settings', {})
call ale#Set('vlie_telemetry', 0)

" The files that mark a project's root, nearest first.
let s:root_markers = [
\   '.vlie.toml',
\   'settings.gradle.kts',
\   'settings.gradle',
\   'build.gradle.kts',
\   'build.gradle',
\   'pom.xml',
\]

" The server's settings, from the server's own schema (`vlie lsp
" --settings-schema`); keys outside it are not forwarded.
let s:server_settings = [
\   'telemetry',
\   'sync',
\   'inlayHints',
\   'formatOnSave',
\   'captureBuildDiagnostics',
\   'syncEnvironmentFile',
\   'syncLoginShell',
\]

function! ale#vlie#FindProjectRoot(buffer) abort
    for l:marker in s:root_markers
        let l:path = ale#path#FindNearestFile(a:buffer, l:marker)

        if !empty(l:path)
            return fnamemodify(l:path, ':h')
        endif
    endfor

    let l:directory = fnamemodify(bufname(a:buffer), ':p:h')

    " `.git` is a file in a worktree and in a submodule.
    for l:path in ale#path#Upwards(l:directory)
        if !empty(getftype(l:path . '/.git'))
            return l:path
        endif
    endfor

    return l:directory
endfunction

" The linters selected for one filetype, resolved as ALE resolves them: a
" buffer-local List, else the buffer-local Dictionary, else the global one.
" 'all' and ALE's defaults select no linter by name.
function! s:SelectedNames(buffer, filetype) abort
    let l:local = getbufvar(a:buffer, 'ale_linters', {})

    if type(l:local) is v:t_list
        return l:local
    endif

    if type(l:local) isnot v:t_dict
        return []
    endif

    let l:names = has_key(l:local, a:filetype)
    \   ? l:local[a:filetype]
    \   : get(get(g:, 'ale_linters', {}), a:filetype, [])

    return type(l:names) is v:t_list ? l:names : []
endfunction

" Whether `vlie_lsp` is selected for a Java or Kotlin part of the buffer's
" filetype, such as `java` in `java.spring`.
function! ale#vlie#LspSelected(buffer) abort
    for l:filetype in split(getbufvar(a:buffer, '&filetype'), '\.')
        if index(['java', 'kotlin'], l:filetype) >= 0
        \   && index(s:SelectedNames(a:buffer, l:filetype), 'vlie_lsp') >= 0
            return 1
        endif
    endfor

    return 0
endfunction

" The `vlie` executable for the check linter, or an empty string (ALE then
" skips the linter) when the `vlie_lsp` linter is the one selected.
function! ale#vlie#CheckExecutable(buffer) abort
    return ale#vlie#LspSelected(a:buffer)
    \   ? ''
    \   : ale#Var(a:buffer, 'vlie_executable')
endfunction

" The `vlie` executable for the LSP linter, or an empty string unless
" `g:ale_linters` selects `vlie_lsp` for the buffer's filetype.
function! ale#vlie#LspExecutable(buffer) abort
    return ale#vlie#LspSelected(a:buffer)
    \   ? ale#Var(a:buffer, 'vlie_executable')
    \   : ''
endfunction

function! ale#vlie#CheckCommand(buffer) abort
    let l:root = ale#vlie#FindProjectRoot(a:buffer)
    let l:options = ale#Var(a:buffer, 'vlie_check_options')
    " The handler filters the project's diagnostics down to the buffer's, so a
    " limited list could hide them all. `vlie` rejects a repeated `--limit`.
    let l:limit = l:options =~# '\(^\|\s\)--limit\>' ? '' : ' --limit 0'

    return ale#command#CdString(l:root)
    \   . '%e check --format json --quiet'
    \   . l:limit
    \   . ale#Pad(l:options)
    \   . ' ' . ale#Escape(l:root)
endfunction

" The 0-based byte index of a 0-based UTF-16 column in a line. A column past
" the end of the line is the line's length.
function! ale#vlie#ByteIndex(text, utf16) abort
    let l:units = 0
    let l:bytes = 0

    for l:char in split(a:text, '\zs')
        if l:units >= a:utf16
            break
        endif

        let l:units += char2nr(l:char) > 0xFFFF ? 2 : 1
        let l:bytes += strlen(l:char)
    endfor

    return l:bytes
endfunction

function! s:Severity(severity) abort
    if a:severity is# 'error'
        return 'E'
    endif

    if a:severity is# 'warning'
        return 'W'
    endif

    return 'I'
endfunction

function! s:BufferLine(buffer, lnum) abort
    let l:lines = getbufline(a:buffer, a:lnum)

    return empty(l:lines) ? '' : l:lines[0]
endfunction

" Whether a record's project-relative file is the buffer's file.
function! s:IsBuffer(buffer, root, file) abort
    let l:path = ale#path#Simplify(fnamemodify(bufname(a:buffer), ':p'))
    let l:record = ale#path#Simplify(ale#path#GetAbsPath(a:root, a:file))

    return l:path is# l:record
endfunction

" Turns `vlie check --format json` into ALE problems for one buffer: NDJSON
" records of 0-based lines and UTF-16 columns become 1-based lines and byte
" columns. A skipped-extension record becomes a workspace warning; its
" matching stderr line is ignored. Other command error text is shown once
" at the top of the file when there are no buffer diagnostics.
function! ale#vlie#Handle(buffer, lines) abort
    let l:root = ale#vlie#FindProjectRoot(a:buffer)
    let l:problems = []
    let l:failures = []
    let l:notices = []

    for l:line in a:lines
        if empty(trim(l:line))
            continue
        endif

        try
            let l:record = json_decode(l:line)
        catch
            let l:record = 0
        endtry

        if type(l:record) is v:t_dict && has_key(l:record, 'skipped_extensions')
            call add(l:notices, l:record.message)
            continue
        endif

        " A `--limit` in the options leaves diagnostics out, which `vlie`
        " says even with `--quiet`.
        if l:line =~# '^vlie: \d\+ more diagnostics\? in .* not shown'
            call add(l:notices, trim(l:line))
            continue
        endif

        if type(l:record) isnot v:t_dict || !has_key(l:record, 'range')
            call add(l:failures, trim(l:line))

            continue
        endif

        if !s:IsBuffer(a:buffer, l:root, l:record.file)
            continue
        endif

        let l:start = l:record.range.start
        let l:end = l:record.range.end
        let l:lnum = l:start.line + 1
        let l:end_lnum = l:end.line + 1
        let l:col = ale#vlie#ByteIndex(s:BufferLine(a:buffer, l:lnum), l:start.character) + 1
        " ALE's end column is inclusive and the range's end is exclusive.
        let l:end_col = ale#vlie#ByteIndex(s:BufferLine(a:buffer, l:end_lnum), l:end.character)

        call add(l:problems, {
        \   'lnum': l:lnum,
        \   'col': l:col,
        \   'end_lnum': l:end_lnum,
        \   'end_col': max([l:end_col, l:end_lnum == l:lnum ? l:col : 1]),
        \   'type': s:Severity(l:record.severity),
        \   'code': l:record.code,
        \   'text': l:record.message,
        \})
    endfor

    for l:notice in l:notices
        call filter(l:failures, {_, text -> text isnot# 'warning: ' . l:notice && text isnot# l:notice})
    endfor
    if empty(l:problems) && !empty(l:failures)
        call add(l:problems, {'lnum': 1, 'col': 1, 'type': 'E', 'text': 'vlie check: ' . l:failures[0]})
    endif
    for l:notice in l:notices
        call add(l:problems, {'lnum': 1, 'col': 1, 'type': 'W', 'text': l:notice})
    endfor

    return l:problems
endfunction

function! ale#vlie#InitializationOptions(buffer) abort
    return {'telemetry': ale#Var(a:buffer, 'vlie_telemetry') ? v:true : v:false}
endfunction

" The `vlie` settings section the server reads from workspace configuration:
" the keys of `g:ale_vlie_settings` that the server's schema defines.
function! ale#vlie#LspConfig(buffer) abort
    let l:settings = ale#Var(a:buffer, 'vlie_settings')
    let l:section = {}

    for l:key in s:server_settings
        if has_key(l:settings, l:key)
            let l:section[l:key] = l:settings[l:key]
        endif
    endfor

    return {'vlie': l:section}
endfunction

function! ale#vlie#SettingKeys() abort
    return copy(s:server_settings)
endfunction

" Defines the two linters for a filetype.
function! ale#vlie#Define(filetype) abort
    call ale#linter#Define(a:filetype, {
    \   'name': 'vlie',
    \   'executable': function('ale#vlie#CheckExecutable'),
    \   'command': function('ale#vlie#CheckCommand'),
    \   'callback': 'ale#vlie#Handle',
    \   'lint_file': 1,
    \   'output_stream': 'both',
    \})

    call ale#linter#Define(a:filetype, {
    \   'name': 'vlie_lsp',
    \   'lsp': 'stdio',
    \   'executable': function('ale#vlie#LspExecutable'),
    \   'command': '%e lsp',
    \   'language': a:filetype,
    \   'project_root': function('ale#vlie#FindProjectRoot'),
    \   'initialization_options': function('ale#vlie#InitializationOptions'),
    \   'lsp_config': function('ale#vlie#LspConfig'),
    \})
endfunction
