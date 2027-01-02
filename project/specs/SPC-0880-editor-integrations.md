---
id: SPC-0880
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-6951,
    REQ-9965,
    REQ-9968,
    REQ-9986,
    REQ-9987,
    REQ-9988,
    REQ-9972,
    REQ-9967,
    REQ-3681,
    REQ-6063,
    REQ-6064,
    REQ-9970,
    REQ-8825,
    REQ-8826,
    REQ-8827,
    REQ-8828,
    REQ-8831,
    REQ-8832,
    REQ-0756,
    REQ-9953,
    REQ-0907,
    REQ-0908,
    REQ-0910,
    REQ-0961,
    REQ-0797,
  ]
---

# Editor integrations: server–client contract

## Status

| Field                | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Partially implemented** — the `vlie lsp` client contract, shared `grammars/` assets, Visual Studio Code extension (`editors/vscode/`, `SPC-0882`), Vim integration (`editors/vim/`, `SPC-0886`), Zed extension (`editors/zed/`, `SPC-0888`), and thin clients are implemented.                                                                                                                                                                               |
| Owning modules       | `crates/app/vlie-lsp/src/` (`server.rs`, `document.rs`, `workspace.rs`, `workspace/settings.rs`, `workspace/file_ops.rs`, `commands.rs`, `debug.rs`, `protocol.rs`, `library.rs`, `window.rs`, `formatting.rs`, `priority.rs`, `lifecycle.rs`), `crates/app/vlied/src/command.rs`, `grammars/`, `editors/vscode/`, `editors/neovim/`, `editors/zed/`, `.github/workflows/editors.yml`, `.github/workflows/editor-*.yml`, and `.github/workflows/grammars.yml`. |

## Scope

This specification defines the stable contract between `vlie lsp` and
every editor plugin: process launch, environment variables, editor
settings, advertised commands, library URIs, indexing progress, custom
debug requests, shared grammar assets, and monorepo versioning. Editor
plugins live under `editors/<editor>/` and shared grammars under
`grammars/` in this repository (`REQ-9987`). Core LSP protocol behavior
lives in `SPC-0260`–`SPC-0268`, and CLI flags and release archives live
in `SPC-0750`.

## Boundary

- **No analysis in plugins**: Every editor plugin is a thin client of
  `vlie lsp` that launches the binary, forwards editor settings, and
  maps server commands onto editor UI. Plugins rely strictly on this
  specification; uncontracted server internals (such as exact
  availability-level timings) may change in minor releases.
- **Server-owned language features**: Every editor feature expressible
  over LSP is served by `vlie lsp`: semantic tokens, folding, selection
  ranges, symbols, navigation, completion, hover, signature help, inlay
  hints, code lenses, code actions, rename, document formatting
  (`textDocument/formatting`), single- and multi-range formatting
  (`textDocument/rangeFormatting`, `textDocument/rangesFormatting`),
  format-on-save (`textDocument/willSaveWaitUntil` gated by
  `vlie.formatOnSave`), and on-type indentation via
  `textDocument/onTypeFormatting` for `\n` and `}` with support for
  explicit `;` requests (`REQ-9860`, `REQ-9972`,
  `crates/app/vlie-lsp/src/formatting.rs`).

## Behavior

### Shared grammar and editing assets (`grammars/`)

`grammars/` provides pre-initialization syntax highlighting and
editor-neutral editing rules (`REQ-9986`), checked in CI by
`.github/workflows/grammars.yml` (`REQ-9988`):

| Asset                           | Path in `grammars/`                                                | Contract                                                                                                                                                                                                                                                |
| ------------------------------- | ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Java & Kotlin TextMate grammars | `textmate/java.tmLanguage.json`, `textmate/kotlin.tmLanguage.json` | Scopes named `source.java.vlie` and `source.kotlin.vlie` to avoid colliding with built-in editor grammars.                                                                                                                                              |
| Tree-sitter grammar pins        | `tree-sitter/pins.toml`                                            | `[grammars.java]` (`grammar-orchard/tree-sitter-java-orchard`, Java 25 fork) and `[grammars.kotlin]` (`fwcd/tree-sitter-kotlin`) pinned by full commit SHA and license file; plugins maintain their own highlight/indent queries.                       |
| Editor-neutral editing rules    | `editing-rules.json`                                               | Validated against `schema/editing-rules.schema.json`. Defines `comments`, `brackets`, `autoClosingPairs`, `surroundingPairs`, and `indentTriggers` (`["\n", "}"]`) under `languages.java` and `languages.kotlin`, with no regexes or indentation rules. |
| Third-party notices             | `third-party/`                                                     | License notices that any plugin copying a grammar must ship.                                                                                                                                                                                            |

**TextMate derivation and provenance**: `textmate/java.tmLanguage.json`
(derived from `atom/language-java`, MIT) and
`textmate/kotlin.tmLanguage.json` (derived from
`nishtahir/language-kotlin`, Apache-2.0 plus NOTICE) are
deterministically generated by `grammars/scripts/derive-textmate.mjs`
from commits pinned in `grammars/textmate/sources.toml`. Vlie's Java 25
and Kotlin 2.4 additions stay under each upstream file's license, and
generated grammar files are never hand-edited.

**Tree-sitter pins and per-plugin queries**:

- Tree-sitter grammars are manifest pins in `tree-sitter/pins.toml`
  rather than submodules or checked-in copies, avoiding pulling in
  upstream `queries/` and multi-megabyte `src/parser.c` files.
  Tree-sitter provides initial highlighting. The server supplies lexical
  tokens after the first parse and classifies resolved names after
  workspace indexing and classpath loading. A custom grammar is
  justified when an upstream grammar misparses supported Java or Kotlin
  syntax in a way that remains visible after indexing and upstream
  declines a fix.
- `[grammars.java]` pins the GitHub mirror of
  `grammar-orchard/tree-sitter-java-orchard` rather than Codeberg or
  upstream `tree-sitter/tree-sitter-java`, because upstream misparses
  Java 25 module imports (JEP 511) and flexible constructor bodies
  (JEP 513) and declined to merge fixes, and only the GitHub mirror
  commits the generated `src/parser.c` that Zed builds from.
