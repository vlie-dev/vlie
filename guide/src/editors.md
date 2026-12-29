# Editors

Vlie serves editors over the Language Server Protocol (`vlie lsp`). Each
editor has its own setup page:

| Editor                                  | Packaging                                                               |
| --------------------------------------- | ----------------------------------------------------------------------- |
| [Visual Studio Code](editors/vscode.md) | Platform-specific VSIX bundling `vlie` and `vlied`                      |
| [Neovim](editors/neovim.md)             | Built-in LSP plugin (Neovim 0.11+), trust/sync commands, `:checkhealth` |
| [Vim](editors/vim.md)                   | `coc-vlie` for coc.nvim (downloads matching pair) and ALE linters       |
| [Emacs](editors/emacs.md)               | Source integration using a local `vlie` binary                          |
| [Helix](editors/helix.md)               | Source integration using a local `vlie` binary                          |
| [Sublime Text](editors/sublime.md)      | Source integration using a local `vlie` binary                          |
| [Zed](editors/zed.md)                   | WebAssembly extension starting a configured or matching release `vlie`  |

## Server selection

VS Code, `coc-vlie`, and Neovim choose a server binary in this order:

1. Explicit server path (for example `vlie.server.path`).
2. Project pins and compatible system installations in trusted
   workspaces (preferring compatible system pairs with a running
   daemon).
3. Matching bundled or downloaded release fallback.

Set `vlie.server.source` (or Neovim's `server.source`) to `auto`,
`system`, or `bundled` to control this selection.

## Sync status and working sets

- Vlie reports failed and incomplete project syncs. VS Code, Neovim, and
  `coc-vlie` offer **Show Log** and **Retry** on failure. In VS Code,
  the language status item shows **Vlie: Sync failed** with affected
  folders until they publish a model or leave the workspace.
- When `.vlie/project.json` names a `working_set`, the language server
  reports diagnostics only for files in those modules and open files.
  Closed files outside the set show no diagnostics, while navigation
  still reaches them.
