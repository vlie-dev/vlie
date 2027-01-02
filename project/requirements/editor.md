---
artifact: requirements
topic: editor
revised: 2026-12-31
---

# Editor requirements

## REQ-3681

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-lsp-protocol-tests/tests/it/protocol.rs,
  tests/crates/vlie-lsp-protocol-tests/tests/it/uri_mapper.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server_indexing.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/window.rs,
  tests/crates/vlie-tests/tests/it/daemon/management.rs,
  tests/crates/vlie-tests/tests/it/engine.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/editor_protocol.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/editor_protocol_api.rs,
  tests/crates/vlied-tests/tests/it/main.rs]

The server MUST advertise an integer editor protocol version and the
names of supported custom requests, notifications, commands, settings,
initialization options and URI schemes in
`capabilities.experimental.vlie`. The same contract MUST hold in daemon
and oneshot sessions. `vlie version --json` MUST report the sibling
engine's editor protocol, feature lists, and local daemon state without
starting a daemon. An unavailable or mismatched sibling or a failed
probe MUST report null for both editor fields. A successful probe MUST
include all six feature lists as arrays of nonempty strings and matching
positive integer protocol versions. A remote daemon configuration MUST
be reported without contacting the remote server.

## REQ-6063

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/assets.test.ts,
  editors/vscode/test/package.test.ts,
  editors/vscode/test/integration/documents.test.ts,
  tests/crates/vlie-xtask-tests/tests/it/release.rs]

Every Vlie release and editor plugin MUST identify the same SemVer
version. A pre-release MUST use exactly one of `-pre-alpha`, `-alpha`,
`-beta`, or `-rc`. Stable versions are unsuffixed. Releases MUST reserve
a unique numeric `X.Y.Z` across all stages.

A registry that requires numeric versions receives `X.Y.Z` and the
registry pre-release flag where applicable. The VS Code description,
output log, and version command MUST show the full version.

## REQ-6064

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/assets.test.ts,
  editors/vscode/test/package.test.ts,
  tests/crates/vlie-xtask-tests/tests/it/release_workflow.rs,
  tests/crates/vlie-xtask-tests/tests/it/release.rs]

An editor plugin MUST publish a suffixed version only to a channel that
explicitly marks pre-releases. A registry without a pre-release channel
MUST receive only stable releases.

## REQ-8825

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The plugin for JVM IDEs (through an LSP client library) SHOULD run Vlie
alongside the IDE's native analysis, showing Vlie diagnostics under a
distinct "Vlie" source and ranking Vlie completions below the IDE's own,
without replacing the IDE's own analysis.

## REQ-8826

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [crates/tools/vlie-xtask-editor-checks/src/editor_test/neovim.rs,
  editors/neovim/test/spec/unit.lua,
  editors/neovim/test/spec/client.lua,
  editors/neovim/test/spec/trust.lua,
  editors/neovim/test/spec/completion.lua,
  editors/neovim/test/spec/treesitter.lua,
  editors/neovim/test/spec/workspace.lua]

Neovim users SHOULD be able to enable Vlie with `vim.lsp.enable('vlie')`
on Neovim 0.11 and later, without nvim-lspconfig, rooted at the
outermost Gradle or Maven build, else at a `.vlie.toml` or `.git`
marker, with inlay hints enabled, read-only library documents, `:Vlie`
subcommands for sync, restart, trust, log and info, and
`:checkhealth vlie`.

## REQ-8827

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [crates/tools/vlie-xtask-editor-checks/src/editor_test/emacs.rs,
  editors/emacs/test/vlie-input-test.el]

Emacs users SHOULD be able to run Vlie through both lsp-mode and eglot
for Java and Kotlin buffers, with `M-x vlie-sync` running `vlie sync`
and restarting the server.

## REQ-8828

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [crates/tools/vlie-xtask-editor-checks/src/editor_test/helix.rs]

A documented `languages.toml` snippet SHOULD make Helix start `vlie lsp`
for Java files, with diagnostics, completion, definition, hover, and
`:format` working.

## REQ-8829

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [editors/zed/src/release.rs, editors/zed/src/resolve.rs,
  editors/zed/src/settings.rs, editors/zed/src/lib.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/policy_api.rs]

The Zed extension SHOULD start `vlie lsp` for Java and Kotlin files,
provide Tree-sitter highlighting, format on save, and a sync task, and
be published to the Zed extension registry.

## REQ-8830

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [editors/vim/coc-vlie/test/client.test.ts,
  editors/vim/coc-vlie/test/server.test.ts, editors/vim/test/coc.vim,
  editors/vim/test/ale.vim]

Vim users SHOULD be able to install Vlie with `:CocInstall coc-vlie` and
use it through ALE with a documented configuration.

## REQ-8831

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/sublime/test/test_client.py]

