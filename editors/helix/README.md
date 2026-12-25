# Vlie for Helix

Place `vlie` on PATH and merge [languages.toml](languages.toml) into
`~/.config/helix/languages.toml` or the project's
`.helix/languages.toml`. Check discovery with `hx --health java`. Reopen
a Java or Kotlin file to use diagnostics, completion, `gd` for
definition and Space-k for hover. Java `:format` uses `clang-format` on
PATH. Vlie supplies on-type indentation only. Run `vlie sync` at the
project root and `:lsp-restart` after build changes.

Helix requests no semantic tokens, so Java and Kotlin are highlighted by
its Tree-sitter grammars alone, and no setting of Vlie's or Helix's adds
the server's classes.
