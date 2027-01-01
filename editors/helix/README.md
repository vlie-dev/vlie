# Vlie for Helix

The user guide's [setup page](https://vlie.dev/editors/helix) walks
through installing it and opening a project.

Place `vlie` on PATH and merge [languages.toml](languages.toml) into
`~/.config/helix/languages.toml` or the project's
`.helix/languages.toml`. Check discovery with `hx --health java`. Reopen
a Java or Kotlin file to use diagnostics, completion, `gd` for
definition and Space-k for hover. Java `:format` uses `clang-format` on
PATH. Vlie supplies on-type indentation only. Run `vlie sync` at the
project root and `:lsp-restart` after build changes.

## Choosing an installation

Prefer a user-configured absolute path. In a trusted workspace, honor a
project's mise or aqua pin (`mise which vlie` or `aqua which vlie`),
then look on PATH and in the package manager's installation directory.
Check `vlie version --json` for the supported editor protocol and daemon
state, and choose a compatible pair with a running daemon when several
system installations qualify. The current editor protocol is 14. If no
compatible system pair exists, install the archive for the integration's
corresponding release tag. Every installation needs the sibling `vlied`.

For an untrusted workspace, use an explicitly configured user-owned pair
and avoid PATH entries or version-manager settings supplied by the
cloned repository. These editor-native launchers use the command you
configure and require you to make this selection. Use an absolute
`command` in the user-level `languages.toml` to select an installation
explicitly. `hx --health java` reports discovery. `VLIE_DAEMON_ADDR`
selects a remote daemon when set in the editor process; its initialize
response determines compatibility. Check the LSP log's server
information for the reported release version.

Helix requests no semantic tokens, so Java and Kotlin are highlighted by
its Tree-sitter grammars alone, and no setting of Vlie's or Helix's adds
the server's classes.
