---
id: SPC-0882
artifact: spec
status: live
revised: 2026-12-28
states:
  [
    REQ-6951,
    REQ-0901,
    REQ-0902,
    REQ-6000,
    REQ-6018,
    REQ-0904,
    REQ-0906,
    REQ-0907,
    REQ-0908,
    REQ-0909,
    REQ-0910,
    REQ-0911,
    REQ-0912,
    REQ-0913,
    REQ-0914,
    REQ-0915,
    REQ-0916,
    REQ-0917,
    REQ-0918,
    REQ-0919,
    REQ-0920,
    REQ-0921,
    REQ-0922,
    REQ-0923,
    REQ-0924,
    REQ-0925,
    REQ-0926,
    REQ-0927,
    REQ-0928,
    REQ-0930,
    REQ-0931,
    REQ-0932,
    REQ-0933,
    REQ-0756,
    REQ-9953,
    REQ-0797,
  ]
---

# Vlie Extension for Visual Studio Code

## Status

| Field                | Value                                                                                                                           |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented** (core VS Code client, language assets, trust gating, debug views, and CI tests)                                 |
| Owning paths         | `editors/vscode/` (`package.json`, `src/*.ts`, `scripts/*.ts`, `test/*.ts`), `grammars/`, `.github/workflows/editor-vscode.yml` |

## Scope

This specification defines the Visual Studio Code extension in
`editors/vscode/`: activation, server discovery and lifecycle,
contributed Java and Kotlin languages, settings schema synchronization,
workspace trust enforcement, library and debug document handling,
security boundaries, and failure paths. Server-side LSP behavior and the
client contract belong to `SPC-0880`. Release packaging and
Marketplace/Open VSX publishing belong to `SPC-0884`.

## Boundary

The extension is a thin TypeScript client (`engines.vscode: "^1.91.0"`)
over `vlie lsp` on stdio using `vscode-languageclient` 12. It holds no
Java or Kotlin analyzer, starts no JVM of its own, depends on no other
extension, and bundles no Java runtime, `.jar`, debugger, project
wizard, or build-task runner (REQ-0906, REQ-0926, REQ-0930). One `vlie`
language client per window serves Java and Kotlin from the server's
single unified semantic model (REQ-0901, REQ-0907, REQ-0910).

Keeping all analysis in `vlie lsp` ensures the extension cannot disagree
with the server and preserves identical answers across every editor
plugin. Using `vscode-languageclient` delegates dynamic registration,
work-done progress, and workspace configuration rather than maintaining
a hand-written LSP client.

Keeping `engines.vscode: "^1.91.0"` pins the extension runtime to VS
Code 1.91's Node.js 20.9 host (`esbuild --target=node20`), which holds
Mocha at 11 (Mocha 12 is ESM-only and cannot be `require`d by the 1.91
host), while TypeScript stays on 6.0 until `typescript-eslint` supports
TypeScript 7.0.

