---
artifact: requirements
topic: extensions
revised: 2026-12-19
---

# Extensions requirements

## REQ-0663

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-mcp-tests/tests/it/resource_watch.rs,
  tests/crates/vlie-mcp-tests/tests/it/scripts.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlied-tests/tests/it/daemon_mcp_stream_contract.rs]

When the set of scripts available to a running MCP server changes, the
server MUST notify connected clients using the list-change mechanism
defined by the negotiated MCP protocol revision.

Without change notifications (such as
`notifications/resources/list_changed`, delivered on the
`subscriptions/listen` stream in MCP revision 2026-07-28), scripts added
to a workspace during an agent session remain invisible until the server
restarts.

## REQ-0665

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/limits.rs,
  tests/crates/vlied-tests/tests/it/staged_overlay_contract.rs,
  tests/crates/vlied-tests/tests/it/script.rs,
  tests/crates/vlied-tests/tests/it/editor_transaction_revision_contract.rs,
  tests/crates/vlied-tests/tests/it/editor_script.rs,
  tests/crates/vlie-tests/tests/it/daemon_e2e.rs]

Every read performed during a script run MUST answer from the single
consistent analysis snapshot captured when the run started, even if
workspace files change while the script executes.

Combining reads from before and after a concurrent edit mixes two states
that never existed together, which can produce inconsistent results or
invalid edits.

## REQ-0666

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/limits.rs]

Concurrent script runs served by the `vlied` daemon MUST be isolated so
each run produces the exact same output as when executed alone.

Because the daemon serves CLI commands, MCP sessions, and multiple
agents simultaneously, sharing an evaluator, heap, tick budget, or
mutable analysis state across runs would leak values and resource limits
between callers.

## REQ-0778

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-tests/tests/it/script_cli.rs]

A user MUST be able to run a Starlark script against a workspace from
the CLI.

Running Starlark scripts directly from the command line lets users
compose multi-step queries and inspections in a single execution rather
than paying separate CLI process round trips for each step.

## REQ-0779

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-mcp-tests/tests/it/scripts.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

An agent MUST be able to run a Starlark script against a workspace
through Vlie's MCP server.

Exposing Starlark script execution over MCP ensures that agents
interacting with Vlie solely through the MCP interface have the same
composable query and inspection capabilities as CLI users.

## REQ-0780

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person
- imposed: the owner's instruction of 2026-12-06

Scripts MUST run on the same Starlark engine, sandbox, budget, manifest,
extension sources and declaration data model as Vlie's Starlark
extensions.

The owner directed one Starlark layer, and two runtimes would give users
two sandboxes, two packaging schemes and two ways to describe a class.
The pull request's reviewer judges it.

## REQ-0781

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-script-tests/tests/it/answers.rs,
  tests/crates/vlie-script-tests/tests/it/api.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs,
  tests/crates/vlie-script-tests/tests/it/parts.rs]

A Starlark script MUST be able to read every workspace service answer:
diagnostics, definitions, references, implementations, symbols, hover
text and types, call and type hierarchies, rename previews, completions,
and fixes.

Unlike per-file memoized diagnostic rules, one-shot scripts query across
the workspace service layer so callers can combine any IDE analysis
features in a single evaluation without falling back to repeated round
trips.

## REQ-0782

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-script-execution-tests/tests/it/run.rs,
  tests/crates/vlie-script-tests/tests/it/answers.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs,
  tests/crates/vlie-test-mocks-tests/tests/it/ports.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs,
  tests/crates/vlie-tests/tests/it/script_surfaces.rs]

An answer a Starlark script reads MUST equal what the CLI, MCP, and the
language server answer for the same question on the same analysis state.

All surfaces must share the same underlying service queries so a script
never observes a different set of references, symbols, or diagnostics
than the CLI, MCP, or editor reports, preventing inconsistent analysis
or unsafe automated edits.

## REQ-0783

- class: functional
- status: approved
- revised: 2026-12-24
- verification: static
- tests:
  [tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs,
  tests/crates/vlie-script-tests/tests/it/api.rs,
  tests/crates/vlie-script-tests/tests/it/limits.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs]

The script API MUST NOT expose internal HIR, type-inference, or Salsa
values, or give a script a syntax node or token that remains usable
after the run that produced it ends.

Exposing internal compiler representations would break user scripts
whenever the type checker changes, and syntax nodes or Salsa-backed
values cannot safely outlive the analysis snapshot held during a single
evaluation. Read-only CST nodes and tokens remain available through the
extension CST API strictly within the lifetime of the run that produced
them.

## REQ-0784

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs,
  tests/crates/vlie-script-execution-tests/tests/it/limits.rs,
  tests/crates/vlie-script-tests/tests/it/cancellation.rs,
  tests/crates/vlie-script-tests/tests/it/limits.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

Every Starlark evaluation—whether an extension, plugin, or script—MUST
stop at a deterministic work bound that counts loop iterations,
comprehension iterations, and host-call work, halting at the same point
on every machine for the same input.

Counting only top-level statements misses empty-body loops,
comprehension iterations, and native host calls, allowing unbounded CPU
consumption or machine-dependent termination points.

## REQ-0785

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/limits.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

A script result that exceeds its configured size bound MUST fail
immediately with an error naming both the result's actual size and the
configured bound.

A work or step budget does not bound the size of the value a script
returns, so an unchecked oversized result can flood a caller's context
or exhaust daemon memory.

## REQ-0786

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/answers.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs]

A workspace-wide read that is truncated by a result-count bound MUST
report the total number of matching results to the script alongside the
truncated list.

A script that filters a truncated list without knowing it was cut short
can falsely conclude that no other callers or matches exist.

## REQ-0787

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/answers.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

Running a script with the same analysis state and arguments MUST produce
byte-identical output.

Callers compare script output before and after an edit, so
non-deterministic ordering or formatting appears as a semantic change
introduced by the edit.

## REQ-0788

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [crates/base/vlie-salsa/src/cancellation.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-declaration-tests/tests/it/java_extension_host_contract.rs,
  tests/crates/vlie-salsa-tests/tests/it/call_cancellation.rs,
  tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries.rs,
  tests/crates/vlie-script-execution-tests/tests/it/execution_boundaries/stale_revision.rs,
  tests/crates/vlie-script-execution-tests/tests/it/run.rs,
  tests/crates/vlie-script-execution-tests/tests/it/semantic_read.rs,
  tests/crates/vlie-script-execution-tests/tests/it/staged_contracts.rs,
  tests/crates/vlie-script-execution-tests/tests/it/watch.rs,
  tests/crates/vlie-script-tests/tests/it/cancellation.rs,
  tests/crates/vlie-script-tests/tests/it/limits.rs,
  tests/crates/vlie-tests/tests/it/daemon/ends.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlie-tests/tests/it/script_surfaces.rs,
  tests/crates/vlied-tests/tests/it/script.rs]

A canceled script run MUST terminate, release the analysis state it
holds, and leave the script engine ready to execute subsequent scripts,
including when cancellation arrives during a host call.

