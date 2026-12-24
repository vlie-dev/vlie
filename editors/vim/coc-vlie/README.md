# coc-vlie

Java and Kotlin from the [Vlie](https://github.com/vlie-dev/vlie) language
server, with no JVM, for [coc.nvim](https://github.com/neoclide/coc.nvim).

```vim
:CocInstall coc-vlie
```

That installs the newest stable release. Name the version to install a
pre-release: `:CocInstall coc-vlie@0.0.2-pre-alpha`.

The extension starts `vlie lsp` for Java and Kotlin files. It looks for the
server in this order: your `vlie.server.path` setting, the release of this
exact version from its cache or bundled archive, then `vlie` on `PATH`. If the
bundled archive is missing, the extension can download it from GitHub. The
extension verifies the archive checksum before installing it and requires
`vlied` beside `vlie` for every candidate.

See [editors/vim/README.md](https://github.com/vlie-dev/vlie/blob/main/editors/vim/README.md)
for the settings, commands, trust and the ALE alternative.
