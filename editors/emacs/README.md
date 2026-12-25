# Vlie for Emacs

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