| Surface                        | Current implementation (`editors/vscode/package.json` and `src/`)                                                                                                                                                                                                                                                                                                                                                             |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Languages                      | `java` (`.java`, scope `source.java.vlie`) and `kotlin` (`.kt`, `.kts`, scope `source.kotlin.vlie`), with TextMate grammars and language configurations copied from `grammars/` (REQ-0917, REQ-0918, REQ-0931)                                                                                                                                                                                                                |
| Extension commands             | `vlie.restartServer`, `vlie.showOutput`, `vlie.version`, `vlie.openSettings`, `vlie.showSyntaxTree`, `vlie.showItemTree`, `vlie.showMetrics` (REQ-0901, REQ-0915, REQ-0925)                                                                                                                                                                                                                                                   |
| Server and middleware commands | `vlie.sync` is declared in `package.json` for Command Palette visibility while the language client registers server-advertised commands from `executeCommandProvider`; `executeCommand` middleware intercepts `vlie.sync` (trust and first-sync checks) and `vlie.showReferences` (editor references peek) without registering commands under server-owned names (REQ-0904, REQ-0915)                                         |
| Server settings                | Generated from `vlie lsp --settings-schema` (`schema/settings.schema.json`) into the `Vlie Server` configuration section at `resource` scope: `vlie.captureBuildDiagnostics`, `vlie.formatOnSave`, `vlie.inlayHints.lambdaReceivers`, `vlie.inlayHints.lambdaReturns`, `vlie.inlayHints.parameterNames`, `vlie.inlayHints.types`, `vlie.sync`, `vlie.syncEnvironmentFile`, `vlie.syncLoginShell`, `vlie.telemetry` (REQ-0911) |
| Extension settings             | Declared in the `Vlie` configuration section: `vlie.server.path`, `vlie.server.env`, `vlie.server.source`, `vlie.daemon.address`, `vlie.java.enabled`, `vlie.kotlin.enabled`, `vlie.trace.server`                                                                                                                                                                                                                             |
| Configuration defaults         | `editor.formatOnType: true` for `[java]` and `[kotlin]`                                                                                                                                                                                                                                                                                                                                                                       |
| Capabilities                   | `extensionKind: ["workspace"]`, `virtualWorkspaces.supported: false`, `untrustedWorkspaces.supported: "limited"` with `vlie.server.path`, `vlie.server.env`, `vlie.server.source`, `vlie.daemon.address`, and `vlie.sync` restricted (REQ-0914, REQ-0923, REQ-0924)                                                                                                                                                           |
| URI schemes                    | `vlie-lib:` for read-only library classes served by the server; `vlie-debug:` for read-only debug views (REQ-0916, REQ-0925)                                                                                                                                                                                                                                                                                                  |
| Output and status              | `Vlie` log output channel (`createOutputChannel("Vlie", { log: true })`) for server stderr and protocol traces, plus one `vlie.status` language status item for Java and Kotlin (REQ-0901, REQ-0932)                                                                                                                                                                                                                          |

## Behavior

### Activation and server lifecycle

- **Activation and single client:** The extension activates on
  `onLanguage:java` or `onLanguage:kotlin` (`package.json`) and starts
  one `LanguageClient` with id `vlie` per window speaking LSP 3.18
  (`src/extension.ts`, REQ-0901, REQ-0907, REQ-0910). With
  `extensionKind: ["workspace"]`, remote windows run the extension on
  the machine holding the workspace (REQ-0923).
- **Binary discovery:** `locateServer` (`src/server.ts`,
  `src/lookup.ts`) follows the trusted system-first resolution contract
  in `SPC-0880`, with the bundled pair at `<extensionPath>/server/` for
  the fallback. The client accepts a candidate with a sibling engine and
  compatible `version --json` inspection, or a proxy for a configured
  remote daemon. `vlie.server.source` selects the resolution mode and
  `vlie.daemon.address` selects the remote daemon, overriding
  `VLIE_DAEMON_ADDRESS` and `VLIE_DAEMON_ADDR` when non-empty and
  leaving the environment in charge when empty. Workspace values for
  both are restricted in Restricted Mode, along with `vlie.server.path`
  and `vlie.server.env`.

- **Process launch:** The extension spawns `<found> lsp` with no other
  flags over stdio (omitting `TransportKind.stdio`, which would inject
  `--stdio`), merging `vlie.server.env` over `process.env` via
  `serverEnv` (`src/extension.ts`, `src/server.ts`, REQ-0908, REQ-0909).
  `vlie.server.env` passes arbitrary string entries through unchecked
  because `SPC-0880`, not the extension, owns which variables the server
  reads. A bundled candidate sets `VLIE_BUNDLED_SERVER=1` in the launch
  environment to suppress the server release notice (`REQ-0797`).
- **Protocol check:** `src/protocol.ts` declares protocol range 2–14 and
  reads the custom feature lists. A skipped incompatible candidate
  produces one warning per session. A local initialize incompatibility
  retries the bundled pair in auto mode; an incompatible remote
  initialize result stops the client and reports a refusal (REQ-9968,
  REQ-6018).
- **Command handling:** The extension registers no command ID advertised
  by the server's `executeCommandProvider` (REQ-0915). `executeCommand`
  middleware (`src/references.ts`, `src/extension.ts`) intercepts
  `vlie.showReferences`, converts the protocol URI, position, and
  locations, and runs `editor.action.showReferences` locally without
  calling the server (REQ-0904).
- **Version display:** The extension writes its full server release
  version from `vlieVersion` to the Vlie output channel at activation.
  The **Vlie: Show Version** command and status detail display the
  initialized server release, source, and daemon state.