- Highlight and indent queries stay per-plugin rather than shared in
  `grammars/` because Zed and Neovim name highlight and indent captures
  differently, so a shared query file would be wrong in at least one
  editor. Moving a pin requires checking every plugin's queries against
  renamed nodes, and plugins writing Java Tree-sitter queries verify
  node names against the `tree-sitter-java-orchard` fork rather than
  assuming upstream `nvim-treesitter` or Zed queries match unchanged.

**Grammar CI checks (`.github/workflows/grammars.yml`)**:

1. `check:textmate`: valid JSON, exact scope names, Oniguruma regex
   compilation, `#name` include resolution, and no cross-grammar
   includes.
2. `check:derive`: byte-for-byte reproducibility of generated TextMate
   grammars. An upstream download that hits a network error, a 429 or a
   5xx answer is retried with backoff before the check fails.
3. `check:scopes`: scope test assertions under `textmate/tests/`.
4. `check:editing-rules`: draft 2020-12 JSON Schema validation
   forbidding regexes and unknown keys.
5. `check:corpus-compiles`: corpus compilation with `javac --release 25`
   and `kotlinc -language-version 2.4`.
6. `check:corpus`: every begin rule closes and no `invalid` scope
   appears on the corpus.
7. `check:tree-sitter`: upstream `tree-sitter generate` and
   `tree-sitter test`, and zero `ERROR` or `MISSING` nodes on the corpus
   except `known_failures` (every listed `known_failures` entry must
   still fail so fixing one removes its entry).

### Launching `vlie lsp`

A plugin spawns `vlie lsp` over stdio (JSON-RPC on stdin/stdout; the log
on stderr, except warnings and errors sent typed through
`window/logMessage` while the client is attached). The working directory
is irrelevant because roots arrive in `initialize`.

`vlie` runs the server with the `vlied` in its own directory, in the
user's background daemon unless the caller opts out (`SPC-0755`), so a
locally launched binary, bundled, downloaded or on `PATH`, serves with
its sibling from the same build. A named remote daemon uses negotiated
IPC instead. A lone local `vlie` exits `2` with a broken-installation
error on stderr (`SPC-0750`).

VS Code, coc-vlie and Neovim check for a sibling engine file before
accepting a candidate. On Unix they resolve a client symlink and look
for `vlied` beside the target. On Windows they look for `vlied.exe`
beside the candidate path, including when that path is a symlink. The
client uses the same lookup and compares the build IDs when it starts
the engine. Zed checks both files in its cached or staged release pair.

**Binary resolution order** (VS Code, coc-vlie and Neovim):

1. User-configured binary path (e.g., `vlie.server.path`).
2. In a trusted workspace, project pins from mise or aqua, resolved by
   `mise which vlie` or `aqua which vlie` in the workspace root.
   Discovery checks the tool's configuration files in the root and its
   ancestors.
3. In a trusted workspace, system installations in the location order
   below, preferring a compatible pair whose `daemon_state` is `local`.
4. The installation for the plugin's exact version (`REQ-9967`,
   `REQ-9970`). VS Code uses the platform VSIX pair. coc-vlie uses its
   cache, bundled archive, or exact-tag download. Neovim uses its cache
   or exact-tag download and checks the published archive checksum.

| Platform | System search locations in order                                                                                              |
| -------- | ----------------------------------------------------------------------------------------------------------------------------- |
| macOS    | Absolute PATH entries, `/opt/homebrew/bin`, `/usr/local/bin`, mise shims, aqua bin, Mason bin, Cargo bin                      |
| Linux    | Absolute PATH entries, `/home/linuxbrew/.linuxbrew/bin`, mise shims, aqua bin, Mason bin, Cargo bin                           |
| Windows  | Absolute PATH entries, Scoop `apps/vlie/current`, winget `Microsoft/WinGet/Links`, mise shims, aqua bin, Mason bin, Cargo bin |

Mise and aqua global resolution invokes the tool in the user home
directory to resolve the actual executable behind its shim when
available. Home-relative directories respect `SCOOP`, `LOCALAPPDATA`,
`XDG_DATA_HOME`, `MISE_DATA_DIR`, `AQUA_ROOT_DIR` and `CARGO_HOME` when
set. The default data directory is `~/.local/share`, with `mise/shims`,
`aquaproj-aqua/bin` and `nvim/mason/bin` beneath it; Cargo defaults to
`~/.cargo/bin`. Neovim uses its own data directory for Mason.

`vlie.server.source` (`auto`, `system`, `bundled`) selects the full
order, steps 1–3, or steps 1 and 4 respectively. Neovim exposes
`server.source` in plugin setup or `settings.vlie.server.source`. VS
Code uses its workspace trust decision; coc-vlie requires every root in
the user-only `vlie.server.trustedRoots` setting, accepting absolute
string entries and comparing canonical paths; Neovim reads the explicit
`trusted` setup value or the per-user trust list through a cached
compatible release pair. System and project discovery are disabled in
untrusted roots.

Candidates are inspected with `vlie version --json` and require the
sibling engine. The client range is protocol 2 through 15 inclusive.
Missing, malformed or unsupported protocols are skipped, with an
incompatibility notice identifying the candidate. A compatible different
release is accepted. `vlie.daemon.address` (Neovim `daemon.address`),
`VLIE_DAEMON_ADDRESS`, or `VLIE_DAEMON_ADDR` selects a remote daemon, in
that order of precedence (falling back to `[daemon] address` in user
configuration when all are unset), in which case local protocol checks
are bypassed and the initialize response determines compatibility. A
non-empty editor setting overrides both `VLIE_DAEMON_ADDRESS` and
`VLIE_DAEMON_ADDR` in the spawned server environment, whereas an empty
or blank editor setting leaves the inherited environment in charge. A
remote daemon reported by the version inspection, including one selected
by user configuration, also bypasses the local protocol check. The
client's status or info command displays the running server's version,
source and daemon.

Zed uses a configured path or the matching release pair (`SPC-0888`).
Its extension interface lacks workspace trust and initialize-response
access, and supports hosts predating native worktree trust. The
`lsp.vlie.settings.vlie.server.source` setting selects matching-release
resolution (`auto` or `bundled`) or requires an explicit path
(`system`). Emacs, Helix and Sublime use their editor's own binary
lookup; their guides describe selecting a trusted compatible pair
manually.