A canceled run that retains analysis state blocks subsequent edits the
daemon must apply, and unwinding analysis cancellation through evaluator
frames must leave the engine uncorrupted.

## REQ-0789

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_argument_schema.rs,
  tests/crates/vlie-script-tests/tests/it/arguments.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mcp.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

The CLI and MCP surfaces MUST both validate a script invocation's
arguments against the single argument declaration defined by the script
itself, and MUST reject any mismatch before the script executes.

Duplicating argument schemas across entry points causes the CLI and MCP
interfaces to drift and allows invalid invocations to fail mid-execution
instead of at the boundary.

## REQ-0790

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-mcp-tests/tests/it/scripts.rs,
  tests/crates/vlie-script-tests/tests/it/answers.rs,
  tests/crates/vlie-script-tests/tests/it/owner_contracts.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mcp.rs,
  tests/crates/vlie-tests/tests/it/mcp_process.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

A script's structured result MUST be delivered to the caller on a
channel separate from the script's log output.

Callers parse the script result programmatically, so diagnostic output
such as stray `print` calls mixed into the result stream breaks parsing.

## REQ-0791

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-script-tests/tests/it/arguments.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

Callers MUST be able to run an ad-hoc script supplied inline or as a
single file, without an extension manifest, under the same sandbox
restrictions and default resource budgets as a packaged script and
against the running Vlie binary's API version.

Agents and users frequently run one-off workspace queries on the fly,
and requiring a manifest file adds unnecessary disk state and extra
round trips to every query.

## REQ-0792

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-lsp-session-tests/tests/it/watch.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_durability.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/rule_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/extension_trust.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/scanner.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/session_watch.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/script_discovery.rs,
  tests/crates/vlie-tests/tests/it/trust_cli.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs,
  tests/crates/vlied-tests/tests/it/workspace_recovery_contract.rs,
  tests/crates/vlie-tests/tests/it/daemon.rs]

A script or extension supplied by a workspace, including processor
extensions and repository-local rules, MUST NOT execute from that
workspace until the user has explicitly trusted that workspace's
resolved root path.

A script from an untrusted cloned repository can emit diagnostics or
edits that a caller then acts on, and editor-level trust checks do not
cover CLI, MCP, or daemon invocations.

## REQ-0793

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A completion, code lens, or `quickfix` code action applicability request
MUST NOT block waiting for a Starlark evaluation on the request path.

Completion targets 50 ms at the 95th percentile and `quickfix` code
action applicability checks target under 1 ms, neither of which can be
guaranteed if synchronous Starlark evaluation runs during request
handling.

## REQ-0794

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06

A script MUST be able to contribute code actions, commands, completions,
and code lenses to the language server.

Full IDE scriptability requires extensions to provide custom interactive
features in addition to querying existing analysis results.

## REQ-0795

- class: functional
- status: approved
- revised: 2026-12-25
- verification: static
- tests:
  [tests/crates/vlie-extension-abi-tests/tests/it/version_contract.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_manifest.rs,
  tests/crates/vlie-script-api-tests/tests/it/catalog.rs,
  tests/crates/vlie-script-tests/tests/it/api.rs,
  tests/crates/vlie-script-tests/tests/it/arguments.rs]

Every part of the script API MUST carry an explicit stability level that
a script's declared API compatibility range can require.

Because the extension API follows SemVer 1.x, newly introduced script
surfaces need room to evolve before their shape is stabilized without
breaking existing extensions that pin a stable version range.

## REQ-0796

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The Starlark extension layer MUST support four extension kinds on a
single engine and manifest format: checkers, which read the semantic
model and emit diagnostics; plugins, which contribute synthetic members
to the item tree; scripts, which run on demand to query the workspace
and return a result; and transforms, which are scripts that may also
return validated source edits.

Hosting all four kinds on one engine and manifest avoids duplicating
sandbox, versioning, and distribution machinery across analysis checks,
synthetic declarations, read-only queries, and scripted refactorings.

## REQ-0901

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/status.test.ts,
  editors/vscode/test/integration/lifecycle.test.ts]

The VS Code editor extension SHOULD activate on `.java` and `.kt` files,
provide syntax highlighting before the language server finishes
initializing, display server state in the status bar, expose restart,
sync, output, and settings commands, and format on save only when
`editor.formatOnSave` is enabled.

For a project sync failure, the VS Code language status item SHOULD show
**Vlie: Sync failed** and identify the affected workspace folder.

A user opening a Java or Kotlin file expects immediate syntax coloring,
clear feedback on server readiness, direct access to server lifecycle
controls, and formatting behavior that respects editor settings.

## REQ-0902

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [editors/vscode/test/lookup.test.ts,
  editors/vscode/test/server.test.ts,
  editors/vscode/test/release-assets.test.ts,
  editors/vscode/test/package.test.ts]

The VS Code editor extension SHOULD publish one platform-specific
package for each supported release target (`win32-x64`, `win32-arm64`,
`linux-x64`, `linux-arm64`, `alpine-x64`, `alpine-arm64`, `darwin-x64`,
and `darwin-arm64`), each bundling the matching-version `vlie` and
`vlied` pair, while also supporting binary discovery on `PATH` or
through a user-configured path override. Discovery MUST follow REQ-9968,
including its source setting and workspace trust restriction.

Bundled binaries let users start editing with no separate installation
step, while `PATH` discovery and an explicit path override allow running
locally built or externally managed binaries.

## REQ-0904

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/references.test.ts]

The VS Code editor extension MUST intercept the server's
`vlie.showReferences` command in the language client's command
middleware to open the editor's references view at the specified
position for the given locations, and MUST NOT forward the command to
the server or register a separate editor command under that name.

The language server only supplies location data for
`vlie.showReferences` rather than driving editor UI—so forwarding a code
lens invocation opens nothing—and registering a duplicate command under
a name advertised by the server's `executeCommandProvider` collides with
the language client's own registration.

## REQ-0906

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The Visual Studio Code extension MUST rely only on server behaviors
explicitly defined in Vlie's documented editor-integration contract
(server startup, environment variables, settings schema, advertised
`executeCommandProvider` commands, the `vlie-lib:` URI scheme,
advertised experimental requests, logging, and versioning) and MUST NOT
depend on undocumented server behavior.

Undocumented server behavior—such as the exact timing of analysis
availability levels—may change in a minor release without breaking the
contract. When the extension requires behavior that is not part of the
contract, that behavior must be added to the server contract rather than
worked around in the extension.

## REQ-0907

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/lifecycle.test.ts,
  editors/vscode/test/e2e/scenario.ts]

The Visual Studio Code extension MUST serve both Java and Kotlin within
a window through a single `vlie` language server process and a single
language client.

Cross-language navigation, diagnostics, and refactoring rely on holding
Java and Kotlin sources in one shared semantic model; launching separate
clients or server processes per language violates that single-model
invariant.

## REQ-0908

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/lifecycle.test.ts,
  editors/vscode/test/e2e/scenario.ts]

The Visual Studio Code extension MUST launch the language server as
`vlie lsp` with no additional command-line arguments and MUST
communicate with it using the Language Server Protocol over the
process's standard input and standard output streams.