Installing `LSP` and an `LSP-vlie` package in Sublime Text SHOULD start
the server for Java files with diagnostics, completion, definition, and
hover working.

## REQ-8832

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The IDE plugin SHOULD run Vlie alongside the IDE's native Java analysis,
showing Vlie diagnostics as problem markers tagged "Vlie" and ranking
Vlie completions below the IDE's own.

## REQ-9965

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/policy_api.rs,
  editors/vscode/test/manifest.test.ts,
  editors/vscode/test/assets.test.ts,
  tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks_api.rs]

Each editor plugin MUST carry the exact SemVer version of the `vlie`
server release it ships, so plugin `0.4.2` installs and targets server
`0.4.2`.

Users rely on a single version number to know which server release a
plugin runs; keeping every plugin versioned in lockstep with the server
prevents version drift between plugins and server binaries.

## REQ-9967

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/assets.test.ts,
  editors/vscode/test/package.test.ts,
  tests/crates/vlie-xtask-tests/tests/it/release_archives.rs,
  editors/vim/coc-vlie/test/server.test.ts,
  editors/neovim/test/spec/unit.lua]

Pushing a release tag `v<version>` MUST trigger CI to build the `vlie`
and `vlied` binaries for every supported platform, package the pair
together, and publish each platform release archive together with its
SHA-256 checksum as an asset of the GitHub release for that tag.

Editor plugins download the server binaries from those GitHub release
assets and verify their checksums before execution wherever the editor's
extension API exposes the archive, so omitting any supported platform or
checksum breaks installation on that platform.

## REQ-9968

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [editors/vscode/test/version.test.ts,
  editors/vscode/test/server.test.ts,
  editors/vscode/test/activation.test.ts,
  editors/vim/coc-vlie/test/client.test.ts,
  editors/vim/coc-vlie/test/protocol.test.ts,
  editors/vim/coc-vlie/test/server.test.ts,
  editors/vim/coc-vlie/test/lookup.test.ts,
  editors/vscode/test/lookup.test.ts, editors/neovim/test/spec/unit.lua,
  editors/neovim/test/spec/client.lua]

An editor plugin MUST declare an inclusive `minProtocol` through
`maxProtocol` range of supported Vlie client protocol versions. A server
is compatible when its declared protocol lies within that range. The
plugin MUST enable only the custom features the server advertises and
MUST treat an absent or out-of-range protocol as incompatible. A remote
server's `initialize` result is authoritative. An incompatible system
candidate MUST be skipped with a notice and the matching bundled or
downloaded pair used where allowed by the source setting.

An editor plugin MUST prefer an explicit configured path, then trusted
project pins and compatible system pairs, then the matching release.
System discovery MUST prefer an already-running compatible daemon and
MUST be disabled for untrusted workspaces. Users MUST be able to select
`auto`, `system`, or `bundled` and see the running version, source, and
daemon.

## REQ-9970

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/zed/src/release.rs, editors/zed/src/resolve.rs,
  editors/vscode/test/assets.test.ts]

An editor plugin that does not bundle the `vlie` binary MUST download
the release asset tagged `v<version>` matching its own version, and MUST
NOT download the latest release in its place.

Downloading the latest release could run a server of a different version
whenever a newer or parallel release exists; looking up the release by
its exact `v<version>` tag keeps the plugin and server versions aligned.

## REQ-9973

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

By the first `vlie` release after a Java or Kotlin release makes a
syntax final, every grammar in `vlie-grammars` MUST read that syntax the
way the language defines it: with no error, and in a TextMate grammar
with each keyword and name in the scope the same token gets elsewhere.

A user who writes `import module java.base;` on Java 25 sees it colored
as a package name, or a Tree-sitter `ERROR` node, until the grammar
catches up, and the editor is the first place the user meets a new
language version. The owner asked on 2026-11-27 that the grammars work
with the latest Java and Kotlin.

## REQ-9974

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Every grammar in `vlie-grammars` MUST read each Java and Kotlin file
that `javac` or `kotlinc` accepts in the projects `vlie`'s corpus check
runs on, with no Tree-sitter `ERROR` or `MISSING` node and no TextMate
rule still open at the end of the file.

A small hand-written corpus shows that a grammar reads the syntax its
author thought of, while real projects hold the combinations nobody
wrote down, and one rule left open colors the rest of a file wrongly.

## REQ-9975

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Each Tree-sitter grammar that `vlie-grammars` pins MUST load in the
oldest Zed, Neovim and Emacs release that a Vlie plugin of the same
version supports.

An editor refuses a parser built for a newer Tree-sitter application
binary interface (ABI) than its own, so a pin that builds in
`vlie-grammars`'s CI can still leave a user with no highlighting at all.

## REQ-9976

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an upstream grammar that `vlie-grammars` pins or derives from gains
a commit or a tag after the recorded one, `vlie-grammars` MUST report it
to its maintainers within seven days, without moving the pin itself.

