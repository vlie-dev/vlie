# Vim

Use [coc.nvim](#cocnvim) for every language server feature, or
[ALE](#ale) for diagnostics and navigation. Use one of the two. The
[plugin's README](https://github.com/vlie-dev/vlie/blob/main/editors/vim/README.md)
has its details.

## Install

Install `vlie` and `vlied` as
[Getting started](../getting-started.md#install) describes, and check
that your editor finds them:

```console verified
$ vlie version
vlie ...
```

Check out the tag of your release, and set `VLIE_SOURCE` to the
checkout:

```sh
git clone --depth 1 --branch v<version> https://github.com/vlie-dev/vlie
export VLIE_SOURCE="$PWD/vlie"
```

### coc.nvim

With coc.nvim 0.0.82 or later and Node.js 20 or later, build the
extension. If you don't have coc.nvim yet, the first command gets it.

```console verified needs=npm
$ git clone -q --depth 1 --branch v0.0.82 https://github.com/neoclide/coc.nvim ~/coc.nvim
$ cp -R "$VLIE_SOURCE/editors/vim/coc-vlie" ~/coc-vlie
$ cd ~/coc-vlie && npm ci --silent && npm run --silent build
...
```

Add both to your `vimrc`, leaving out the coc.nvim line if it already
loads, and tell the extension which `vlie` to start. This writes
`coc-settings.json` only if you have none; otherwise set
`vlie.server.path` in `:CocConfig`.

```console verified needs=npm
$ printf '%s\n' '' \
    'filetype plugin on' \
    'set runtimepath^=~/coc.nvim' \
    'set runtimepath^=~/coc-vlie' >> ~/.vimrc
$ mkdir -p ~/.vim
$ test -e ~/.vim/coc-settings.json || \
    printf '{ "vlie.server.path": "%s" }\n' "$(command -v vlie)" \
    > ~/.vim/coc-settings.json
...
```

### ALE

With [ALE](https://github.com/dense-analysis/ale) installed, add Vlie's
linters. They run the `vlie` on your `PATH`, or the one
`g:ale_vlie_executable` names.

```console verified needs=vim
$ git clone -q --depth 1 --branch v4.0.0 https://github.com/dense-analysis/ale ~/ale
$ printf '%s\n' '' \
    'filetype plugin on' \
    'set runtimepath^=~/ale' \
    "let &runtimepath .= ',' . \$VLIE_SOURCE . '/editors/vim/ale'" \
    "let g:ale_linters = {'java': ['vlie_lsp'], 'kotlin': ['vlie_lsp']}" >> ~/.vimrc
...
```

In your own `vimrc`, write the path of your checkout in place of
`$VLIE_SOURCE`.

## Open a project

In the root of a Maven or Gradle project, sync it once. The sync runs
the project's build, so `--trust` is for a project whose build you would
run yourself.

```console verified
$ vlie sync --trust
...
Success! Synced 1 module(s) to .vlie/project.json
```

Then open a Java or Kotlin file. With coc.nvim, this waits for the
extension to start the server:

```console verified needs=npm
$ vim -Nu ~/.vimrc -i NONE -es src/main/java/example/App.java \
    -c 'autocmd VimEnter * ++nested for i in range(900) | if get(g:, "coc_service_initialized", 0) && !empty(filter(copy(CocAction("services")), {_, s -> s.id =~# "vlie" && s.state ==# "running"})) | verbose echo "coc-vlie running" | qa! | endif | sleep 100m | endfor | cquit'
...
coc-vlie running
```

With ALE, this shows that Vim loads the linters:

```console verified needs=vim
$ vim -Nu ~/.vimrc -i NONE -es src/main/java/example/App.java \
    -c "verbose echo join(map(ale#linter#Get(&filetype), 'v:val.name'))" -c 'qa!'
...
...vlie_lsp...
```

## Settings

- **coc.nvim**, in `:CocConfig`: `vlie.enable`, `vlie.server.path`,
  `.source`, `.trustedRoots`, `.download`, `.env`,
  `vlie.daemon.address`, `vlie.sync`, `vlie.formatOnSave`,
  `vlie.inlayHints.*`, `vlie.captureBuildDiagnostics` and
  `vlie.telemetry`.
- **ALE**: `g:ale_vlie_executable`, `g:ale_vlie_check_options`,
  `g:ale_vlie_settings` and `g:ale_vlie_telemetry`.

## Troubleshooting

- **Logs:** `:CocCommand vlie.showOutput`, or `:ALEInfo` with ALE.
- **Restart:** `:CocCommand vlie.restartServer`, or `:ALEStopAllLSPs`
  with ALE, which starts the server again on the next file.
- **Which server runs:** `:CocCommand vlie.info`.