The language server accepts no runtime transport flags and communicates
exclusively over stdio, writing nothing other than LSP messages to
stdout.

## REQ-0909

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/lifecycle.test.ts,
  editors/vscode/test/manifest.test.ts,
  editors/vscode/test/server.test.ts]

When the user configures any server environment variable supported by
`vlie lsp`—including `VLIE_STACK_SIZE`, `VLIE_JOBS`, `JAVA_HOME`,
`KOTLIN_STDLIB`, `KOTLIN_HOME`, `VLIE_LOG`, `VLIE_PHASES`, and
`XDG_CACHE_HOME`—the Visual Studio Code extension MUST pass that
variable in the spawned server process's environment before `initialize`
is sent.

The server reads these values exclusively from its process environment
at startup before handling `initialize`, so any variable not injected
into the spawned process environment has no effect.

## REQ-0910

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/lifecycle.test.ts,
  editors/vscode/test/manifest.test.ts,
  editors/vscode/test/e2e/scenario.ts]

The Visual Studio Code extension MUST speak Language Server Protocol
version 3.18 with the `vlie lsp` server.

The server targets LSP 3.18 and downgrades responses into older protocol
forms only when a client declares older capabilities, so using an older
client protocol version forfeits features the server provides.

## REQ-0911

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [editors/vscode/test/settings.test.ts]

The Visual Studio Code extension MUST declare in its contributed
configuration exactly the server settings emitted by
`vlie lsp --settings-schema` (JSON Schema draft 2020-12), matching each
property's dotted key, type, allowed enum values, and default value.

The server reads only the keys defined in that schema, so omitting a key
prevents users from configuring it, declaring an extra key has no
effect, and generating the declaration from the schema prevents drift
between the server and the extension.

## REQ-0912

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/untrusted.test.ts,
  editors/vscode/test/trust.test.ts]

When a build file changes, the Visual Studio Code extension MUST allow a
project sync to start automatically without prompting only when the user
has explicitly set `vlie.sync` to `"automatic"` and the workspace is
trusted; otherwise, `vlie.sync` MUST default to `"ask"`.

Project sync executes the repository's own Gradle or Maven build scripts
and a JDK, which runs workspace code, so prompting before syncing is the
safe default and automatic syncing is strictly opt-in in trusted
workspaces.

## REQ-0913

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/untrusted.test.ts,
  editors/vscode/test/trust.test.ts]

While a workspace is untrusted (Restricted Mode), the Visual Studio Code
extension MUST NOT allow a project sync to execute—whether invoked via a
sync command or via a server `window/showMessageRequest` sync prompt.

Running a sync in an untrusted workspace executes the workspace's build
scripts (`gradlew`, `mvnw`, or build definitions), and Visual Studio
Code relies on the extension itself to refuse execution of hidden or
restricted commands and to decline server sync prompts while untrusted.

## REQ-0914

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/untrusted.test.ts,
  editors/vscode/test/manifest.test.ts]

While a workspace is untrusted (Restricted Mode), the Visual Studio Code
extension MUST ignore any `vlie.server.path` value configured in
workspace settings.

Because `vlie.server.path` specifies the executable that the extension
spawns, honoring a workspace-level override in an untrusted repository
would allow that repository to execute an arbitrary binary on the user's
machine.

## REQ-0915

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts]

The Visual Studio Code extension MUST NOT register any extension command
using a command identifier that the server advertises in
`executeCommandProvider`.

The LSP language client automatically registers every server-advertised
command name, so a duplicate registration collides in Visual Studio
Code; in particular, the extension's process-restart command must use a
distinct name (such as `vlie.restartServer`) rather than the server's
`vlie.restart`, which reindexes the workspace in place without
restarting the process.

## REQ-0916

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/documents.test.ts,
  editors/vscode/test/library.test.ts]

When the user navigates to a `vlie-lib:` URI, the Visual Studio Code
extension MUST fetch the document text from the server via
`workspace/textDocumentContent` and open the library class in a
read-only editor displaying the exact text returned by the server.

When a client advertises the `workspace.textDocumentContent` capability,
the server returns `vlie-lib:///<archive>/<path>` locations for classes
in external libraries and the JDK so the editor can display decompiled
or source stubs without writing temporary files.

## REQ-0917

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/languages.test.ts,
  editors/vscode/test/manifest.test.ts]

The Visual Studio Code extension MUST contribute the `java` language
identifier for `.java` files with Vlie's own TextMate grammar sourced
from `grammars/textmate/java.tmLanguage.json` at the extension's commit
under the unique scope name `source.java.vlie`, so that Java files
highlight with Vlie's grammar in place of Visual Studio Code's built-in
Java grammar.

Keeping the language identifier `java` preserves compatibility with
existing snippets, extensions, and `[java]` per-language settings, while
using the dedicated `source.java.vlie` scope avoids collisions with
other extensions that register `source.java` and ensures consistent
syntax highlighting across all Vlie editor integrations. A clean-install
integration test should verify that Visual Studio Code applies Vlie's
grammar to `.java` files over the built-in grammar.

## REQ-0918

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/languages.test.ts,
  editors/vscode/test/manifest.test.ts]

The Visual Studio Code extension MUST contribute the `kotlin` language
identifier for `.kt` and `.kts` files with Vlie's own TextMate grammar
sourced from `grammars/textmate/kotlin.tmLanguage.json` at the
extension's commit under the unique scope name `source.kotlin.vlie`.

Visual Studio Code ships no built-in Kotlin language definition, and
registering under a shared scope name such as `source.kotlin` produces
undefined precedence when other Kotlin extensions are installed;
sourcing the grammar from the shared `grammars/` directory keeps
highlighting consistent across all Vlie editor integrations.

## REQ-0919

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/languages.test.ts,
  editors/vscode/test/manifest.test.ts]

When the user disables editor features for one language (such as setting
`vlie.java.enabled` or `vlie.kotlin.enabled` to `false`), the Visual
Studio Code extension MUST suppress only that language's editor-facing
server features while keeping that language's source files in the
server's semantic model.

Users who run another Java extension such as `redhat.java` alongside
Vlie can hide Vlie's Java editor diagnostics and features to avoid
duplicates without breaking cross-language Kotlin analysis that depends
on Java sources remaining indexed in the single model.

## REQ-0920

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/assets.test.ts,
  editors/vscode/test/integration/languages.test.ts,
  editors/vscode/test/manifest.test.ts]

The Visual Studio Code extension MUST NOT modify a document's formatting
except by applying formatting edits returned by the `vlie lsp` server
(including document formatting and `textDocument/onTypeFormatting`
edits).

Code formatting is part of language analysis owned by the server so that
formatting behavior remains identical across editors and the CLI.

## REQ-0921

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [editors/vscode/test/trust.test.ts,
  editors/neovim/test/spec/trust.lua]

Before the first sync in a workspace, the extension MUST tell the user
that a sync runs a JDK and the project's Maven or Gradle build,
downloads dependencies into the build tool's cache, and may compile
modules that are not yet built.