- **Output and status item:** `LanguageClient` leaves `stdioOptions` and
  `traceOutputChannel` unset so `vscode-languageclient`'s default stderr
  pipe writes every server stderr line into the single `Vlie` log output
  channel at `error` level (visible under every log level except `Off`,
  including crashes before `initialize` while `vlie.trace.server` is
  `off`) alongside `$/logTrace` (`REQ-0932`). `vlie.trace.server` binds
  automatically because the `LanguageClient` id is `vlie`. Stderr lines
  are never parsed to assign per-level severities because `SPC-0880`
  defines server stderr as unstructured plain text (`REQ-0906`) and
  panics carry no level. The server therefore sends each warning and
  error event once, typed, through `window/logMessage` (a
  `window/showMessage` notice also sends a `Warning` log message,
  because the client doesn't log the popup), which the client shows at
  the server's severity, and writes it to stderr only while no session
  is attached or the send fails; the `error` label that the client gives
  every stderr line thus appears only on startup failures, panics, and
  other unstructured output. The `vlie.status` language status item
  tracks `starting`, `indexing` (via `IndexingTracker` in
  `src/status.ts` watching `handleWorkDoneProgress` tokens whose title
  is `"Indexing"`), `ready`, `stopped`, and `failed` (`Vlie: Error`),
  and clicking it runs `vlie.showOutput` (REQ-0901). The **Vlie: Sync
  failed** error state shows the affected folder paths from
  `vlie/syncStatus` (SPC-0880). The extension ignores malformed sync
  status payloads. Choosing **Show Log** from a sync failure opens the
  Vlie output channel.
- **Crash handling:** The client's `closed` handler (`src/messages.ts`)
  returns `CloseAction.DoNotRestart` and reports an unexpected exit once
  with **Restart** and **Show Output** actions; the extension never
  auto-restarts a crashed server (REQ-0928). The `vlie lsp` bridge
  recovers daemon loss within the existing editor connection (SPC-0755).
  `vscode-languageclient`'s default handler auto-restarts up to four
  times in three minutes, hiding deterministic crashes behind a restart
  loop, so `CloseAction.DoNotRestart` surfaces an honest error once with
  a manual **Restart** action.

### Languages and grammars

- **Bundled language assets:** `scripts/assets.ts` copies the generated
  TextMate grammars (`syntaxes/java.tmLanguage.json`,
  `syntaxes/kotlin.tmLanguage.json`), language configurations
  (`language-configuration/java.json`,
  `language-configuration/kotlin.json`, mapping only `comments`,
  `brackets`, `autoClosingPairs`, and `surroundingPairs` with no
  `indentationRules` or `onEnterRules`), and third-party licenses from
  the monorepo's `grammars/` directory (REQ-0917, REQ-0918, REQ-0931).
  These generated files are committed so grammar updates are reviewable
  diffs and builds work offline, while CI runs
  `npm run assets -- --check` to prevent hand-edits or drift from
  `grammars/`.
- **Formatting:** No VS Code `indentationRules` or `onEnterRules` are
  shipped so indentation never diverges from the server's cross-editor
  `textDocument/onTypeFormatting`. `package.json` sets
  `editor.formatOnType: true` in `configurationDefaults` only for
  `[java]` and `[kotlin]` because VS Code disables it globally by
  default (users can override this per language). The extension performs
  no client-side formatting, enforced statically by `eslint.config.mjs`
  via `no-restricted-properties` banning
  `vscode.languages.registerDocumentFormattingEditProvider`,
  `registerDocumentRangeFormattingEditProvider`, and
  `registerOnTypeFormattingEditProvider` (REQ-0920). VS Code can request
  document formatting through `editor.formatOnSave` (REQ-0901).
  Independently, `vlie.formatOnSave` enables server edits in
  `textDocument/willSaveWaitUntil` and defaults to `false`.
- **Semantic highlighting:** the manifest contributes the Vlie token
  modifiers and their TextMate fallbacks (`SPC-0880`).
- **Per-language toggle:** `vlie.java.enabled` and `vlie.kotlin.enabled`
  (both default `true`) filter the client's `documentSelector` (covering
  both `file` and `vlie-lib` schemes). Changing either setting disposes
  the current `LanguageClient` and creates a new one
  (`src/extension.ts`), because `vscode-languageclient` reads
  `documentSelector` only at construction time. Disabling a language
  removes its LSP editor features while leaving its TextMate grammar,
  language configuration, and presence in the server's semantic model
  intact (REQ-0919).

