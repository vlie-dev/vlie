# coc-vlie

Java and Kotlin from the [Vlie](https://github.com/vlie-dev/vlie)
language server, with no JVM, for
[coc.nvim](https://github.com/neoclide/coc.nvim).

The extension isn't on npm yet. To install it from a checkout, see
[editors/vim/README.md](https://github.com/vlie-dev/vlie/blob/main/editors/vim/README.md).

The extension starts `vlie lsp` for Java and Kotlin files. Your
`vlie.server.path` setting wins. When all workspace roots are explicitly
listed in your user setting `vlie.server.trustedRoots`, it tries mise
and aqua project pins and then compatible system pairs, preferring a
running daemon. The matching cached, bundled, or downloaded release is
the fallback. `vlie.server.source` accepts `auto`, `system`, or
`bundled`. The extension verifies the exact-tag archive checksum and
requires the sibling `vlied`. Set `vlie.daemon.address` in user settings
for a remote daemon; a non-empty value overrides `VLIE_DAEMON_ADDRESS`
and `VLIE_DAEMON_ADDR`, while an empty value leaves
`VLIE_DAEMON_ADDRESS`, then `VLIE_DAEMON_ADDR`, then `[daemon] address`
in `config.toml` in charge. `:CocCommand vlie.info` shows the running
version, source, and daemon.

See
[editors/vim/README.md](https://github.com/vlie-dev/vlie/blob/main/editors/vim/README.md)
for the settings, commands, trust and the ALE alternative.