A pinned grammar that nobody watches falls behind each language release
unnoticed, and a pin that moves itself can rename a node every plugin's
queries rely on.

## REQ-9977

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A `vlie-grammars` tag `v<version>` MUST point at a commit whose contents
declare that same version.

A plugin copies the tag of its own version, so a tag placed on a commit
prepared for another version ships that version's grammars under this
one's number.

## REQ-9978

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Before the server indexes, every editor MUST highlight a Javadoc or KDoc
block tag such as `@param name`, an inline tag such as `{@link List}` or
`[List]`, and the Markdown of a `///` comment apart from the comment's
plain text.

A documentation comment shown as one gray block hides the parameter a
`@param` names and the link a reader would follow, and the server's
semantic tokens don't reach inside comments.

## REQ-9979

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a `// language=<id>` comment precedes a Java text block or a Kotlin
string, an editor that can highlight one language inside another MUST
highlight the string's content as that language, for at least SQL, JSON,
XML, HTML and regular expressions.

Queries, JSON and markup written in strings are where a typo hides
longest, and the `// language=` comment is the marker Java and Kotlin
code already carries for it.

## REQ-9980

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Every Vlie plugin MUST open in each language exactly the file extensions
and file names that `vlie-grammars` lists once for it, such as `.kts`
and `build.gradle.kts` for Kotlin.

Four plugins that each list their own extensions drift, and a
`settings.gradle.kts` that opens as Kotlin in one editor and as plain
text in another is the result.

## REQ-9981

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/edit_on_type.rs]

When the user types a newline inside a `/** */` comment,
`textDocument/onTypeFormatting` MUST start the new line with the
comment's `*` prefix, aligned under the `*` on the line above.

Editor clients send `textDocument/onTypeFormatting` after a newline (in
Visual Studio Code once the plugin enables `editor.formatOnType`), so
continuing the comment on the server gives every editor uniform behavior
rather than duplicating editor-specific rules.

## REQ-9982

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Double-clicking a Java or Kotlin identifier, or moving the cursor by
word over one, MUST select or cross exactly the identifier as the
language defines it, including a Java `$` and a Kotlin name in
backticks, in every editor.

An editor's default word stops at `$`, so double-clicking `Outer$Inner`
or a `` `weird name` `` selects half a name.

## REQ-9983

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Every Vlie editor plugin MUST open a `.star` rule file, such as one
under `.vlie/rules`, as Starlark, with syntax highlighting, comment
toggling, and bracket closing, without requiring any other extension to
be installed.

Because the server reports diagnostics on `.star` files and editors such
as Visual Studio Code have no built-in Starlark language support,
bundling Starlark editing support prevents users from editing rule files
as plain text while the server underlines diagnostics.

## REQ-9984

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A `// region <name>` comment and the next `// endregion` comment at the
same brace depth MUST bound a folding range of kind `region` in
`textDocument/foldingRange`, for Java and Kotlin alike.

Projects use `// region` and `// endregion` markers to group members.
Vlie returns folding ranges for those regions through LSP so clients
fold them consistently.

## REQ-9986

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/assets.test.ts]

The `grammars/` directory MUST hold the Java and Kotlin TextMate
grammars, the Java and Kotlin Tree-sitter grammars pinned to a recorded
upstream commit, and one editor-neutral editing-rules file, and MUST NOT
hold highlight or indent queries.

Editors consume grammars and editing rules uniformly, whereas editors
such as Zed and Neovim use incompatible query capture names, so a shared
query would break at least one editor. Keeping grammars in this
repository lets every editor plugin read them at its own commit without
version drift.

## REQ-9987

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/assets.test.ts]

Each editor plugin MUST live in this repository under
`editors/<editor>/`, documented in this repository's single design
record.

Keeping editor plugins alongside the server allows a plugin change and
its corresponding server contract change to land in a single pull
request and lets automated checks validate references between the plugin
documentation and the server contract.

## REQ-9988

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [crates/tools/vlie-xtask-verify/src/verify/scope.rs,
  tests/crates/vlie-xtask-tests/tests/it/editor_workflows.rs,
  editors/vscode/test/assets.test.ts,
  editors/vscode/test/manifest.test.ts]

A pull request MUST run an editor plugin's checks or the grammars'
checks only when the change modifies that component, or a specification,
grammar, tool pin, workflow, or shared file that component relies on.
The checks of an editor include its installed-client end-to-end jobs. A
change to `crates/app/vlie-lsp/`, or to a file under `editors/` that no
single editor owns, MUST run the checks of every editor.

Scoping checks by affected path prevents unrelated changes from paying
the build and verification cost of every editor's toolchain. The
language server is the contract that all clients share, so a change to
it is checked in all of them.