Sync executes external build tools on the user's machine and writes
downloaded dependencies to the build tool's cache outside the project
directory, which a user cannot infer from a command named Sync alone.

## REQ-0922

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/trust.test.ts]

While VS Code's telemetry is off, the extension and the server it starts
MUST send no telemetry, whatever `vlie.telemetry` is set to.

VS Code's global telemetry preference overrides extension-specific
settings, so turning off editor telemetry always disables both extension
and server telemetry.

## REQ-0923

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts]

In a remote window, such as one over SSH, WSL, or a dev container, the
extension MUST run the server on the machine that holds the workspace.

The server reads the workspace's files and invokes its build tools
directly from disk, so running it on the local UI machine would leave it
unable to access the project.

## REQ-0924

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts]

In a virtual workspace, the extension MUST NOT start the server.

The server reads source files from disk and runs local build tools,
neither of which is available in a virtual workspace. The extension
declares virtual workspaces unsupported and informs the user through VS
Code's unsupported-workspace description that Vlie requires folders on
disk.

## REQ-0925

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/debug.test.ts,
  editors/vscode/test/integration/documents.test.ts,
  editors/vscode/test/manifest.test.ts]

The extension MUST offer a debug view, such as the syntax tree, the item
tree, or the server's metrics, only while the running server advertises
the `vlie/` request whose response that view displays.

Debug views render exactly what the server computed because the
extension performs no code analysis of its own, so a view is available
only when the running server supports the backing request.

## REQ-0926

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [editors/vscode/test/package-check.test.ts,
  editors/vscode/test/package-local.test.ts]

The extension MUST NOT bundle or start a Java runtime or a Java
debugger.

Vlie performs code analysis natively without a JVM, and a VS Code Java
debugger requires a JDK and separate Java debugging extensions. Project
sync still invokes the project's own JDK through the server when
requested.

## REQ-0927

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/messages.test.ts,
  editors/vscode/test/server.test.ts]

When the extension finds no `vlie` binary, it MUST tell the user each
place it looked and where the server's release assets can be obtained.

A fallback package or a misconfigured server path can leave no
executable available, and failing to start silently makes the extension
appear broken instead of reporting why the server could not start.

## REQ-0928

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/integration/lifecycle.test.ts,
  editors/vscode/test/messages.test.ts,
  editors/vscode/test/restart.test.ts,
  editors/vscode/test/activation.test.ts]

When the server exits without a `shutdown` request, the extension MUST
notify the user and offer its restart command. When the server fails to
complete shutdown during a restart, including the restart that follows
granting workspace trust, the extension MUST log the failure and still
start one replacement server, including when the restart is requested
while the old server is still starting. The extension MUST release each
retired client's state subscription, including when shutdown or disposal
fails, and release the current subscription on deactivation.

A server that terminates silently leaves the editor displaying stale
diagnostics and answers with no indication of failure or how to recover.
A shutdown that times out removes the client's commands, so a restart
that aborts on it leaves `vlie.sync` registered by no one.

## REQ-0930

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/lookup.test.ts]

The extension MUST offer every Java and Kotlin feature it has with no
other extension installed.

The owner stated on 2026-11-25 that Vlie provides everything needed to
support Java and Kotlin, so a feature that works only beside
`redhat.java` or a Kotlin grammar extension isn't Vlie's. A clean VS
Code profile with only this extension installed checks it.

## REQ-0931

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [editors/vscode/test/assets.test.ts,
  editors/vscode/test/integration/languages.test.ts,
  editors/vscode/test/manifest.test.ts]

The extension MUST contribute the comment, bracket, auto-closing, and
indentation rules for Java and Kotlin from Vlie's own grammar assets at
the extension's version.

Without contributed language configurations, VS Code cannot toggle
comments, close brackets, or trigger indentation for Java and Kotlin
files. Because Vlie provides complete Java and Kotlin support
independently of VS Code's built-in Java support or third-party
extensions, these rules are derived from Vlie's editor-neutral
`grammars/editing-rules.json` file at the extension's version (with
on-type indentation handled by the server).

## REQ-0932

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  editors/vscode/test/integration/documents.test.ts,
  tests/crates/vlie-lsp-protocol-tests/tests/it/logging.rs,
  editors/vscode/test/manifest.test.ts]

The extension MUST show everything the server writes to stderr in the
`Vlie` output channel, regardless of what `vlie.trace.server` is set to,
and MUST show each routine server warning once, at warning severity.

The server sends each warning and error event as a typed
`window/logMessage` and leaves it off stderr while a client is attached,
so the client's stderr pipe, which labels every line an error, never
repeats it. Server log events reach the client as `$/logTrace` only
while tracing is enabled, and a server that fails before `initialize`
writes only to stderr, so forwarding stderr unconditionally ensures
startup failures always produce a visible log.

## REQ-0933

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/debug.test.ts,
  editors/vscode/test/integration/documents.test.ts]

When the server answers a debug tree request with `null`, the extension
MUST show a message stating that the server does not hold the active
document and open no debug view.

Opening an empty view would misleadingly suggest the server computed an
empty tree, whereas a `null` response means the server is not tracking
the document (for example, because its language is disabled).

## REQ-1395

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The Starlark engine MUST stop a lint check that exceeds its CPU budget
of 100 ms.

## REQ-1396

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The Starlark engine MUST stop a fix or compute function that exceeds its
CPU budget of 50 ms.

## REQ-1397

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ext/vlie-extension-starlark/src/lib.rs]

The Starlark engine MUST stop a completion provider that exceeds its CPU
budget of 10 ms.

## REQ-1398

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs]

The Starlark engine MUST stop a rule execution that exceeds 10 MB of
memory.

## REQ-1399

- class: non-functional
- status: approved
- revised: 2026-12-26
- verification: static
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_rule.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_rules.rs]

A Starlark rule MUST NOT have access to the filesystem, the network, a
clock, or a random-number source.

## REQ-1400

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A Starlark rule failure, timeout, or panic MUST NOT crash the language
server; it becomes a warning diagnostic on the `.star` file.

## REQ-1401

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Starlark rule fails three consecutive times on the same file, the
engine MUST disable that rule for the rest of the session and emit a
warning diagnostic on its `.star` file.

## REQ-1402

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/java_extension_host_contract.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs]

A Starlark rule evaluated on the same tracked inputs MUST produce the
same outcome, including whether it times out.

## REQ-1403

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs]

A Starlark extension MUST NOT mutate the CST; a plugin contributes
synthetic item-tree entries instead.

## REQ-1404

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When reloading a changed `.star` file fails with a syntax or runtime
error, the engine MUST keep the last successfully loaded rules of the
changed `.star` file and emit a diagnostic on the changed `.star` file.

## REQ-1405

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Editing a `.star` file MUST invalidate only the rule-evaluation queries
of the rules the edited file defines.

## REQ-1406

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

A Starlark rule MUST read only what the `ctx` Semantic and CST APIs
expose, never Salsa queries directly.

## REQ-1407

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The Edit API MUST NOT be available inside `check` and `applicable`
functions.

