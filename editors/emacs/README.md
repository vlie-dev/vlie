# Vlie for Emacs

The user guide's [setup page](https://vlie.dev/editors/emacs) walks
through installing it and opening a project.

Put `vlie` on Emacs's `exec-path` and load the client in your init file.

```elisp
(add-to-list 'load-path "/path/to/vlie/editors/emacs")
(require 'vlie)
```

Open a Java or Kotlin buffer, including tree-sitter modes. Start one
client with `M-x eglot` or `M-x lsp`. For lsp-mode, select `vlie` in
`lsp-enabled-clients` if several servers are installed. `M-x vlie-sync`
runs `vlie sync` at the project root and restarts the active client on
success. Failures appear in `*vlie-sync*`. Use `M-x vlie-restart` to
restart the client directly.

## Choosing an installation

Prefer a user-configured absolute path. In a trusted workspace, honor a
project's mise or aqua pin (`mise which vlie` or `aqua which vlie`),
then look on PATH and in the package manager's installation directory.
Check `vlie version --json` for the supported editor protocol and daemon
state, and choose a compatible pair with a running daemon when several
system installations qualify. The current editor protocol is 11. If no
compatible system pair exists, install the archive for the integration's
corresponding release tag. Every installation needs the sibling `vlied`.

For an untrusted workspace, use an explicitly configured user-owned pair
and avoid PATH entries or version-manager settings supplied by the
cloned repository. These editor-native launchers use the command you
configure and require you to make this selection. Set `exec-path` in
your personal init file so the selected installation directory comes
first. Use an absolute server command in your personal Eglot or lsp-mode
configuration for a particular workspace. `VLIE_DAEMON_ADDR` selects a
remote daemon when set in the editor process; its initialize response
determines compatibility. Check the LSP log's server information for the
reported release version.

## Semantic highlighting

With lsp-mode, set `lsp-semantic-tokens-enable` to `t`. Eglot shows
semantic tokens from version 1.20, with `eglot-semantic-tokens-mode`,
and earlier versions have none.

The client registers what Vlie adds to LSP 3.17 with both. Customize or
theme these faces to change the colors, which inherit standard faces:
`vlie-label-face`, `vlie-smart-cast-face`, `vlie-mutable-face`,
`vlie-extension-face`, `vlie-nullable-face` and
`vlie-platform-type-face`. With Eglot, the faces are
`eglot-semantic-label`, `eglot-semantic-smartCast` and so on, one for
each name.