### Settings and workspace trust

- **Schema synchronization:** `scripts/settings.ts` reads
  `schema/settings.schema.json` (refreshed via
  `vlie lsp --settings-schema`), writes every property into
  `package.json`'s `Vlie Server` configuration section at `resource`
  scope, and rejects collisions with extension-owned settings. CI runs
  `npm run settings -- --check` against the recorded schema (REQ-0911).
- **Restricted Mode and `initializationOptions.trusted`:**
  `package.json` declares `untrustedWorkspaces.supported: "limited"`
  rather than `false` because indexing reads files and the server skips
  untrusted workspace extensions, so keeping analysis active lets users
  navigate untrusted repositories safely (REQ-0792). On startup, the
  extension forwards `trusted: false` for an untrusted workspace as a
  restrictive trust declaration. A trusted workspace forwards
  `trusted: true` and telemetry only when the local inspection
  advertises those initialization options. A remote daemon determines
  features through initialize, with telemetry and affirmative trust
  omitted from the initial request (`REQ-0756`, `SPC-0880`).
  `restrictedConfigurations` restricts `vlie.server.path`,
  `vlie.server.env`, `vlie.server.source`, `vlie.daemon.address`, and
  `vlie.sync` so VS Code ignores workspace values while untrusted
  (REQ-0914). Client-side middleware remains active as defense-in-depth
  and handles the first-sync explanation: `adjustSettings`
  (`src/trust.ts`) rewrites `vlie.sync` to `"ask"` in
  `workspace/configuration` responses whenever the workspace is
  untrusted or the first-sync explanation has not been accepted
  (REQ-0912). Trust follows VS Code's whole-workspace trust model rather
  than per-folder trust in multi-root workspaces.
- **Sync gating in untrusted workspaces:** Running `vlie.sync` in an
  untrusted workspace is intercepted by `executeCommand` middleware and
  refused with a warning offering **Manage Workspace Trust** (REQ-0913).
  Server `window/showMessageRequest` sync prompts (matched by
  `isSyncPrompt` in `src/trust.ts` against the exact action titles
  `["Sync", "Not now"]` fixed in `SPC-0880` and guarded by the untrusted
  integration test against title drift) are answered with `null` and
  show one Restricted Mode notice per session (REQ-0912, REQ-0913).
- **Refactoring input:** `src/input.ts` declares
  `experimental.vlieInputRequest` and answers `vlie/inputRequest` with
  an input box that starts with the default and stays open when it loses
  focus; a dismissed box answers `null` (`SPC-0370`).
- **Granting trust:** When `onDidGrantWorkspaceTrust` fires
  (`src/extension.ts`), the extension stops and restarts the server
  whenever the server started in an untrusted session
  (`!started.trusted`, so the restarted server receives
  `initializationOptions.trusted: true`) or the newly effective
  `vlie.server.env` or non-empty `vlie.server.path` differs from what
  was launched; otherwise it sends `workspace/didChangeConfiguration` so
  the server re-pulls settings. Every server replacement (this one,
  `vlie.restartServer`, and the `vlie.java.enabled` or
  `vlie.kotlin.enabled` toggle) runs through one serialized
  `replaceClient` in `src/extension.ts`: it clears the current client,
  retires it with `retireClient` (`src/restart.ts`), and starts a new
  `LanguageClient`, so a retired client is never started again.
  `retireClient` first lets a start still in flight settle, then stops
  and disposes the client, and logs any failed start, stop (including a
  shutdown timeout), or dispose to the Vlie output channel without
  throwing, so the replacement always starts with the current `trusted`
  value and registers the server commands, including `vlie.sync`, again.
  The extension owns the state listener alongside its current client. It
  disposes the listener after retiring that client, including when
  shutdown or disposal fails, and also releases it on incompatible
  initialization and extension deactivation. The extension's session
  subscriptions do not retain retired clients. A server that ignores
  `shutdown` is killed by the client shortly after the stop rejects; the
  retired client's later state changes and exit are ignored, so they
  neither change the status item nor report a crash of the replacement
  (REQ-0928).