## REQ-1408

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Below availability level `FullSemantic`, a Starlark semantic query MUST
return `None` rather than block.

## REQ-1409

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A minor release MUST NOT rename a CST node kind exposed through the
Starlark CST API; it may add new kinds.

## REQ-1410

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a user-defined Starlark rule declares the same `id` as a bundled
Starlark rule, the Starlark engine MUST let the user rule shadow and
replace the bundled rule instead of rejecting it as a duplicate or
executing both.

Allowing user rules to override bundled framework-pack rules by `id`
lets projects customize or replace a bundled rule's behavior while
keeping rule IDs stable across configuration and suppressions.

## REQ-1411

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

In v0.1, a Starlark rule MUST NOT search references outside the file it
checks; it reaches other files' declarations only through FQN lookup.

## REQ-1412

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Built-in diagnostics, every compiler-mirror error and warning and the
built-in `Lint`-category catalog, MUST be Rust checks emitted from the
compiler stages, not Starlark rules.

## REQ-1413

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/ext/vlie-extension-starlark/src/lib.rs]

A Starlark rule's diagnostics MUST flow through the same `Diagnostic`
type, composition, suppression, and `[lint]` configuration as built-in
diagnostics.

## REQ-1414

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Bundled framework rule packs, such as Spring, Compose, Ktor, and JUnit,
MUST be disabled by default and enabled per project.

## REQ-1415

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Re-checking an unchanged file with unchanged Starlark rules MUST NOT
re-evaluate any rule.

## REQ-1419

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Each check MUST have exactly one place, chosen by what it is about: the
`vlie` binary for the Java language and the JDK, a WebAssembly pack for
one third-party library or framework, or a repository's own Starlark
rules for that repository's conventions.

A check written in two places reports one problem twice and drifts in
two directions, and a place chosen by what an interface can read today
moves the check every time the interface grows.

## REQ-1423

- class: functional
- status: approved
- revised: 2026-12-28
- verification: static
- tests:
  [tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs]

Every check of the Java language or of a JDK API MUST be built into the
`vlie` binary, never shipped in a pack.

Every Java project needs these checks whatever its dependencies, so a
check of `String.format` or of a `switch` that only a pack provides
would be missing from every project that didn't install the pack.

## REQ-1427

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Vlie MUST load a library pack for a project only when the project's
resolved dependencies include a library the pack declares it checks.

A project that does not depend on a library then pays no startup,
memory, or analysis cost for that library's pack.

## REQ-1428

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs]

A WebAssembly pack MUST give the same diagnostics, fixes and synthetic
members on every run with the same inputs, a stopped call included.

A pack runs inside a Salsa query, and a query that answers differently
on two runs gives a stale or a wrong answer after the next edit.

## REQ-1429

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/wasm_extensions.rs]

When a WebAssembly pack's call exceeds its step budget or its memory
cap, or traps, Vlie MUST stop the call with a warning diagnostic naming
the pack and its rule while continuing to serve every other result.

A defect, infinite loop, or memory overrun in one library's pack must
never crash or stall the language server or block diagnostics from other
stages and extensions.

## REQ-1430

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/wasm_extensions.rs]

Vlie MUST refuse to load a WebAssembly pack that imports anything
outside the extension interface and report which import it refused.

A pack is untrusted code from outside the repository, so permitting
imports such as a clock, filesystem, or network would break
deterministic query results across runs and let a pack access resources
the user never granted.

## REQ-1431

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The extension interface MUST give a WebAssembly pack and a Starlark rule
the engine facts the built-in checks read: resolution, types, flow
facts, nullness and taint state, the call graph, annotation values and
the project's dependencies.

Where a check lives follows what it is about, so no library check may be
forced into the core because an extension couldn't read a fact the core
can.

## REQ-1432

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-abi-tests/tests/it/version_contract.rs,
  tests/crates/vlie-extension-abi-tests/tests/it/wit.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_manifest.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_legacy_api_method_builders_negative.java]

Vlie MUST run a pack built for version N.M of the extension interface's
semantic version on every release whose interface has major version N
and minor version M or later.

A pack is built and released apart from Vlie, so a server upgrade that
breaks the packs a project uses would force every library maintainer to
rebuild at once.

## REQ-1433

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_rules.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/rule_discovery.rs]

Vlie MUST load a repository's own rules from Starlark source in the
repository, with no build step.

A team writes a rule for its own conventions in minutes and reviews it
as text, which a compiled pack doesn't allow.

## REQ-1434

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A WebAssembly pack's results MUST memoize and invalidate like native
diagnostics: an edit to a file reruns the pack only for the edited file,
and replacing a pack reruns only that pack's rules.

A pack that reran across every file on each edit would destroy
keystroke-latency responsiveness in a large project.

## REQ-1443

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java class's compilation runs Lombok, Java analysis MUST see the
exact methods, constructors, nested types, modifiers, and configuration
effects that Lombok 1.18 produces — with the names, parameter types,
return types, and access that javac's class file shows, omitting each
member Lombok skips because the class already declares it — for
`@Getter` (including `lazy = true`), `@Setter`, `@Value`, `@Data`,
`@Builder` (on a class, constructor, or static method, with
`@Builder.Default` and `@Singular`), `@SuperBuilder`,
`@NoArgsConstructor`, `@AllArgsConstructor`, `@RequiredArgsConstructor`,
`@With` (including on a record), `@ToString`, `@EqualsAndHashCode`,
`@Accessors`, the logger annotations, `@FieldNameConstants`,
`@StandardException`, `@Tolerate`, `@Synchronized`, `@Locked`,
`@UtilityClass`, and `@FieldDefaults`.

Each of these changes what a Java caller or subtype may write: missing
generated members produce false J06005 UnresolvedMethod or J13008
AbstractMethodNotImplemented errors (such as calling `entry.getName()`
or implementing an abstract `getName()` via `@Getter`), and missing
modifiers hide real javac errors.

## REQ-1444

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Checks and fixes for a third-party library or framework MUST ship as
WebAssembly packs, separate from the `vlie` binary.

A library's checks are noise in a project that does not use the library,
and a compiled WebAssembly pack runs at near-native speed in every
project that does without coupling third-party framework releases to the
core binary.

## REQ-1446

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs]

A bundled annotation-processor plugin MUST run for a Java file if and
only if `.vlie.toml`'s `[extensions].disable` does not name it and
either `[extensions].enable` names it or the file's compilation does not
pass `-proc:none` and its processor path—or its class path when it has
no processor path—lists the processor the plugin models in
`META-INF/services/javax.annotation.processing.Processor`.

A project that does not run the annotation processor then sees only the
members javac sees, while a project whose processor path Vlie cannot
inspect can still explicitly enable the plugin.

## REQ-1447

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/values.rs]

A declaration-stage plugin MUST receive only raw syntactic declarations
(the class's source declaration, package, imports, and for bounded
cross-file declaration transforms, raw unexpanded workspace declarations
and classpath stubs) and MUST NOT receive resolved semantic bindings,
type-inference results, or outputs of other declaration-stage plugins.
Java annotation-processor plugins MUST run only on Java declarations and
Kotlin compiler plugins MUST run only on Kotlin declarations.