The Coc and Neovim downloads run `curl`, which honors the proxy
variables and the system's certificates, and Zed downloads through the
editor.

The Neovim plugin downloads only when `server.download` is enabled. An
explicit absolute server path allows an initial untrusted workspace to
start when there is no cached release.

**Server environment variables**

| Variable                                  | Effect                                                                                                                                                                                                                                                                                                                                                                | Default when unset                                   |
| ----------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| `VLIE_DAEMON_ADDRESS`, `VLIE_DAEMON_ADDR` | Connects the thin client to the configured remote daemon; compatibility is negotiated in `initialize`. `VLIE_DAEMON_ADDRESS` takes precedence over `VLIE_DAEMON_ADDR`, and a non-empty editor `vlie.daemon.address` (Neovim `daemon.address`) overrides both.                                                                                                         | Local daemon selection                               |
| `VLIE_STACK_SIZE`                         | Analysis thread stack size in MiB (`64`–`4096`; invalid values warn on stderr and fall back to default, `REQ-9954`). Remains a startup environment variable rather than an LSP setting or `initializationOptions` key because analysis threads are spawned before `initialize`, so no LSP option can size them without restarting threads mid-session.                | `256` MiB                                            |
| `VLIE_JOBS`                               | Default session job limit (`0` auto-detects). In standalone mode it sets the scheduler size, capped at machine parallelism. Daemon sessions share the machine-sized scheduler and its background budget (SPC-0260, SPC-0755).                                                                                                                                         | Machine parallelism (`available_parallelism`)        |
| `JAVA_HOME`                               | JDK supplying `java.*` platform classes.                                                                                                                                                                                                                                                                                                                              | Platform JDK auto-detection                          |
| `KOTLIN_STDLIB`, `KOTLIN_HOME`            | Kotlin standard library JAR path or installation directory.                                                                                                                                                                                                                                                                                                           | Project's own dependency on `kotlin-stdlib`          |
| `VLIE_LOG`                                | `tracing` `EnvFilter` directive (e.g., `vlie_lsp=debug`); falls back to `RUST_LOG`. Invalid directives warn once and use the default; `--verbose` raises the default to at least `info` and retains target directives.                                                                                                                                                | `warn`                                               |
| `VLIE_PHASES`                             | When set, enables phase-span timing reported in `vlie/metrics` as `phaseTimesMs`.                                                                                                                                                                                                                                                                                     | Disabled (`phaseTimesMs: null`)                      |
| `XDG_CACHE_HOME`                          | Base cache directory for workspace indexes, stub caches, and extracted library files (`vlie/library`).                                                                                                                                                                                                                                                                | `$HOME/.cache`, then system temp dir                 |
| `XDG_CONFIG_HOME`                         | Absolute base configuration directory for user daemon settings and project defaults (`SPC-0770`), and workspace trust list (`$XDG_CONFIG_HOME/vlie/trust.toml`, `SPC-0160`). Empty and relative roots count as unset. The trust list is ignored if it resolves inside the workspace; no workspace is trusted from the list when unset and no home directory is known. | `$HOME/.config` (`%USERPROFILE%\.config` on Windows) |

`initialize` reads two `initializationOptions` keys:

- `telemetry` (boolean, default `false`): initial telemetry toggle.
- `trusted` (optional boolean, `REQ-0756`): when `true`, the server
  treats workspace folders as trusted for build sync and workspace
  extension loading; when `false`, the server refuses sync and workspace
  extension loading; when omitted (for example in editors without a
  built-in workspace-trust API), each folder falls back to the per-user
  trust list (`trust.toml`). The server reloads extension inputs when
  the per-user trust decision changes (REQ-0792, SPC-0330).

### Editor settings and live `.vlie.toml` reload

The server reads ten settings under the `vlie` section from
`workspace/configuration` (per folder, first folder setting a key wins)
or `workspace/didChangeConfiguration`, defined in one canonical table
(`crates/app/vlie-lsp-protocol/src/settings.rs::SETTINGS`):

| Setting                           | Type                     | Default | Effect                                                                                                                                                                                     |
| --------------------------------- | ------------------------ | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `vlie.telemetry`                  | boolean                  | `false` | Enables telemetry notifications (`TelemetryEvent`, counts/durations/version only).                                                                                                         |
| `vlie.sync`                       | `"ask"` or `"automatic"` | `"ask"` | In a trusted folder, `"ask"` prompts and `"automatic"` syncs at once, on a build-file edit and when a never-synced folder opens or is added (`REQ-9953`). An untrusted folder never syncs. |
| `vlie.inlayHints.types`           | boolean                  | `true`  | Shows inferred-type inlay hints.                                                                                                                                                           |
| `vlie.inlayHints.parameterNames`  | boolean                  | `true`  | Shows parameter-name inlay hints for literal/null arguments.                                                                                                                               |
| `vlie.inlayHints.lambdaReceivers` | boolean                  | `true`  | Shows what `this` is in Kotlin lambdas with a receiver.                                                                                                                                    |
| `vlie.inlayHints.lambdaReturns`   | boolean                  | `true`  | Shows the label of a multi-line Kotlin lambda before its result.                                                                                                                           |
| `vlie.formatOnSave`               | boolean                  | `false` | Formats documents automatically before saving via `textDocument/willSaveWaitUntil`.                                                                                                        |
| `vlie.captureBuildDiagnostics`    | boolean                  | `true`  | Whether a project sync captures the diagnostics the build's javac reports; `false` syncs the model with no capture (`REQ-6951`).                                                           |
| `vlie.syncEnvironmentFile`        | string                   | `""`    | A file of `NAME=value` lines that a project sync adds to the editor's environment (`REQ-1145`).                                                                                            |
| `vlie.syncLoginShell`             | boolean                  | `false` | Whether a project sync adds the environment of the user's login shell (`REQ-1145`).                                                                                                        |

Wrong-typed values are ignored in favor of defaults.
`vlie lsp --settings-schema` emits draft 2020-12 JSON Schema for this
exact table (`REQ-9951`, `REQ-9952`).

