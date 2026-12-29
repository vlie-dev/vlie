# Neovim

Vlie's plugin needs Neovim 0.11 or later. The
[plugin's README](https://github.com/vlie-dev/vlie/blob/main/editors/neovim/README.md)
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

Copy the plugin into a native package directory:

```console verified needs=nvim
$ mkdir -p ~/.local/share/nvim/site/pack/vlie/start
$ cp -R "$VLIE_SOURCE/editors/neovim" ~/.local/share/nvim/site/pack/vlie/start/vlie.nvim
...
```

## Point the plugin at `vlie`

Enable the server in `init.lua`. This adds two lines that use the `vlie`
on your `PATH` to the end of yours, or creates it. If your configuration
is `init.vim`, put them in a `lua` block there instead.

```console verified needs=nvim
$ mkdir -p ~/.config/nvim
$ printf '%s\n' '' \
    'require("vlie").setup({ server = { path = vim.fn.exepath("vlie") } })' \
    'vim.lsp.enable("vlie")' >> ~/.config/nvim/init.lua
...
```

## Open a project

In the root of a Maven or Gradle project, sync it once. The sync runs
the project's build, so `--trust` is for a project whose build you would
run yourself.

```console verified
$ vlie sync --trust
...
Success! Synced 1 module(s) to .vlie/project.json
```

Open a Java or Kotlin file and run `:checkhealth vlie`. This command
does the same from a shell, and waits for the server to attach:

```console verified needs=nvim
$ nvim --headless src/main/java/example/App.java \
    +'lua if vim.wait(60000, function() local c = vim.lsp.get_clients({ bufnr = 0, name = "vlie" })[1]; return c ~= nil and c.initialized end) then io.write("\nvlie attached\n") end' \
    +qa
...
vlie attached
...
```

## Settings

`require("vlie").setup` takes `server` (`path`, `source`, `env`,
`download`, `release_url`), `daemon.address`, `trusted`, `inlay_hints`,
`semantic_tokens`, `code_lens` and `treesitter`. Server settings go in
`settings.vlie` of `vim.lsp.config("vlie", ...)`; `:Vlie settings` lists
them.

## Troubleshooting

- **Health:** `:checkhealth vlie` reports the binary, daemon, trust and
  project model.
- **Logs:** `:Vlie log`.
- **Restart:** `:Vlie restart`.