Restricting declaration-stage plugins to raw declarations keeps their
output acyclic so it can feed name resolution and type inference
deterministically, while keeping Java and Kotlin plugin models isolated
to their respective languages.

## REQ-1448

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/extensions.rs,
  tests/crates/vlie-extension-abi-tests/tests/it/host_contracts.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs,
  tests/diagnostics/java/33-compilation]

When a plugin fails on a class—by a runtime error or trap, by exceeding
its execution step/fuel or memory budget, or by returning an invalid
member or fact—the class MUST receive none of that plugin's members or
facts and MUST report J33058 ExtensionFailed, a warning at the class's
name naming the plugin and the failure, while every other analysis of
the file continues.

A half-applied plugin would expose some generated members without
others, and halting analysis would hide unrelated diagnostics in the
same file.

## REQ-1449

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/dataframe.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs,
  tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs]

Go to definition on a use of a member added by a plugin MUST navigate to
the source declaration the plugin names as its cause: the field or
record component for a member derived from a single field (such as a
getter or a builder setter), and the class for a member derived from the
whole class (such as a constructor or `builder()`). A column property
derived from an expression leads to the source column name or the
expression that produces it.

A generated member has no source text of its own, and the declaration
that caused it is the place a developer edits to change it.

## REQ-1456

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_manifest.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs]

Vlie MUST load a Starlark extension only from a directory whose
`vlie-extension.toml` validly names its id, its SemVer version, the
range of extension API versions it needs, which includes the API version
this Vlie declares, its kinds, its entry `.star` files inside the
directory, and what enables it.

A manifest read as untrusted input before any Starlark runs is what lets
Vlie refuse an extension written for another API, and tell the user
which one and why, instead of failing inside the plugin.

## REQ-1457

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-lsp-protocol-tests/tests/it/uri_mapper.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server_indexing.rs,
  tests/crates/vlie-salsa-tests/tests/it/inputs.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_durability.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/extension_trust.rs]

`vlie check` and the language server MUST load the same set of
extensions for a project under the same trust decision, taken only from
the extensions bundled in the binary, the project's `.vlie/extensions/`
directory and the fetched extensions the project's
`.vlie/extensions.lock` pins, as `.vlie.toml` enables and disables them.

Every place an extension can come from is in the repository or pinned by
it, so a teammate, CI and the editor analyze one project the same way
when their trust decisions agree.

## REQ-1458

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs]

Vlie MUST load an extension that `.vlie.toml`'s `[extensions.sources]`
names by a remote reference, such as `github:owner/repo@v1.2.0//path`,
only from content that an explicit `vlie extensions fetch` downloaded
into the local cache and whose content hash equals the one
`.vlie/extensions.lock` records beside the resolved commit.

Analysis then never reaches the network, and a tag moved or a cache
edited after the lock was written can't change what runs.

## REQ-1459

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-lsp-protocol-tests/tests/it/uri_mapper.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server_indexing.rs,
  tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/wasm_extensions.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_durability.rs]

When an extension can't be loaded, because its manifest is invalid, its
API range excludes Vlie's, its content doesn't match the lock, two
extensions claim its id or its `.star` file fails to evaluate,
`vlie check`'s output and the language server's log MUST name the
extension and the reason, while analysis goes on without it.

An extension that quietly does nothing reads as a project with no
generated members, and the user can't tell a typo from a missing
feature.

## REQ-1470

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs]

A plugin MUST be able to change the access level and the `static` and
`final` modifiers of a Java class or of one of its source fields and
methods, while preserving the declaration's slot position among the
class's members and its original source location.

Preserving the modified declaration in place ensures that downstream
checks see the effective modifiers (such as `@UtilityClass` making
methods static and `@FieldDefaults(makeFinal = true)` making
uninitialized fields final) without breaking member identity or
go-to-definition navigation.

## REQ-1471

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a Java local variable's written type resolves to a type that an
enabled extension designates as inferred (such as `lombok.val` or
`lombok.var`), Java type inference MUST give the local variable its
initializer's type, or for an enhanced `for` loop variable the element
type of the iterated expression.

Without substituting the inferred type, code that javac accepts under
Lombok (such as `val a = "x"; a.trim();`) would treat `a` as having type
`lombok.val` and report a false J06005 on `trim()`.

## REQ-1472

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

Inside the body of a Java method or constructor that a plugin marks for
checked-exception suppression, the J23001 check MUST NOT report a
checked exception whose type matches one named by the plugin, or any
checked exception when the plugin names no specific types, while leaving
the method's or constructor's `throws` signature unchanged for callers.

For example, javac with Lombok accepts
`@SneakyThrows void run() { throw new IOException(); }` without adding a
`throws` clause to `run()`, so callers are not required to catch or
declare `IOException`.

## REQ-1473

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_extension_method_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_extension_method_not_public_static.java]

Inside the bodies of a Java class for which a plugin registers extension
classes, a method call `r.m(args)` that no applicable method of `r`'s
type admits MUST resolve to a `public static` method `m` declared on one
of those extension classes whose first parameter accepts `r`, invoked as
`m(r, args)`.

For example, javac with Lombok resolves `"a".shout()` under
`@ExtensionMethod(Ext.class)` when `Ext` declares
`public static String shout(String)`, and rejects the call when `shout`
is not `public`.

## REQ-1474

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_delegate_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_delegate_types_and_excludes.java]

A Java class with a field that a plugin marks as a delegate MUST expose,
as its own public methods, the public methods of the delegated types (or
the field's type when none are explicitly named) and their supertypes,
excluding methods declared by `java.lang.Object` and methods declared or
inherited by any excluded types, with the field's type arguments
substituted.

For example, javac with Lombok gives a class declaring
`@Delegate(excludes = Collection.class) List<String> list` the delegated
method `String get(int)` so `del.get(0)` resolves.

## REQ-1484

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/inputs.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/confined_extension_reads.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_config_file_inputs.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_durability.rs]

A plugin MUST receive the text of each configuration file named in its
manifest (such as `lombok.config`) found in a Java class's source
directory and each ancestor directory up to the project root, ordered
nearest first, omitting any file that exceeds the 64 KiB size limit or
is not valid UTF-8; editing one configuration file MUST rerun the plugin
only for classes whose resolved list of configuration files changes.

Delivering the full directory chain nearest first allows plugins such as
Lombok to apply hierarchical overrides and bubbling rules (for example,
`config.stopBubbling = true`) while preserving incremental invalidation
across unrelated packages.

## REQ-1485

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/values.rs]

A plugin MUST be able to read, as written in source, a Java method's and
constructor's annotations, type parameters, and `throws` types, the
enclosing class's superclass and implemented interfaces, and annotation
element values that are arrays of literals or class literals.

Processor features such as `@Builder` on constructors, `@Tolerate`,
`@SuperBuilder`, `@StandardException`, `@Accessors(prefix = {"m"})`, and
`@ExtensionMethod({Ext.class})` all depend on these syntactic inputs to
generate accurate members and facts.

