# Vlie for Sublime Text

Install the LSP package using Package Control. Copy this directory into
`Packages/LSP-vlie` and make sure Sublime can run `vlie` on PATH.
Restart Sublime and open a Java file or a file with Kotlin syntax
selected. LSP provides diagnostics, completion, definition and hover.
Customize the command in `Packages/User/LSP-vlie.sublime-settings` if
needed. After running `vlie sync`, use `Vlie: Restart Language Server`
from the command palette.

## Semantic highlighting

Set `"semantic_highlighting": true` in the LSP package's settings, and
use a color scheme that styles `meta.semantic-token`, as LSP's
documentation describes. The package's `semantic_tokens` setting maps
`label` and the modifiers `smartCast`, `mutable`, `extension`,
`nullable` and `platformType` to standard scopes. Override a key, such
as `"variable.mutable"`, in `Packages/User/LSP-vlie.sublime-settings`,
or add a color scheme rule for `meta.semantic-token.variable.mutable`. A
token takes the scope of one modifier.