- **First-sync confirmation:** Before the first sync in a trusted
  workspace (`context.workspaceState` key `vlie.syncExplained`), the
  extension shows a modal confirmation (`SYNC_EXPLANATION` in
  `src/trust.ts`) explaining that a sync runs a JDK and the project's
  Maven or Gradle build, downloads dependencies into the build tool's
  cache, and may compile modules that are not yet built, and accepts the
  prompt only when the user selects **Sync** (REQ-0921). Until accepted,
  `adjustSettings` clamps `vlie.sync` to `"ask"`. The server's offer to
  sync a never-synced folder (`REQ-9953`) uses the same action titles,
  so the trust gate and this confirmation apply to it too. A
  confirmation that answers a server prompt shows the prompt's message,
  which names the folder, above the explanation, so each of several
  offers is decided on its own (`answerSyncPrompt` in `src/trust.ts`).
- **Telemetry:** Both `initializationOptions.telemetry` and
  `workspace/configuration` `vlie.telemetry` evaluate to `true` only
  when `vscode.env.isTelemetryEnabled` and `vlie.telemetry` are both
  `true` (`src/extension.ts`, `src/trust.ts`), respecting VS Code's
  global telemetry setting without teaching the server about VS Code.
  `vscode.env.onDidChangeTelemetryEnabled` immediately sends
  `workspace/didChangeConfiguration`. The extension collects no
  telemetry of its own and drops server `telemetry/event` notifications
  because no telemetry endpoint is defined (REQ-0922).

### Library documents and debug views

- **Library URIs (`vlie-lib:`):** `vscode-languageclient`'s built-in
  `workspace/textDocumentContent` feature serves `vlie-lib:` documents
  directly, so the extension registers no custom content provider for
  `vlie-lib:`. `documentSelector` includes
  `{ scheme: "vlie-lib", language }` for each enabled language so hover,
  go-to-definition, references, and other LSP features work inside
  read-only library classes served by the server (REQ-0916).
  `protocolUri` (`src/library.ts`) normalizes `vlie-lib:/...` back to
  `vlie-lib:///...` in `uriConverters.code2Protocol` because VS Code
  prints the empty authority away; the server accepts both spellings, so
  the conversion only serves servers that take the three-slash form
  alone.
- **Debug views (`vlie-debug:`):** `vlie-debug:` is owned exclusively by
  the extension. On `State.Running`, the extension reads
  `capabilities.experimental.vlie.requests` (`advertisedRequests` in
  `src/debug.ts`) and sets context keys `vlie.request.syntaxTree`,
  `vlie.request.itemTree`, and `vlie.request.metrics` so each debug
  command is offered only while the running server advertises its
  request (REQ-0925). Invoking a command sends the corresponding custom
  request (`vlie/syntaxTree`, `vlie/itemTree`, or `vlie/metrics`) and
  displays the response in a read-only `vlie-debug:` text document
  (`*.txt` with server tree text verbatim and unparsed, because
  `SPC-0880` defines those texts as human-readable snapshots whose shape
  follows server internals, or `metrics.json` as 2-space indented JSON),
  updating it in place on re-run. Read-only text documents are chosen
  over a webview or sidebar tree view so users can search, copy, and
  save snapshots for bug reports without parsing, and views
  intentionally capture point-in-time snapshots without live cursor
  tracking or auto-refresh on edits so debug views never consume the
  server's interactive editing budget on keystrokes. If a document tree
  request returns `null`, the command shows an information message
  naming the file, leaves any existing `vlie-debug:` view of that
  document untouched, and opens no empty tab, because an empty view
  would misread as an empty parsed tree in a bug report (REQ-0933).

### Installed package checks

The `end-to-end` job of `editor-vscode.yml` uses the local bundled
package and `@vscode/test-electron` to exercise the editor contract with
the real release server on Maven and Gradle fixtures, as specified by
SPC-0880. Each scenario uses a private daemon directory, clears
inherited daemon overrides, and attempts to stop that daemon after the
editor exits before deleting the installed package and workspace.
Cleanup attempts continue if shutdown fails, and all failures are
reported.