## REQ-1487

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/33-compilation/ExtensionError_lombok_flag_usage.java,
  tests/diagnostics/java/33-compilation/ExtensionError_lombok_lazy_requires_private_final.java]

When a processor plugin reports an error on a Java class, Vlie MUST
report J33059 ExtensionError with the plugin's message at the name of
the declaration the plugin specifies, or at the class's name when none
is specified.

Annotation processor errors fail javac compilation (such as Lombok's
`lombok.val.flagUsage = ERROR` on each use of `val`), so a plugin
modeling a processor must be able to surface error diagnostics at the
offending declaration.

## REQ-1488

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/33-compilation/ExtensionWarning_lombok_call_super_and_with.java,
  tests/diagnostics/java/33-compilation/ExtensionWarning_lombok_flag_usage_everywhere.java,
  tests/diagnostics/java/33-compilation/ExtensionWarning_lombok_jacksonized_version.java]

When a processor plugin reports a warning on a Java class, Vlie MUST
report J33060 ExtensionWarning with the plugin's message at the name of
the declaration the plugin specifies, or at the class's name when none
is specified.

Annotation processor warnings appear in javac's output (such as Lombok's
warning when a field does not match an `@Accessors` prefix list), so a
plugin modeling a processor must be able to surface warning diagnostics
at the relevant declaration.

## REQ-1490

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/33-compilation/ExtensionError_lombok_flag_usage.java,
  tests/diagnostics/java/33-compilation/ExtensionError_lombok_lazy_requires_private_final.java,
  tests/diagnostics/java/33-compilation/ExtensionWarning_lombok_call_super_and_with.java]

A plugin MUST be able to report J33059 or J33060 at an annotation of a
field, method, or constructor, and at each local of a class's bodies
whose written type, or each local variable, local class, or parameter
whose annotation, refers to a qualified name the plugin specifies.

Lombok reports each flagged feature where it is used when
`lombok.<feature>.flagUsage` is set: `@Getter` on a field at the
annotation, `val` at the local's name, and `@Cleanup`, `@Helper`, and
`@NonNull` at their annotations.

## REQ-1491

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs]

A Java class that declares no constructor and gets one from a plugin
MUST have no implicit default constructor in any stage, so no stage
checks its final fields against a default constructor it doesn't have.

javac with Lombok accepts
`@RequiredArgsConstructor class R { private final int a; }`, whose only
constructor assigns `a`; a default constructor would report `a`
uninitialized.

## REQ-1492

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/OverridesFinalStaticOrPrivate.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverridesFinalStaticOrPrivate_003.java]

A member a plugin adds to a Java class MUST be able to carry `final`,
`abstract` and the annotations the plugin names, a nested type among
them being an abstract or final class, an interface or an enum with the
constants the plugin names.

javac with Lombok reports J13007 on an override of a getter
`@Accessors(makeFinal = true)` generates, rejects
`new Base.BaseBuilder<>()` for `@SuperBuilder`'s abstract builder, reads
`@Deprecated` that `onMethod_` puts on a getter, and gives
`@FieldNameConstants(asEnum = true)` an enum a `switch` can cover.

## REQ-1493

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs]

A plugin MUST be able to replace the type of a Java class's source field
and to add annotations to the class or to one of its source members, the
changed declaration keeping its position among the class's members and
its source location.

`@Getter(lazy = true)` makes its field an `AtomicReference<Object>`, so
javac rejects `Map<String, Integer> m = cache;` in the class body, and
`@Jacksonized` puts `@JsonDeserialize(builder =...)` on its class.

## REQ-1494

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_helper_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_helper_out_of_reach.java]

When an enabled plugin registers an annotation as a helper, a Java local
class carrying it MUST make each of its methods callable by an
unqualified call in the statements after the class in its block, at any
depth, the helper's method taking precedence over an enclosing class's
method of the same name.

javac with Lombok accepts `@Helper class H { int bar(int a) {...} }`
followed by `bar(2)` in the same block and a nested block, rejects
`bar(1)` before the class, and calls the helper's `foo()` over the
enclosing class's static `foo()` (a scratch compile, 2026-12-06).

## REQ-1495

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: []

A method a Java class gains from a delegate MUST act as a method the
class declares, implementing an abstract method of the same signature so
the class reports no J13008 for it, and resolving an unqualified call in
the class's own bodies.

javac with Lombok accepts
`class F implements Collection<String> { @Delegate List<String> list =...; }`
and a call `add("x")` in a method of the class that delegates
`List<String>` (a scratch compile, 2026-12-06).

## REQ-1496

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/21-definite-assignment-and-finality/FinalVariableMightAlreadyBeAssigned.java]

A Java local whose written type an enabled extension names as an
inferred final type, such as `lombok.val`, MUST be checked as a `final`
local, so an assignment to it after its declaration reports J21006 and
an assignment to an enhanced `for` variable of that type reports J21002.

javac with Lombok reports `cant.assign.val.to.var` on
`val a = 1; a = 2;` and `var.might.already.be.assigned` on
`for (val s: list) { s = "y"; }`, as for a `final` declaration.

## REQ-1497

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-disk-changes-tests/tests/it/events.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/watch.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/workspace.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/config.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/native.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/session_watch.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/watchers.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_config_file_inputs.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_durability.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs]

When a configuration file an enabled extension's manifest names, or a
file one of them imports, is created, changed or deleted while the
language server runs, the server MUST give the plugin the new files'
text without a restart, rerunning the plugin only on the Java files
whose list of configuration files changed.

A `lombok.config` edit changes the members every class under its
directory gets, so stale members are false J06005s until the server
notices.

## REQ-1498

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/inputs.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/confined_extension_reads.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_config_file_inputs.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_durability.rs]

A configuration file's import line, as the extension's manifest names
the keyword, MUST give the plugin the imported file's text before the
importing file's, for a path relative to the file, absolute, under the
home directory, holding an environment variable, or naming an entry of a
zip or jar archive.

Lombok applies `import../shared/base.config` as if its lines came first,
so `lombok.accessors.fluent = true` there names `p.O`'s getter `a()` (a
scratch compile, 2026-12-06).

## REQ-1499

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_extension_method_not_public_static.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lombok_extension_method_precedence_negative.java]

In the bodies of a Java class a plugin names extension classes for, a
call `r.m(args)` MUST resolve to an applicable public static method `m`
of one of those classes whose first parameter takes `r`, never one that
isn't public or isn't static, before any method of `r`'s type when the
plugin asks to suppress base methods, and only when no method of `r`'s
type admits the call otherwise.

With `@ExtensionMethod(Ext.class)`, javac with Lombok calls
`Ext.concat(String, Object)` for `"x".concat("y")` over `String.concat`;
with `suppressBaseMethods = false` it calls `String.concat`; and it
rejects `"x".hidden()` for a package-private static `hidden` (a scratch
compile, 2026-12-06).

## REQ-1509

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/CannotInferLocalVariableType_self_reference.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/UninitializedVariable_declared_in_fallthrough_group_negative.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/UninitializedVariable_field_named_before_switch_block_local_negative.java]