The server checks the folder's trust in a disk-only watcher job and uses
the current `vlie.sync` setting when its result is delivered (SPC-0264).
A build-file change in an untrusted folder sends no prompt and starts no
sync under either setting: the server logs
`project sync of <root> refused: <refusal>` through `window/logMessage`
at `Error`, with the refusal text of `SPC-0160`, and goes on answering
from the last synced model (`REQ-0756`, `REQ-0757`). In a trusted folder
with `vlie.sync` set to `"ask"`, a build-file change sends
`window/showMessageRequest` with message
`<file name> changed. Sync the project model?` and action items `Sync`
and `Not now` (`crates/app/vlie-lsp-session/src/window/build_sync.rs`),
and the server syncs when the client replies with `Sync` (`REQ-9824`).
Duplicate reports of one observed change share the same prompt; a
deletion and recreation with identical bytes are distinct changes.

A workspace folder that holds a Maven, Gradle, or Bazel descriptor and
no `.vlie/project.json`, whether present at `initialized` or added
later, is offered its first sync once per session (`REQ-9953`,
`SPC-0264`). A trusted folder with `vlie.sync` set to `"automatic"`
syncs at once. Every other such folder, an untrusted one included, gets
`window/showMessageRequest` with message
`<folder path> has not been synced; its dependencies are unknown.` and
action items `Sync` and `Not now`; a reply of `Sync` behaves as
`vlie.sync` does for that folder, so an untrusted folder is refused.
Plugins need no code of their own beyond answering
`window/showMessageRequest`.

Changes to `.vlie.toml` (inside workspace folders or an active ancestor
directory when the client supports relative watcher patterns) reload
live without restarting the server (`SPC-0770`). Clients without dynamic
file-watcher support invoke `vlie.restart`.

### Advertised commands (`workspace/executeCommand`)

`executeCommandProvider` advertises eight commands
(`crates/app/vlie-lsp/src/commands.rs`):

| Command                    | Arguments                         | Server behavior                                                                                                             | Client handling                                                                             |
| -------------------------- | --------------------------------- | --------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| `vlie.sync`                | optional document URI             | Refuses untrusted folders without running a build (`REQ-0756`); syncs trusted folders and re-indexes on completion.         | Forward `initializationOptions.trusted`; optional client-side trust gate before forwarding. |
| `vlie.restart`             | none                              | Re-indexes the workspace from disk, preserving open overlays (does not restart the OS process).                             | None (plugins provide a separate process-restart command).                                  |
| `vlie.showReferences`      | document URI, position, locations | Returns `arguments[2]` (locations array) unchanged if invoked on the server.                                                | **Required**: open the editor's references UI locally without calling the server.           |
| `vlie.openBuildFile`       | optional document URI             | Opens the folder's Gradle, Maven, or Bazel build descriptor via `window/showDocument` or returns its location (`SPC-0268`). | None.                                                                                       |
| `vlie.explainActionKind`   | code action kind string           | Sends an info `window/showMessage` describing the code action kind.                                                         | None.                                                                                       |
| `vlie.applyCodeAction`     | resolve data payload              | Resolves the action's edit on the current text and sends `workspace/applyEdit`.                                             | None.                                                                                       |
| `vlie.refactorWithOptions` | resolve data payload              | Asks for a refactoring's options, computes its edit and sends `workspace/applyEdit` (`SPC-0370`).                           | Answer `vlie/inputRequest` and declare `experimental.vlieInputRequest`.                     |
| `vlie.completion.accepted` | symbol id                         | Records the accepted completion's symbol in the session recency list (`SPC-0300`); writes no database input.                | Run through `workspace/executeCommand` as a completion item's `command`.                    |

### Refactoring input

A refactoring asks for free text with `vlie/inputRequest` (`SPC-0370`),
which a client declares it answers with
`capabilities.experimental.vlieInputRequest: true`. The reply is the
entered string, or `null` for a dismissed input.

| Client       | Declares the capability and asks with                                   |
| ------------ | ----------------------------------------------------------------------- |
| VS Code      | an input box that stays open when it loses focus                        |
| coc.nvim     | `window.requestInput`; an empty answer dismisses the refactoring        |
| Neovim       | `vim.fn.input`                                                          |
| Emacs        | `read-string`, in Eglot through a server class of its own, and lsp-mode |
| Sublime Text | an input panel (`experimental_capabilities` in the package settings)    |

Zed's extension API and Helix's configuration can't answer a custom
request, so they declare nothing: the server withholds any action whose
provider requires the input prompt (such as Java change signature) and
uses each option's default for other actions.

### Library documents, progress, and protocol extensions

- **References**: VS Code's language client sends
  `textDocument/references` without a partial-result token. Its editor
  reference provider returns the promise of the complete location list.
  Clients supplying a token receive streamed file batches (`SPC-0290`).
- **Library documents (`crates/app/vlie-lsp/src/library.rs`)**: Clients
  declaring `workspace.textDocumentContent` receive
  `vlie-lib:///<archive>/<path>` URIs (the server also accepts
  `vlie-lib:/<archive>/<path>` as the same document) and fetch read-only
  source/stub text via `workspace/textDocumentContent`. Other clients
  receive `file:` URIs pointing to read-only files extracted atomically
  under `<cache>/vlie/library`.
- **Indexing progress
  (`crates/app/vlie-lsp-workspace-indexing/src/lib.rs`)**: Indexing uses
  work-done progress titled `Indexing`, emits `Indexing: N/M files` (and
  step suffixes `loading the classpath` / `reading the index store`),
  and ends with `Indexed M files`, `Superseded`, or `Cancelled`. A
  session with no workspace root indexes too and ends with
  `Indexed 0 files`.
- **Sync status**: The server advertises `["vlie/syncStatus"]` under
  `capabilities.experimental.vlie.notifications`. After the latest sync
  for each open folder ends, it sends `vlie/syncStatus` with
  `{ folderUri, status }`, where `folderUri` is the folder's absolute
  file URI and `status` is `succeeded`, `incomplete`, `failed`, or
  `cancelled`. Clients can display the result independently of work-done
  progress. The VS Code item shows **Vlie: Sync failed** with the
  affected paths while any open folder has a failure. A successful or
  incomplete sync clears that folder's failure, cancellation preserves
  it, and indexing changes leave it visible. Removing a workspace folder
  clears its failure from the item. The failure notices and retry
  behavior are defined in `SPC-0264`.
