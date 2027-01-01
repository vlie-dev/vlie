# Vlie for Neovim

The user guide's [setup page](https://vlie.dev/editors/neovim) walks
through installing it and opening a project.

Java and Kotlin language support from
[Vlie](https://github.com/vlie-dev/vlie) on Neovim's built-in LSP
client. It needs Neovim 0.11 or later, and no nvim-lspconfig.

## Install

Install the plugin and the server by hand, both from the same
[GitHub release](https://github.com/vlie-dev/vlie/releases). The release
must be one whose source holds this plugin, with `lsp/vlie.lua` in
`editors/neovim/`.

On Linux and macOS, set the version and your platform
(`linux-x64-glibc`, `linux-arm64-glibc`, `linux-x64-musl`,
`linux-arm64-musl`, `darwin-x64` or `darwin-arm64`):

```sh
version=0.0.0        # the release, without the `v`
platform=linux-x64-glibc
base=https://github.com/vlie-dev/vlie
curl -fLO $base/releases/download/v$version/vlie-$version-$platform.tar.gz
curl -fLO $base/releases/download/v$version/SHA256SUMS
curl -fL -o vlie-source.tar.gz $base/archive/refs/tags/v$version.tar.gz
sha256sum -c --ignore-missing SHA256SUMS  # macOS: shasum -a 256 -c --ignore-missing

# The server: `vlie` and `vlied` side by side, in a directory on `PATH`.
mkdir -p ~/.local/bin
tar -xzf vlie-$version-$platform.tar.gz -C ~/.local/bin vlie vlied

# The plugin, as a native package.
tar -xzf vlie-source.tar.gz
plugin=~/.local/share/nvim/site/pack/vlie/start/vlie.nvim
rm -rf "$plugin"
mkdir -p "$(dirname "$plugin")"
cp -R vlie-$version/editors/neovim "$plugin"
```

On Windows, take `vlie-<version>-win32-x64.zip` (or `-arm64`) and the
release's **Source code (zip)**. Unpack `vlie.exe` and `vlied.exe` into
one directory on `PATH`, and copy `editors\neovim` to
`%LOCALAPPDATA%\nvim-data\site\pack\vlie\start\vlie.nvim`.

Then enable the server in `init.lua`, and check the result with
`:checkhealth vlie` in a Java or Kotlin file:

```lua
require('vlie').setup({ server = { path = vim.fn.expand('~/.local/bin/vlie') } })
vim.lsp.enable('vlie')
```

`:helptags ALL` makes `:help vlie` available.

To upgrade, run the same steps for the new version, which replaces the
binaries and the plugin directory, and restart Neovim. Keep the two on
one version for the matching release. Compatible system releases may
have different versions. On Windows set the absolute path to `vlie.exe`.

From a checkout of the repository, build with
`cargo build --release -p vlie -p vlied`, put `target/release` on
`PATH`, and point your plugin manager at `editors/neovim/`, for example
`{ dir = '/path/to/vlie/editors/neovim', lazy = false }` with lazy.nvim.

## The server

The plugin resolves a compatible `vlie` and sibling `vlied` per
workspace:

1. An explicit absolute `server.path` (or `settings.vlie.server.path`).
2. In trusted workspaces, project pins from mise or aqua.
3. In trusted workspaces, system installations, preferring a pair with a
   running local daemon.
4. The plugin's exact release, cached or downloaded with
   `server.download = true` and checked against `SHA256SUMS`.

Set `server.source` to `auto`, `system` or `bundled` to select the
resolution policy. Without a trusted root or cached release, configure
an absolute path or enable downloads. Trust can be declared with the
`trusted` option or read through a cached release. The editor protocol
must be 2 through 14; for remote daemons the initialize response
determines compatibility. Set `daemon.address` (or
`settings.vlie.daemon.address`) to select a remote daemon; a non-empty
setting overrides `VLIE_DAEMON_ADDRESS` and `VLIE_DAEMON_ADDR`, while an
empty setting leaves `VLIE_DAEMON_ADDRESS`, then `VLIE_DAEMON_ADDR`,
then `[daemon] address` in `config.toml` in charge.

```lua
require('vlie').setup({
  server = { path = nil, source = 'auto', env = {}, download = false },
  daemon = { address = nil },
  trusted = nil,          -- true, false or function(root)
  inlay_hints = true,
  semantic_tokens = true,
  code_lens = true,
  treesitter = true,
})

vim.lsp.config('vlie', {
  settings = { vlie = { formatOnSave = true, inlayHints = { types = false } } },
})
```

`settings.vlie` takes the server's settings (`:Vlie settings` lists
them) and `java.enabled`, `kotlin.enabled`, `server.path`,
`server.source`, `server.env` and `daemon.address`.

## Commands

| Command             | Effect                                                    |
| ------------------- | --------------------------------------------------------- |
| `:Vlie` or `info`   | The binary, its source and version, the root and trust    |
| `:Vlie sync`        | Sync the project model, after explaining what a sync runs |
| `:Vlie restart`     | Start a new server                                        |
| `:Vlie trust`       | Add the root to the trust list `vlie trust` keeps         |
| `:Vlie log`         | Open Neovim's LSP log                                     |
| `:Vlie settings`    | List the settings and their values                        |
| `:Vlie syntax-tree` | The server's syntax tree of the buffer                    |
| `:Vlie item-tree`   | The server's item tree of the buffer                      |
| `:Vlie metrics`     | The server's metrics                                      |

`:checkhealth vlie` reports the binary, protocol compatibility, daemon
state, trust, the project model and the Tree-sitter parsers.

Sync runs the project's build, so it is refused until the folder is
trusted (`:Vlie trust`, `vlie trust --grant` or the `trusted` option).

For a statusline, `require('vlie').statusline()` returns the indexing or
sync state, and the `User VlieStatus` autocommand says when it changes.
With several projects open, `:Vlie` acts on the one the current buffer
belongs to. Library classes open as read-only `vlie-lib:` buffers.
Reference code lenses open the quickfix list. Completion adds imports
with Neovim's completion, nvim-cmp and blink.cmp. blink.cmp waits 100 ms
for an import when you accept an item it has not resolved yet; raise
`completion.accept.resolve_timeout_ms` if imports go missing.

## Semantic highlighting

The plugin links `@lsp.mod.<modifier>` and
`@lsp.typemod.<type>.<modifier>` groups for what Vlie adds to the LSP
legend to standard groups. `:help vlie-highlights` lists them.

## Tree-sitter

Until the server's semantic tokens arrive, the pinned grammars highlight
as the languages `vlie_java` and `vlie_kotlin`, apart from any other
Java or Kotlin parser. With nvim-treesitter, run
`:TSInstall vlie_java vlie_kotlin` and restart Neovim. Java and Kotlin
buffers are highlighted when their parser is installed, and indented
when nvim-treesitter is too.

## Tests

```sh
cargo build -p vlie -p vlied
cargo xtask editor-test neovim-parsers /tmp/vlie-parsers
VLIE_TEST_PARSERS=/tmp/vlie-parsers cargo xtask editor-test neovim
```

`VLIE_TEST_NVIM` picks the Neovim. `VLIE_TEST_PLUGINS` names a directory
holding `nvim-cmp`, `cmp-nvim-lsp`, `blink.cmp` and `nvim-treesitter`
for the completion and indentation tests.
`cargo xtask editor-test neovim-e2e` opens the Maven and Gradle projects
with a release build.
