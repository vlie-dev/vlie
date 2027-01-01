# Vlie for Sublime Text

The user guide's [setup page](https://vlie.dev/editors/sublime) walks
through installing it and opening a project.

Install the LSP package using Package Control. Copy this directory into
`Packages/LSP-vlie` and make sure Sublime can run `vlie` on PATH.
Restart Sublime and open a Java file or a file with Kotlin syntax
selected. LSP provides diagnostics, completion, definition and hover.
Customize the command in `Packages/User/LSP-vlie.sublime-settings` if
needed. After running `vlie sync`, use `Vlie: Restart Language Server`
from the command palette.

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
configure and require you to make this selection. Set an absolute
command in `Packages/User/LSP-vlie.sublime-settings` to select a
particular installation, or put its directory on the GUI editor PATH.
`VLIE_DAEMON_ADDR` selects a remote daemon when set in the editor
process; its initialize response determines compatibility. Check the LSP
log's server information for the reported release version.

## Semantic highlighting

Set `"semantic_highlighting": true` in the LSP package's settings, and
use a color scheme that styles `meta.semantic-token`, as LSP's
documentation describes. The package's `semantic_tokens` setting maps
`label` and the modifiers `smartCast`, `mutable`, `extension`,
`nullable` and `platformType` to standard scopes. Override a key, such
as `"variable.mutable"`, in `Packages/User/LSP-vlie.sublime-settings`,
or add a color scheme rule for `meta.semantic-token.variable.mutable`. A
token takes the scope of one modifier.