- **Custom debug requests (`crates/app/vlie-lsp/src/debug.rs`)**: The
  server lists `vlie/syntaxTree`, `vlie/itemTree`, and `vlie/metrics`
  among the requests under `capabilities.experimental.vlie.requests`
  (`REQ-9957`, `REQ-9958`). `vlie/syntaxTree` and `vlie/itemTree` take
  `{ textDocument }` and return indented text or `null` for unknown
  documents. `vlie/itemTree` also returns `null` before `FullyParsed`.
  `vlie/metrics` returns
  `{ availability, files, openDocuments, semanticTokenDocuments, libraryDocuments, workCounts, phaseTimesMs }`.
- **Logging**: Logs go to stderr in human-readable format by default, or
  as line-delimited JSON with `--log-format json`, filtered by
  `VLIE_LOG` / `RUST_LOG` / `warn`, and kept events are mirrored as
  `$/logTrace` when the client sets trace to `messages` or `verbose`.
  Every warning and error event, and every notice shown through
  `window/showMessage`, goes to an attached client as a
  `window/logMessage` at its own severity and is left out of stderr and
  `$/logTrace`, so the client shows it once (`REQ-0932`); stderr carries
  it when no session is attached or the send fails, and carries panics,
  events below warning, and the transport's own events always. Plugins
  should display stderr in an output channel to surface startup
  failures.

### Thin clients

The integrations delegate analysis to the server. VS Code, coc-vlie and
Neovim resolve a pair as described above; Zed uses an explicitly
configured path or its matching release. Emacs, Helix and Sublime rely
on their editor’s native binary lookup.

- Neovim uses the plugin in `editors/neovim/` ("Neovim plugin" below),
  which resolves and checks the binary itself.
- Emacs registers Java and Kotlin modes with Eglot and lsp-mode, and
  answers `vlie/inputRequest` in both. `vlie-sync` restarts the active
  client on success, and `vlie-restart` restarts it directly.
- Helix loads the Java and Kotlin server entries in `languages.toml`.
  Java formatting uses an external `clang-format` command.
- Zed loads the `editors/zed/` WebAssembly extension, which starts
  `vlie lsp` for Java and Kotlin from the configured path or matching
  release pair and forwards `lsp.vlie` settings (`SPC-0888`).
- Vim uses the `coc-vlie` extension for coc.nvim, which resolves the
  pair from an installation, its bundle, or the matching release, or ALE
  linters over `vlie check` and `vlie lsp` (`SPC-0886`). The coc.nvim
  extension opens the Vlie output channel for **Show Log**.
- Sublime Text loads the `LSP-vlie` package through LSP and selects Java
  and Kotlin syntax scopes. The package supplies a restart command in
  the command palette and shares the workspace version.

`mise run ci:clients` runs each part's contract test. Each has its own
`checks` job in `.github/workflows/editor-<name>.yml`, which runs the
test under `editors/<editor>/test/` whenever CI selects these editors,
including selections for the shared installed-client checks below, in
the nightly run and on manual dispatch.

### Neovim plugin

`editors/neovim/` is a plugin for Neovim's built-in LSP client. It needs
Neovim 0.11 or later and no other plugin. `lsp/vlie.lua` gives the
`vim.lsp.Config` of `vlie` for Java and Kotlin, `vim.lsp.enable('vlie')`
starts it, and `after/lsp/vlie.lua` applies it again, so a generic
configuration of the same name doesn't replace the plugin's server
resolution. `require('vlie').setup` takes the client's own options
(`server.path`, `server.source`, `server.env`, `server.download`,
`server.release_url`, `daemon.address`, `trusted`, `inlay_hints`,
`semantic_tokens`, `code_lens` and `treesitter`), which `vim.g.vlie` can
also hold.

- **Root**: the outermost directory with a Gradle settings file, else
  the outermost directory of the unbroken run of `pom.xml` files, then
  of Gradle build files, above the file, else the nearest `.vlie.toml`,
  else the repository root. The search stops at the directory that holds
  `.git` and below the home directory.
- **Binary**: each workspace uses the resolution order and protocol
  checks above. The cached release must also answer exactly the plugin's
  version. Missing servers report the searched locations; incompatible
  candidates are reported once. The initialize result checks the
  protocol again, falling back to the matching release for an
  incompatible local selection.
- **Download**: with `server.download`, a missing server is downloaded
  by the plugin's exact version tag for the Linux C library, macOS or
  Windows target. Each attempt unpacks in a directory of its own, and
  the pair is installed only when the archive matches its line in
  `SHA256SUMS` and the unpacked pair answers the plugin's version. A
  failed attempt leaves the installed pair as it was, and concurrent
  attempts end with one complete pair.
- **Settings**: `settings.vlie` answers `workspace/configuration`. The
  plugin checks it against the server's settings table and its own
  `java.enabled`, `kotlin.enabled`, `server.path`, `server.source`,
  `server.env` and `daemon.address`, warns about each unknown key or
  wrong type, and removes invalid values before anything reads them.
- **Server environment**: `server.env`, with `settings.vlie.server.env`
  over it, is the environment of `vlie lsp` and of every `vlie trust`
  call, so both read one trust list.
- **Trust**: the `trusted` option, else `true` for a root that
  `vlie trust` lists, is sent as `initializationOptions.trusted`
  (`REQ-0756`). Sync is refused in an untrusted root, from `:Vlie sync`
  and from the server's offer. The first accepted sync of a folder shows
  what a sync runs, and `sync` answers `ask` until then. `:Vlie trust`
  confirms, records the root in the trust list and restarts the server.
  An explanation that can't be recorded still holds for the session.
- **Commands**: `:Vlie` with `info` (the default), `sync`, `restart`,
  `trust`, `log`, `settings`, `syntax-tree`, `item-tree` and `metrics`.
  The last three open read-only scratch buffers and are offered when the
  server advertises their requests. A view that a change in the server
  cancels with `ContentModified` is asked for again, up to 20 times. A
  command takes the server of the current buffer's workspace and never
  another one; a buffer without a file takes the only running server.
