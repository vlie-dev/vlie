# Vlie for Neovim

Install `vlie` on PATH and load nvim-lspconfig with its legacy setup API.
Add this directory to your runtime path and run the plugin before setup.

```lua
vim.opt.runtimepath:append('/path/to/vlie/editors/neovim')
vim.cmd('runtime plugin/vlie.lua')
require("lspconfig").vlie.setup({})
```

Open a Java or Kotlin file. The client looks for Gradle, Maven, `.vlie.toml`
or Git roots and enables inlay hints on Neovim 0.10 and later. Neovim
versions without diagnostic refresh support receive push diagnostics, so
project syncs refresh their problems automatically.
Use `:VlieSync` to refresh the build model and restart after success,
`:VlieRestart` to restart directly, and `:VlieLog` or `:VlieInfo` for diagnostics.
A failed server sync offers **Show Log** to open the Neovim LSP log and
**Retry** to sync the affected folder again.
Reference code lenses open their results in the quickfix list.
