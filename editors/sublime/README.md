# Vlie for Sublime Text

Install the LSP package using Package Control. Copy this directory into
`Packages/LSP-vlie` and make sure Sublime can run `vlie` on PATH.
Restart Sublime and open a Java file or a file with Kotlin syntax
selected. LSP provides diagnostics, completion, definition and hover.
Customize the command in `Packages/User/LSP-vlie.sublime-settings` if
needed. After running `vlie sync`, use `Vlie: Restart Language Server`
from the command palette.