- **Restart**: each workspace gets a new server, which takes over that
  workspace's buffers and library documents.
- **Health**: `:checkhealth vlie` reports the Neovim version, the
  binary, its source and any install it skipped, the daemon state,
  settings problems, and for each workspace its trust, running server
  version and project model. It loads each installed Tree-sitter parser
  and reports one that fails.
- **Editor features**: the plugin turns inlay hints and code lenses on
  or off as `inlay_hints` and `code_lens` say, drops the semantic token
  provider when `semantic_tokens` is off, links highlight groups for the
  legend entries beyond LSP 3.17 to standard groups (see
  [Semantic token mappings](#semantic-token-mappings)), answers message
  requests (**Show Log** opens the LSP log), opens `vlie.showReferences`
  in the quickfix list, and formats on save through `willSaveWaitUntil`
  when `formatOnSave` is on. `require('vlie').statusline()` gives the
  indexing, syncing or failed sync state from `$/progress` and
  `vlie/syncStatus`, and `User VlieStatus` fires when it changes.
- **Library documents**: the plugin declares
  `workspace.textDocumentContent`. A `vlie-lib:` buffer belongs to the
  server of the code it was opened from. It is filled from that server,
  is read-only and not modifiable, is attached to it, and is filled
  again when that server sends `workspace/textDocumentContent/refresh`.
- **Completion**: the server's import edits and the
  `vlie.completion.accepted` command apply with Neovim's
  `vim.lsp.completion`, nvim-cmp and blink.cmp.
- **Tree-sitter**: the pinned grammars are the languages `vlie_java` and
  `vlie_kotlin`, with highlight queries and nvim-treesitter indent
  queries of the plugin's own. Once its parser is on the runtime path, a
  Java or Kotlin buffer is highlighted when it opens, and indented by
  those queries when nvim-treesitter is installed. nvim-treesitter can
  install the parsers by those names. `lua/vlie/pins.lua` repeats
  `grammars/tree-sitter/pins.toml`.

`cargo xtask editor-test neovim` runs headless specs (`test/spec/`)
against a built `vlie` for the root, binary resolution and download,
settings, trust, progress, library documents, commands, several
workspaces, health, completion, highlighting, indentation and protocol
compatibility, and checks the version, grammar pins and settings table
against the repository.

### Semantic token mappings

An editor knows the LSP 3.17 token types and modifiers itself. The
legend (`SPC-0320`) adds the `label` type and the modifiers `smartCast`,
`mutable`, `extension`, `nullable` and `platformType`, and every client
that shows semantic tokens declares or maps each of them, with a
fallback a theme styles and a way for the user to override it.
`tests/crates/vlie-ide-tests/tests/it/editor_legend.rs` fails when a
client lacks a legend entry.

| Client             | Where                                                           | Mapping                                                                                                                                                                                                                     | User override                                                      |
| ------------------ | --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| Visual Studio Code | `package.json`: `semanticTokenModifiers`, `semanticTokenScopes` | Each modifier is declared with a description; `label` and `*.<modifier>` fall back to TextMate scopes for Java and Kotlin                                                                                                   | `editor.semanticTokenColorCustomizations`                          |
| Neovim             | `lua/vlie/highlights.lua`                                       | Default links: `label` to `@label`, `smartCast` to `Special`, `mutable` to `@markup.underline`, `extension` to `@function.macro`, `nullable` and `platformType` to `@markup.italic`, as `@lsp.mod.*` and `@lsp.typemod.*.*` | `:highlight` or the color scheme                                   |
| Zed                | `languages/{java,kotlin}/semantic_token_rules.json`             | A rule per token type and modifier with theme styles and fallbacks; `mutable` underlines, `nullable` and `platformType` italicize                                                                                           | `global_lsp_settings.semantic_token_rules`                         |
| Emacs              | `vlie.el`                                                       | `vlie-*-face` faces inheriting standard ones, through lsp-mode's `:semantic-tokens-faces-overrides` and Eglot's `eglot-semantic-*` faces where Eglot has semantic tokens                                                    | The faces                                                          |
| Sublime Text       | `LSP-vlie.sublime-settings`: `semantic_tokens`                  | `label` and `type.modifier` keys to standard scopes; one modifier styles a token                                                                                                                                            | The same keys in `Packages/User`, or `meta.semantic-token.*` rules |
| Vim (coc.nvim)     | `coc-vlie/src/highlights.ts`                                    | Links `CocSemTypeLabel`, and each `CocSemTypeMod<Type><Modifiers>` group as the server first sends it, by the first of `smartCast`, `mutable`, `extension`, `nullable`, `platformType`                                      | `:highlight link`                                                  |
| Helix              | None                                                            | Helix requests no semantic tokens                                                                                                                                                                                           | None                                                               |

ALE shows no semantic tokens. Zed and Vim leave semantic tokens off
until the user sets `semantic_tokens` or `semanticTokens.enable`.

### Versioning and monorepo CI

- Every plugin carries the full SemVer identity of the server release it
  ships (`REQ-9965`), verified against `serverInfo.version` and
  `vlie version`.
- The server exposes the Vlie client protocol under
  `capabilities.experimental.vlie.protocol` (currently 15). Features are
  identified by the advertised `requests`, `serverRequests`,
  `notifications`, `commands`, `settings`, `initializationOptions`, and
  `uriSchemes` lists. `vlie version --json` provides the local sibling's
  protocol, feature lists and daemon state before launch. A remote
  server's `initialize` result determines its protocol (SPC-0750,
  REQ-3681). The requirements define the inclusive client compatibility
  range and feature gating (REQ-9968).
- VS Code, coc-vlie and Neovim use the declared editor protocol for
  compatibility. All three gate their custom command and settings
  forwarding on the feature lists in initialize. VS Code and Neovim also
  gate their debug requests and sync-status notification. Zed's
  extension uses the matching release unless the user configures a path.
  Contract tests reside in
  `editors/vscode/test/{lookup,server,version,activation}.test.ts`,
  `editors/vim/coc-vlie/test/{lookup,server,protocol,client}.test.ts`,
  `editors/neovim/test/spec/unit.lua`,
  `editors/neovim/test/spec/client.lua`, and
  `editors/zed/src/resolve.rs`. The `vlie/inputRequest` handlers are
  tested by `editors/vscode/test/{input,activation}.test.ts`,
  `editors/vim/coc-vlie/test/client.test.ts`,
  `editors/neovim/test/spec/input.lua`,
  `editors/emacs/test/vlie-input-test.el` (Eglot and lsp-mode) and
  `editors/sublime/test/test_client.py`. The Neovim and Emacs tests run
  the clients against `cargo xtask editor-test input-server`, a server
  that only asks `vlie/inputRequest`. The server validates message
  framing and accepts a reply only for the outstanding question ID.
- Pre-releases carry a stage suffix and go only to a pre-release
  channel. VS Code uses a numeric manifest version and a separate
  pre-release flag. npm uses `next` for suffixed versions and `latest`
  for stable versions (`REQ-6063`, `REQ-6064`, `SPC-0886`).
- Release preparation selects a shared version for the server and editor
  manifests and checks any requested channel against that version
  (`SPC-0884`).
- A single tag `v<version>` releases the server and the VS Code package
  matrix together on GitHub, using the grammar assets from that commit.
- **Single-repository layout**: Server, editor plugins, and `grammars/`
  share one repository so contract changes in `SPC-0880` land with
  plugin updates in one pull request, and plugins read `grammars/` at
  the exact commit with no cross-repo tag skew or read token. A plugin
  whose registry installs only a repository's root would need a
  read-only mirror, and there is none: the Neovim plugin is installed by
  hand from a release's files (`SPC-0884`). Visual Studio Code
  Marketplace, Open VSX, Zed's registry, MELPA, and npm accept
  subdirectory packages.
- **Monorepo `mise` and CI tool pinning**: Root `mise.toml` runs the
  repository in `mise` monorepo mode (`monorepo_root = true`,
  `config_roots = ["grammars", "editors/*", "tests/toolchains/*"]`),
  holding shared tool pins (`node`, `java`, `kotlin`) while each part's
  `mise.toml` declares only its own tasks (invocable via
  `//grammars:<task>`, `//vscode:<task>`, or `ci:*`) and any differing
  tool versions. `grammars/mise.toml` and `editors/vscode/mise.toml` pin
  no tools of their own and inherit Node.js, JDK, and Kotlin from root
  `mise.toml`.

  The `mise.toml` of an editor whose checks start it pins that editor:
  Neovim's oldest supported release (0.11.5) and its stable one
  (0.12.7), Vim, and Emacs. `editors/sublime/mise.toml` pins Python,
  which no other part uses. `.github/actions/setup-editor` puts a pinned
  editor on the `PATH` and names it in the runner's global `mise`
  configuration, so `mise exec` runs it in any folder. It restores it
  from a cache whose key holds the pins, the lock file, and the runner
  image, so a run with a full cache downloads none of it. A release job
  sets `cache: false` and neither restores nor saves one, and the
  nightly build of Neovim is never cached. Each download has a time
  limit and three attempts, and a job whose attempts all fail names the
  download. One job saves each cache, on `main` only:
  `editor-emacs.yml`, the `plugins` job of `editor-vim.yml`, and the
  oldest leg of `editor-neovim.yml`.

  `.github/workflows/editors.yml` calls one workflow per editor,
  `editor-<name>.yml`, and all have the same jobs. The jobs run the
  `mise` tasks of the editor's folder. A `checks` job covers an editor's
  format, lint, types, unit tests, and package. The Neovim job runs the
  headless specs against the debug `vlie` and `vlied` on the oldest and
  the stable release, with pinned nvim-cmp, blink.cmp and
  nvim-treesitter and the pinned grammars, where a missing tool fails
  the run. The input `neovim-nightly`, which only `nightly.yml` sets,
  adds the nightly build, which has no version to pin. VS Code, Neovim,
  and Vim start a server, which `binaries.yml` builds once for the whole
  run. Emacs runs against a stand-in for the server, and Helix, Sublime
  Text, and Zed start none, so these four need no build of it. The Java,
  Kotlin, and Mixed end-to-end jobs open Maven and Gradle projects of
  that type in the editor against a real server. A job that isn't
  written yet is a skipped placeholder. VS Code and Neovim have the Java
  job. Their other two are placeholders, as are all three of Vim, Emacs,
  Helix, Sublime Text, and Zed. The `plugins` job of Vim runs ALE and
  coc.nvim on a project without a build.

  A grammar job installs what its task uses: the JDK and kotlinc for the
  corpus compilation, and Node.js with the npm tools for the others.

- **Selection:** `ChangeScope::classify` in
  `crates/tools/vlie-xtask-verify/src/verify/scope.rs` decides which
  editors a change is checked in, for `ci.yml` and for
  `cargo xtask verify` (`REQ-9988`). A change runs the checks of an
  editor, with its installed-client checks, when it touches that
  editor's folder, its workflow, or a file that only its checks read,
  such as `SPC-0888` and `Cargo.toml` for Zed. Every editor is checked
  after a change to `crates/app/vlie-lsp/`, to a file under `editors/`
  that no editor owns, to the tests in
  `crates/tools/vlie-xtask-editor-checks/src/editor_test/`, to
  `mise.toml` or its lock file, to a shared action, to `ci.yml`,
  `binaries.yml` or `editors.yml`, and to this specification. Markdown
  selects an editor only under `editors/vscode/`, whose package ships
  it. The same rules hold for a pull request and for the merge queue.
  The grammar workflow runs for changes to `grammars/` and to what its
  jobs read.

### Installed-client end-to-end checks

The `end-to-end` jobs of `.github/workflows/editor-vscode.yml` and
`editor-neovim.yml` take `vlie` and `vlied` from `binaries.yml`. The
required CI workflow runs them on Linux with a debug build for a change
that selects the editor, and the nightly run on Linux, macOS, and
Windows with a release build. Manual dispatch selects one runner, Linux
by default, or all three. Both open fresh copies of the Maven and Gradle
projects in `editors/vscode/test/e2e/`. Each has a pinned Commons Lang
dependency and one deliberate Java type mismatch. Maven and Gradle use
the mise pins and the prepared local Maven repository. The Maven
invocation is offline during the editor scenarios, and Gradle resolves
offline from Maven Local. Linux jobs restore the Maven repository from a
cache that the VS Code job saves on `main`. macOS and Windows jobs
prepare the repository without it. Every job takes `xtask` from
`setup-xtask`, and the local packager runs the one that `VLIE_XTASK`
names.

VS Code installs a local VSIX that bundles both binaries in an isolated
extension directory, accepts workspace trust and the first-sync
explanation, and waits for successful sync progress. Each VS Code
scenario selects the bundled server, uses its own daemon directory, and
clears inherited daemon overrides. It attempts to stop that daemon
before removing the installed extension, and reports scenario and
cleanup failures together. Neovim loads the shipped plugin alone,
signals fixture trust, requests a sync, and waits for its successful
progress end. The Neovim client omits the diagnostic pull capability
when it cannot refresh diagnostics, so Vlie delivers updated diagnostics
through push notifications. Both require a dependency hover and
definition and exactly the deliberate diagnostic through the editor's
diagnostic API. `editors/vscode/scripts/download-vscode.ts` downloads VS
Code 1.91.0 for this check and for the stub-server integration tests. It
makes up to three attempts, because `@vscode/test-electron` doesn't
retry its version lookup. The installed-package scenario supplies
pre-publication evidence for REQ-0961. The Linux release acceptance job
uses the same harness with its mixed Java and Kotlin fixtures, the
assembled platform VSIX and the CLI installed from the assembled
archive.

The `end-to-end` job of `.github/workflows/editor-vscode.yml` also runs
`editors/vscode/scripts/file-ops-e2e.ts` (`npm run test:file-ops`)
against the built `vlie` and `vlied` binaries in an isolated
`VLIE_DAEMON_DIR`, creating, renaming, and moving Java and Kotlin files
through the VS Code workspace API (asserting zero `willCreateFiles`
requests, working undo, and one `willRenameFiles` request per rename or
move), exercising server restarts and a second VS Code window launch on
the same workspace and daemon directory, and verifying that exactly one
`vlied --serve` and one `vlied --log-relay` remain and that the daemon
log records its stop reason.

### Client test automation

The tests of the Neovim, Emacs and Helix clients, and the preparation of
the end-to-end projects, run as `cargo xtask editor-test` subcommands of
`vlie-xtask`, which links no analysis crate. None of these jobs needs
Python. Each client test subcommand prints `ok`, `skip` or `FAIL` per
case, named `Class.test_name`, and exits non-zero on a failure. It takes
the names of the cases to run (a case, its class or its test name; all
when none is named) and `-q`, `-v` and `-f` (stop at the first failure).
A case whose tool is missing skips, unless `VLIE_TEST_REQUIRE` is set,
as in CI, and then fails. A client process that exceeds its time limit
is stopped, and the failure shows what it had printed. A tool counts as
found when an executable file of its name is on `PATH`, and Neovim's
specs look up the JDK only when a spec is about to run. A failed Java
version command fails that case. The Emacs test launcher reads the xtask
executable path from a quoted environment variable so paths with spaces
work. Companion unit tests exercise the command and filesystem workflow
through scripted effects. Neovim requires the parser source before
invoking the compiler and exact script completion markers. The Emacs
configuration check recognizes comments and strings while checking
parenthesis balance. The input fixture server asks questions after the
handshake and ignores malformed or duplicate replies.

| Subcommand       | Runs                                                        |
| ---------------- | ----------------------------------------------------------- |
| `neovim`         | The headless specs and the plugin's checks                  |
| `neovim-parsers` | Builds the pinned grammars into `<out>/parser`              |
| `neovim-e2e`     | Opens the Maven and Gradle projects in the installed client |
| `emacs`          | The configuration check and the Eglot and lsp-mode tests    |
| `helix`          | The `languages.toml` check                                  |
| `prepare-e2e`    | Warms the Maven cache for offline end-to-end runs           |
| `input-server`   | A server that only asks `vlie/inputRequest`                 |

`prepare-e2e` falls back to the Central mirror when Central refuses, and
then runs the same goals offline, which the warmed cache has to allow.
Without arguments it prepares a copy of the Maven fixture, skips the
warm-up when `VLIE_E2E_CACHE_HIT` is `true`, and appends `MAVEN_ARGS=-o`
to the file `GITHUB_ENV` names, so the server's own Maven runs stay
offline. With `--model-project` it prepares a copy of that
mixed-language project instead: it always warms the sync goals, runs
them offline, and exports nothing. `neovim-e2e` reads `VLIE_E2E_BINARY`
and `VLIE_E2E_FIXTURES`, and passes only when Neovim exits 0 and
`e2e.lua` has printed its last line. The release acceptance job
downloads the `xtask` of its run before it isolates `HOME` and runs that
binary.

The Sublime Text test stays a Python script, because Sublime Text runs
the package's `plugin.py` in the interpreter it brings, and the test
loads that module against stand-ins for `sublime` and `LSP.plugin`.
`editors/sublime/mise.toml` pins Python for that package alone; only the
Sublime Text check, also when reached through `ci:clients`, uses Python.

### Release notices

A plugin that launches its own exact-version managed server sets
`VLIE_BUNDLED_SERVER=1` in the process environment to suppress release
checks and notices (`REQ-0797`). System servers can announce their own
release updates through the language server.

## Failure paths

- Missing binary: the plugin refuses to start, reports the searched
  locations, and points to the matching `v<version>` release assets.
- Daemon loss: an established `vlie lsp` bridge restores its editor
  session and requests supported refreshes. It exits with an error after
  three failed reconnects within a minute (SPC-0755).
- Unexpected server exit: `vlie lsp` exits with code `1` within 5
  seconds on stdin EOF or client PID death (`REQ-8794`, `REQ-9959`);
  plugins surface the exit and offer a restart action.
- Partial availability: before `FullSemantic` is reached, plugins accept
  empty or partial server answers (`SPC-0260`) without adding fallback
  analysis.
