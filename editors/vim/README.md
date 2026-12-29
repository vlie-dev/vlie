# Vlie for Vim

The user guide's [setup page](https://vlie.dev/editors/vim) walks
through installing it and opening a project.

Two ways to use Vlie in Vim:

- [coc.nvim](#cocnvim) with the `coc-vlie` extension gives every
  language server feature: completion, navigation, rename, code actions,
  inlay hints and formatting.
- [ALE](#ale) is the lighter setup: diagnostics from `vlie check` on
  save, or from `vlie lsp`.

Use one of them for Java and Kotlin, not both.

## coc.nvim

With [coc.nvim](https://github.com/neoclide/coc.nvim) 0.0.82 or later:

`coc-vlie` isn't on npm yet, so `:CocInstall` can't find it. Build it
from a checkout of the release's tag, with Node.js 20 or later:

```sh
cd vlie/editors/vim/coc-vlie
npm ci
npm run build
```

Then add the folder to your `vimrc`:

```vim
set runtimepath^=/path/to/vlie/editors/vim/coc-vlie
```

Vim must set the `kotlin` filetype for `.kt` files. Recent Vim releases
do.

### The server

The extension starts the first usable pair it finds. Keep a matching
`vlied` beside any `vlie` you install yourself.

1. the user-level `vlie.server.path` setting;
2. in trusted roots, mise or aqua project pins, then compatible system
   pairs on PATH and known package-manager locations, with preference
   for a running daemon;
3. the matching release pair in the cache or bundled with the extension.
   If absent, the extension downloads the exact-tag archive with `curl`,
   which honors the proxy variables and system certificates, and
   verifies its SHA-256 checksum.

Set `vlie.server.trustedRoots` in user settings to the canonical
workspace root paths where discovery is permitted. The server
independently checks its trust list for build execution.

### Settings

Set them in `:CocConfig`:

| Setting                           | Default  | Meaning                                                                                                                                                                            |
| --------------------------------- | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie.enable`                     | `true`   | Start the server for Java and Kotlin files.                                                                                                                                        |
| `vlie.server.path`                | `""`     | The `vlie` binary to start (user settings only).                                                                                                                                   |
| `vlie.server.source`              | `"auto"` | `auto`, `system`, or `bundled` (user settings only).                                                                                                                               |
| `vlie.server.trustedRoots`        | `[]`     | Canonical roots allowed to discover system installations (user settings only).                                                                                                     |
| `vlie.daemon.address`             | `""`     | Remote daemon address (user settings only); overrides `VLIE_DAEMON_ADDRESS` and `VLIE_DAEMON_ADDR` when non-empty, leaving the environment and `config.toml` in charge when empty. |
| `vlie.server.download`            | `true`   | Download the matching release if neither cached nor bundled.                                                                                                                       |
| `vlie.server.env`                 | `{}`     | Environment for the server (user settings only).                                                                                                                                   |
| `vlie.sync`                       | `"ask"`  | Ask before a project sync, or run it `"automatic"`.                                                                                                                                |
| `vlie.formatOnSave`               | `false`  | Format a document before saving it.                                                                                                                                                |
| `vlie.inlayHints.types`           | `true`   | Show inferred types.                                                                                                                                                               |
| `vlie.inlayHints.parameterNames`  | `true`   | Show parameter names before literal arguments.                                                                                                                                     |
| `vlie.inlayHints.lambdaReceivers` | `true`   | Show what `this` is in a Kotlin lambda.                                                                                                                                            |
| `vlie.inlayHints.lambdaReturns`   | `true`   | Show which Kotlin lambda a result belongs to.                                                                                                                                      |
| `vlie.captureBuildDiagnostics`    | `true`   | Capture the build's own javac diagnostics on a sync.                                                                                                                               |
| `vlie.syncEnvironmentFile`        | `""`     | A file of `NAME=value` lines a project sync adds to the environment.                                                                                                               |
| `vlie.syncLoginShell`             | `false`  | Add the login shell's environment to a project sync.                                                                                                                               |
| `vlie.telemetry`                  | `false`  | Send telemetry events to the editor.                                                                                                                                               |

### Semantic highlighting

Set `"semanticTokens.enable": true` in `:CocConfig`. coc-vlie links the
`CocSemType*` groups for what Vlie adds to LSP 3.17: the `label` type
and the modifiers `smartCast`, `mutable`, `extension`, `nullable` and
`platformType`. coc.nvim names a group after all of a token's modifiers,
such as `CocSemTypeModVariableDeclarationDefinitionMutable`, which
`:CocCommand semanticTokens.inspect` shows. The links are default ones,
so your own `:highlight link` of that group wins.

ALE shows no semantic tokens.

### Commands

Run them with `:CocCommand`:

| Command              | Effect                                   |
| -------------------- | ---------------------------------------- |
| `vlie.sync`          | Sync the project model from the build.   |
| `vlie.restart`       | Re-index the workspace.                  |
| `vlie.restartServer` | Stop and start the server process.       |
| `vlie.openBuildFile` | Open the folder's build file.            |
| `vlie.showOutput`    | Show the server's log.                   |
| `vlie.info`          | Show server version, source, and daemon. |

Reference code lenses open their results in coc.nvim's list.

## ALE

With [ALE](https://github.com/dense-analysis/ale) installed and `vlie`
on `PATH`, add this directory of a Vlie checkout to your `runtimepath`:

```vim
set runtimepath+=/path/to/vlie/editors/vim/ale
```

Then choose one mode. To run `vlie check` when you save:

```vim
let g:ale_linters = {'java': ['vlie'], 'kotlin': ['vlie']}
let g:ale_lint_on_text_changed = 'never'
let g:ale_lint_on_insert_leave = 0
let g:ale_lint_on_save = 1
```

To run `vlie lsp` as ALE's language server, with diagnostics as you type
and ALE's definition, references, hover and completion commands:

```vim
let g:ale_linters = {'java': ['vlie_lsp'], 'kotlin': ['vlie_lsp']}
```

| Variable                   | Default  | Meaning                                              |
| -------------------------- | -------- | ---------------------------------------------------- |
| `g:ale_vlie_executable`    | `'vlie'` | The binary both linters run.                         |
| `g:ale_vlie_check_options` | `''`     | More arguments for `vlie check`.                     |
| `g:ale_vlie_settings`      | `{}`     | Server settings, such as `{'formatOnSave': v:true}`. |
| `g:ale_vlie_telemetry`     | `0`      | Send telemetry events in the `vlie_lsp` mode.        |

The linter runs `vlie check` with `--limit 0`, so no diagnostic of the
file is left out. A `--limit` in `g:ale_vlie_check_options` replaces it.

## Trust and project sync

A project sync runs the project's build, so the server syncs only
folders you have trusted. Workspace-supplied extensions also require
trust. Grant trust with `vlie trust --grant` in the project directory
without running a build, or trust and sync with `vlie sync --trust`.
List trusted folders with `vlie trust`, and revoke trust with
`vlie trust --revoke`.

## Developing

With [mise](https://mise.jdx.dev), `mise run ci` in this directory runs
every check: coc-vlie's format, lint, types, unit tests and package,
then both ALE modes and the packed extension in headless Vim against a
server built from the checkout. `test/run.sh <vlie>` runs the Vim tests
alone.

After a server setting changes, record its schema again:

```sh
mise run settings -- --server <path to vlie>
```

Licensed under the [Apache License, Version 2.0](coc-vlie/LICENSE).