### Security

Vlie protects the user's machine from untrusted workspace content across
the extension, language server, CLI, and Starlark runtime against these
ranked threats:

1. **Build-script execution on sync (CLI and LSP):** Sync invokes a
   repository's `gradlew`, `mvnw`, or build scripts; the workspace-trust
   gate in `vlie_sync_dispatch::sync`, `sync_gradle`, `sync_maven`, and
   `ensure_model_current` enforces per-user trust (`trust.toml` outside
   every workspace, or explicit client trust such as
   `initializationOptions.trusted: true` from a trust-aware editor and
   the corpus harness) across every in-tree caller before starting any
   build process, refusing untrusted syncs immediately without prompting
   and with exit code `2` on the CLI (`REQ-0669`, `REQ-0756`,
   `REQ-0757`, `REQ-0913`).
2. **Repository-controlled Git configuration:** The workspace Git scope
   requires per-user workspace trust before invoking Git. Every
   invocation disables `core.fsmonitor` and optional locks. HEAD
   contents come from raw blobs through `git cat-file --batch`, without
   filter conversion.
3. **Agent-driven self-trust or extension trust escalation:** Granting
   and revoking trust (`vlie sync --trust`, `vlie trust --grant`,
   `vlie trust --revoke`) exist only as CLI verbs; the Starlark
   extension runtime (`vlie-extension-starlark`) exposes no trust-grant
   or trust-mutation capability (`REQ-0758`).
4. **Repository-controlled trust list location, nested clone, or symlink
   escape:** Any `trust.toml` path resolving inside the workspace (such
   as through a repository-supplied `XDG_CONFIG_HOME`) is ignored on
   lookup and rejected on grant, workspace roots are canonicalized with
   symbolic links followed before lookup so a link escaping a trusted
   root stays untrusted, and nested builds inherit outer trust only
   inside the trusted root and without crossing into a separate nested
   VCS root (`REQ-0758`).
5. **Workspace-chosen server binary:** Workspace values of
   `vlie.server.path`, `vlie.server.source`, and `vlie.daemon.address`
   are ignored in Restricted Mode (REQ-0914). Project pins and system
   discovery are disabled in untrusted workspaces (REQ-0756).
6. **Workspace-chosen environment variables:** Workspace values of
   `vlie.server.env` (for example `LD_PRELOAD`) are ignored in
   Restricted Mode (`REQ-0914`).

## Failure paths

The refusal lists individual searched locations and their inspection
failures.

| Condition                                          | Current behavior                                                                                                                                                                                                                                                    |
| -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| No candidate passes discovery                      | Logs and shows one error listing `vlie.server.path` (if set), the bundled path and each searched system location, and a link to `https://github.com/vlie-dev/vlie/releases/tag/v<version>` with **Open Release Page**; sets status item to `Vlie: Error` (REQ-0927) |
| Server does not complete shutdown during a restart | Logs the failure to the `Vlie` output channel, kills the old process, ignores its later exit, and starts one replacement client whose commands, including `vlie.sync`, are registered (REQ-0928)                                                                    |
| Server exits without `shutdown`                    | Sets status item to `Vlie: Error`, shows one error with **Restart** and **Show Output**, and never restarts automatically (REQ-0928)                                                                                                                                |
| Virtual workspace                                  | VS Code refuses activation and displays `virtualWorkspaces.description` explaining that Vlie reads files and build tools from disk (REQ-0924)                                                                                                                       |
| Sync requested in untrusted workspace              | Refused with **Manage Workspace Trust** action; server sync prompt receives `null` (REQ-0913)                                                                                                                                                                       |
| Debug request not advertised by server             | Command hidden via `when` context key set to `false` (REQ-0925)                                                                                                                                                                                                     |
| Tree request returns `null`                        | Shows an information message naming the file, leaves any existing `vlie-debug:` view untouched, and opens no document (REQ-0933)                                                                                                                                    |
| Server fails before `initialize`                   | Stderr appears in the `Vlie` log output channel and the exit is handled as a crash (REQ-0928, REQ-0932)                                                                                                                                                             |
| Incompatible protocol                              | One warning naming the skipped path and protocol; compatible fallback or refusal (REQ-9968, REQ-6018)                                                                                                                                                               |