A Java constructor a plugin adds that names the fields it assigns MUST
be checked for the definite assignment of its class's blank `final`
instance fields as a constructor that runs the instance initializers and
then assigns exactly those fields, with each resulting J21001 or J21002
reported at the annotation the plugin names as the constructor's origin.

javac with Lombok 1.18.48 rejects
`@NoArgsConstructor class A { private final int a; }` with
`var.might.not.have.been.initialized` at the annotation, accepts it with
`force = true`, and rejects
`@AllArgsConstructor class X { private final int a; { a = 1; } }` with
`var.might.already.be.assigned` there, because the constructor Lombok
writes leaves `a` unassigned in the first and assigns it a second time
in the last.

## REQ-5869

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests:
  [tests/diagnostics/java/15-annotations/NonConstantAnnotationValue.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_constant_negative.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_local.java]

Each field Lombok's `@FieldNameConstants` generates MUST be a constant
variable whose value is the name of the field it stands for, so an
annotation element value that names one, as micronaut's `FooBean` line 9
does, reports no J15028 (JLS 4.12.4, 9.7.1).

## REQ-6000

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/lookup.test.ts,
  editors/vscode/test/release-assets.test.ts]

The Visual Studio Code extension MUST carry the exact version number of
the `vlie` release it bundles.

Using one shared version number ensures a user can immediately determine
which `vlie` server release an installed extension corresponds to.

## REQ-6018

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/manifest.test.ts,
  editors/vscode/test/lookup.test.ts,
  editors/vscode/test/version.test.ts,
  editors/vscode/test/server.test.ts]

When the Visual Studio Code extension discovers a server binary with an
incompatible or unavailable editor protocol, it MUST warn once and
continue discovery according to REQ-9968. Compatible server release
versions may differ from the extension's release version.

## REQ-6218

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Vlie MUST execute annotation-processor and compiler plugins (including
Lombok with `lombok.config`, MapStruct, Immutables, and Kotlin compiler
plugins) as sandboxed Rust WASI components (`wasm32-wasip2`) distributed
via versioned, SHA-256-pinned release artifacts with lockfile pinning,
offline caching, and declarative configuration in `.vlie.toml`.

## REQ-6219

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Vlie MUST discover and run repository-local Starlark rules from
`.vlie/rules/*.star` using declarative Rust-side pre-filter matchers,
full native-parity analysis and refactoring APIs, and a built-in
`vlie plugin test` runner.

## REQ-8893

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a `.star` rule file changes, the engine MUST reload it without a
restart.

## REQ-8894

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/model_api/starlark.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/rule_discovery.rs]

The engine MUST discover Starlark rules from the directories listed in
`[starlark].rule_dirs` of `.vlie.toml`.

## REQ-8895

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Starlark extension diagnostics MUST memoize and invalidate like native
diagnostics, with each `.star` file a Salsa input and each rule
evaluated in a tracked query that enforces the sandbox inside the query
boundary.

## REQ-8897

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The Starlark `ctx` object MUST expose a CST API (node kind, children,
text, range) and a semantic API (resolve, type of, references), and
report diagnostics through `ctx.report`.

## REQ-8900

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

At least one starter framework pack SHOULD ship with three or more rules
and gold fixtures.

## REQ-8901

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A Starlark rule's fix function SHOULD produce applicable edits through
`edit.replace()`, `edit.insert_before()`, and `edit.add_import()`,
offered alongside built-in `quickfix` code actions and stopped at a 50
ms limit.

## REQ-8903

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Detection, which produces a `Diagnostic`, MUST stay separate from
remediation, which produces a `TextEdit`.

## REQ-8810

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_config_file_inputs.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_durability.rs]

Code that an extension kind runs MUST read only the declaration and
semantic views the host passes it and the configuration files the host
reads for it, and MUST NOT reach the file system, network, clock,
random-number source, environment, or processes itself, whatever its
kind (Starlark rule, Starlark script, Starlark processor plugin, WASI
pack, or package). The configuration files the host reads for a plugin
are those its manifest names plus those their `config_import` lines name
(`REQ-1498`); the host reads each at most 64 KiB, refuses one whose
content is not the length it reports, and the plugin can pass the text
on only through a report message.

A plugin that can reach a resource outside its inputs on its own can
exfiltrate a developer's files and credentials from a repository the
developer only opened, so the host grants nothing the analysis does not
itself pass in.

## REQ-8811

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs]

Extension code MUST NOT read or change any state that outlives one call:
not a value an earlier call, another file, another workspace, or another
extension produced, and not the extension cache, the stub cache, or
another workspace's database.

Memoization keys on a call's inputs alone, so state carried between
calls makes one file's result depend on analysis order and lets one
workspace read another's.

## REQ-8812

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs]

Extension code MUST NOT load a second source file, module, or component
at run time, so the code the host admitted is the only code that runs.

## REQ-8813

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_rules.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/admission.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/semantic_imports.rs,
  tests/crates/vlie-script-execution-tests/tests/it/limits.rs,
  tests/crates/vlie-script-tests/tests/it/limits.rs,
  tests/crates/vlie-tests/tests/it/script_cli.rs]

Every extension call MUST run under limits on statements or fuel
(including loop iterations inside expressions), heap or linear memory,
call depth, entry-source size and expression depth, and output size,
with each limit counted deterministically, so a hostile or faulty
extension cannot starve the analysis of other files.

## REQ-8814

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/extensions.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/semantic_imports.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_discovery.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extension_durability.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/wasm_extensions.rs]

When extension code breaks a rule in REQ-8810 to REQ-8813, the host MUST
fail that call, discard its whole output, and report the failure to the
user as a diagnostic on the extension's own subject (a class for a
failed call, the extension itself for a failure while it loads), while
analysis of every other file and the output of every other extension
continue unchanged.

## REQ-8815

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-extension-abi-tests/tests/it/wit.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/semantic_imports.rs]

Every name, parameter, and member the host exposes to extension code
MUST be documented, and none MUST grant trust, start a build or sync, or
reach a resource outside the call's inputs.

## REQ-8816

- class: functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests:
  [tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/cache.rs,
  tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs]

An extension artifact that the host executes from a package, a download,
or a cache MUST match its pinned SHA-256 digest before it runs, and a
mismatch MUST refuse the artifact and report it, never run it.

A tampered package or cache entry otherwise runs with the host's own
privileges and defeats the sandbox before it starts.

## REQ-8817

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests:
  [tests/crates/vlie-extension-wasm-tests/tests/wasm_contracts/host.rs,
  tests/crates/vlie-extension-wasm-tests/tests/public_contract.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/wasm_extensions.rs]

A single `vlied` serving several workspaces MUST keep each workspace's
sources, configuration, extension inputs, and extension outputs apart,
so extension code analyzing one workspace cannot read, observe, or
change another's.

## REQ-8818

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: static

The extension threat model MUST name, for each rule it states, the
mechanism that enforces it and the test that checks it, and MUST name
each exposure the host accepts and how that exposure is bounded.
