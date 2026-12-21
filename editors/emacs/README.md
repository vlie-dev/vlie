# Vlie for Emacs

Put `vlie` on Emacs's `exec-path` and load the client in your init file.

```elisp
(add-to-list 'load-path "/path/to/vlie/editors/emacs")
(require 'vlie)
```

Open a Java or Kotlin buffer, including tree-sitter modes. Start one client
with `M-x eglot` or `M-x lsp`. For lsp-mode, select `vlie` in
`lsp-enabled-clients` if several servers are installed.
`M-x vlie-sync` runs `vlie sync` at the project root and restarts the
active client on success. Failures appear in `*vlie-sync*`.
Use `M-x vlie-restart` to restart the client directly.
