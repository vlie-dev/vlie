---
id: SPC-0100
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-9460,
    REQ-9461,
    REQ-0305,
    REQ-1000,
    REQ-1001,
    REQ-1002,
    REQ-1003,
    REQ-1004,
    REQ-1005,
    REQ-1006,
    REQ-1007,
    REQ-1008,
    REQ-1009,
    REQ-1010,
    REQ-1011,
    REQ-1012,
    REQ-1013,
    REQ-1475,
    REQ-1476,
    REQ-1477,
    REQ-1478,
    REQ-1479,
    REQ-1480,
    REQ-1481,
    REQ-1482,
    REQ-1483,
    REQ-3509,
    REQ-9891,
    REQ-9910,
    REQ-6213,
    REQ-6222,
  ]
---

# Vlie architecture: layers, crates, and the analysis pipeline

## Status

| Dimension            | Current state                                                                                                                                                                                                                                                                                                         |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented** — core analysis engine, LMDB persistent store, document-IR formatter, service layer, CLI (`check`, `def`, `type-def`, `impls`, `refs`, `hierarchy`, `symbols`, `outline`, `hover`, `type-at`, `fmt`, `rename`, `sync`, `doctor`, `agent`, `lsp`, `version`), LSP 3.18.0 server, and MCP stdio adapter |
| Owning crates        | Workspace root `vlie` (`src/`), 180 member crates grouped under `crates/<group>/` (`base`, `syntax`, `workspace`, `frontend`, `infer`, `analysis`, `ide`, `ext`, `app`, `tools`), and 69 test crates under `tests/crates/`                                                                                            |

## Scope

This is the parent specification for Vlie as a whole: its architecture
layers, the crates that implement them, the permitted dependency
directions between layers, the end-to-end path from a file change to a
diagnostic or editor response, and the platform invariants every child
specification inherits. Detailed contracts for individual subsystems
live in their respective child specifications.

Child specification areas:

- **Daemon transport**: Per-user local endpoints, wire protocol, client
  path mapping and workspace root authorization
  ([SPC-0755](SPC-0755-daemon.md)).

- **Core infrastructure**: Salsa query database (`SPC-0110`),
  invalidation firewall and cache policy (`SPC-0120`), multi-file
  analysis driver (`SPC-0130`), VFS and change pipeline (`SPC-0140`),
  workspace bootstrap (`SPC-0150`), project model and `vlie sync`
  (`SPC-0160`), library stub disk cache and incremental reparse
  (`SPC-0170`), persistent LMDB store (`SPC-0175`), and target language
  versions (`SPC-0180`).
- **Frontend and analysis**: Parsing pipeline contract (`SPC-0190`),
  semantic error recovery and diagnostic emission (`SPC-0200`), Kotlin
  semantic front-end layers (`SPC-0210`), Kotlin scripts (`SPC-0215`),
  diagnostic model and phase ownership (`SPC-0230`), diagnostic
  composition (`SPC-0240`), and linting (`SPC-0250`).
- **Service layer, LSP, and IDE features**: Service layer (`SPC-0220`),
  LSP server and delivery/workspace/command sub-specs
  (`SPC-0260`–`SPC-0268`), symbol index (`SPC-0270`), navigation,
  document structure, inline values, and colors (`SPC-0280`–`SPC-0286`),
  find references (`SPC-0290`), completion (`SPC-0300`), hover and
  signature help (`SPC-0310`), semantic tokens (`SPC-0320`), Starlark
  extension engine (`SPC-0330`), formatter (`SPC-0340`), refactoring
  transactions (`SPC-0350`), rename (`SPC-0360`), and `quickfix` code
  actions and code actions (`SPC-0370`).

## Boundary

Vlie is two native Rust binaries with no runtime dependencies such as a
JVM (`REQ-1475`): the thin client `vlie` and the engine `vlied` it runs
from its own directory (`REQ-6222`, `SPC-0750`). It consumes project
metadata (`.vlie/project.json`, `.vlie.toml`), Java and Kotlin source
files, JARs, `.class` directories, and JDK images (`jimage`, `ct.sym`,
`rt.jar`), and exposes these interfaces over one engine:

| Interface | Consumer          | Purpose                                                                                                                                                                                                                                                                                     |
| --------- | ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| CLI       | CI and automation | Deterministic checking (`text`, `compact`, `json`, `sarif`, `agent`, `github`, `gitlab`), semantic navigation, formatting (`fmt`), single-fix preview/apply (`fix`), semantic rename (`rename`), build sync, workspace setup reporting (`doctor`), scripts (`run`, `eval`), LSP entry point |
| LSP       | Editors           | LSP 3.18.0 over stdio: navigation, completion, formatting, diagnostics, refactoring, semantic tokens                                                                                                                                                                                        |
| MCP       | Agent clients     | Stdio protocol serving one evaluation tool and the Vlie API resource (`SPC-0750`)                                                                                                                                                                                                           |

The `vlie` command line (`src/cli.rs`) exposes `sync`, `init`, `trust`,
`doctor`, `daemon`, `agent`, `check`, `def`, `type-def`, `impls`,
`refs`, `hierarchy`, `symbols`, `outline`, `hover`, `type-at`, `fmt`,
`fix`, `rename`, `run`, `eval`, `lsp` (including `--settings-schema`),
`version`, and the hidden `mcp`, `bench workspace` and `bench query`
commands. `vlie` answers help and `version` itself. Its JSON version
response probes the matching sibling engine for the editor protocol and
feature lists and inspects daemon state without starting one (SPC-0750).
`agent` manages agent configuration and skills locally. Its opt-in
post-edit hook delegates a bounded, sync-free disk check to the daemon.
It sends `check`, `def`, `type-def`, `impls`, `refs`, `hierarchy`,
`symbols`, `outline`, `hover`, `type-at`, `run`, `eval`, `fmt`, `fix`,
`sync`, `trust`, `lsp`, `mcp`, and `bench query` to a background
`vlied`, one per user and build, which it starts on demand and which
exits when idle, under operating system memory pressure on Linux and
macOS once no client is connected, or after an explicit stop drains
calls ([SPC-0755](SPC-0755-daemon.md)). The client also handles explicit
daemon startup and sends administration requests for inspection,
eviction, GC, and shutdown over the local channel. Its LSP bridge
restores editor buffers and session state when the daemon connection is
lost. Other engine commands, and any engine command the caller keeps
from the daemon, run as `vlied --oneshot`.

Vlie is not an IDE, a build system, an AI agent, an editor replacement,
or a compiler: it does not generate bytecode (`REQ-1480`), does not
execute annotation processors (`REQ-1481`), and does not replace Gradle
or Maven (`REQ-1483`).

### Layers and permitted dependencies

Dependencies flow downward only: a crate never depends on a crate in a
layer above it (`REQ-1000`). HIR code never depends on service APIs
(`REQ-1001`), and parser code never depends on the LSP (`REQ-1002`).
Every change keeps the parser, HIR, semantic, LSP, and Starlark
boundaries intact (`REQ-0305`).

Contributors may rewrite freely inside a crate when the design demands
it, but keep the parser, HIR, semantic, LSP, and Starlark boundaries
intact even when blurring one would produce a smaller diff. When a
defect shows that a boundary itself is drawn in the wrong place, redraw
the boundary through the method's design step and update this
specification with the code rather than working around it.

In-process daemon calls share the daemon's bounded analysis scheduler in
`vlie-runtime::scheduler` and one async runtime. Interactive, batch and
background admission is defined in `SPC-0755` and `SPC-0260`.

### Ports and adapters

Vlie adopts **selective ports and adapters**: outside-system boundaries
are isolated behind small traits while internal analysis, inference, and
syntax layers use direct static dispatch and concrete data structures.

Three architectural options govern this boundary:

| Option                                | Boundary style                                                                                                                      | Trade-off                                                                                                                                                                    |
| ------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Direct calls everywhere               | Core crates call `std::fs`, `std::process::Command`, `ureq`, LMDB, and extension runtimes directly                                  | Zero indirection, but core crates pull heavy I/O dependencies and unit tests require live filesystems, sockets, or subprocesses                                              |
| Universal hexagonal ports             | Every layer boundary (parser, HIR, resolve, infer, analysis) communicates through abstract port traits                              | Maximum theoretical substitutability, but adds trait boilerplate and dynamic dispatch or pervasive generics across hot compiler queries                                      |
| Selective ports and adapters (chosen) | Only outside-system boundaries cross a port trait; internal engine layers use concrete Salsa queries and zero-`dyn` static dispatch | Keeps hot inference and analysis paths monomorphic and stack-friendly while isolating every OS, store, network, clock, archive, and runtime dependency for fast unit testing |

Chosen outside-system ports, their production adapters, and their shared
in-memory test substitutes in `tests/crates/vlie-test-mocks/`:

| Port trait                      | Owning crate                     | Production adapter                                                                                   | Shared test substitute      |
| ------------------------------- | -------------------------------- | ---------------------------------------------------------------------------------------------------- | --------------------------- |
| `TextLoader`                    | `vlie-salsa`                     | `DiskTextLoader` (`vlie-workspace` over `vlie-vfs::DiskTextSource`)                                  | `MemoryTextLoader`          |
| `PersistedReader`               | `vlie-salsa`                     | `CheckoutReader` (`vlie-item-tree` over `vlie-store::Store`)                                         | `MemoryPersistedReader`     |
| `ExtensionHost`                 | `vlie-extension-abi`             | `StarlarkHost` (`vlie-extension-starlark`), `WasmHost` (`vlie-extension-wasm`)                       | `MockExtensionHost`         |
| `ProcessRunner`                 | `vlie-core`                      | `OsProcessRunner` (`vlie-core`), `TimedProcessRunner` and `TimedLoginShellRunner` (`vlie-sync-core`) | `MockProcessRunner`         |
| `WorkspaceSource`               | `vlie-project-model`             | `DiskWorkspaceSource`                                                                                | `MemoryWorkspaceSource`     |
| `CanonicalPathSource`           | `vlie-core`                      | `DiskCanonicalPathSource`                                                                            | `MemoryWorkspaceSource`     |
| `PathIdentitySource`            | `vlie-project-model`             | `DiskPathIdentitySource`                                                                             | `MemoryWorkspaceSource`     |
| `RepositorySource`              | `vlie-project-model`             | `DiskWorkspaceSource`                                                                                | `MemoryWorkspaceSource`     |
| `FingerprintSource`             | `vlie-project-model`             | `DiskFingerprintSource`                                                                              | `MemoryFingerprintSource`   |
| `TrustStore`                    | `vlie-project-model`             | `DiskTrustStore`                                                                                     | `MemoryTrustStore`          |
| `ModelFileStore`                | `vlie-project-model`             | `DiskModelFileStore`                                                                                 | `MemoryModelFileStore`      |
| `CacheDirectorySource`          | `vlie-sync-core`                 | `DiskCacheDirectorySource`                                                                           | `MemoryCacheDirectories`    |
| `TemplateCacheSource`           | `vlie-sync-core`                 | `DiskTemplateCache`                                                                                  | `MemoryTemplateCache`       |
| `CaptureExchangeSource`         | `vlie-sync-core`                 | `DiskCaptureExchange`                                                                                | `MemoryCaptureExchange`     |
| `CaptureCollectionSource`       | `vlie-sync-core`                 | `DiskCaptureCollection`                                                                              | `MemoryCaptureCollection`   |
| `LauncherLookup`                | `vlie-sync-core`                 | `DiskLauncherLookup`                                                                                 | `MemoryLauncherLookup`      |
| `BazelArtifactSource`           | `vlie-sync-bazel`                | `DiskBazelArtifactSource`                                                                            | `MemoryWorkspaceSource`     |
| `EditorConfigSource`            | `vlie-project-model`             | `WorkspaceEditorConfigSource`                                                                        | `MemoryEditorConfigSource`  |
| `BuildDiscoverySource`          | `vlie-sync-inputs`               | `DiskBuildDiscoverySource`                                                                           | `MemoryWorkspaceSource`     |
| `BuildSnapshotSource`           | `vlie-sync-inputs`               | `DiskBuildSnapshotSource`                                                                            | `MemoryBuildSnapshotSource` |
| `WrapperSource`                 | `vlie-sync-core`                 | `DiskWrapperSource`                                                                                  | `MemoryWorkspaceSource`     |
| `ClasspathSource`               | `vlie-sync-core`                 | `DiskClasspathSource`                                                                                | `MemoryClasspathSource`     |
| `SyncAttemptStore`              | `vlie-sync-core`                 | `DiskSyncAttemptStore`                                                                               | `MemorySyncAttemptStore`    |
| `SyncBackend`                   | `vlie-sync-core`                 | `FullSyncBackend` and `ProcessSyncBackend` (`vlie-sync-dispatch`)                                    | `MockSyncBackend`           |
| `ReleaseTransport`              | `vlie-release-check`             | `UreqReleaseTransport` (`vlie-release-check`)                                                        | `MockReleaseTransport`      |
| `Clock`                         | `vlie-release-check`             | `SystemClock` (`vlie-release-check`)                                                                 | `FakeClock`                 |
| `PathProbe`                     | `vlie-compiler-options`          | `OsPathProbe` (`vlie-runtime`)                                                                       | `MockPathProbe`             |
| `CostLedger`                    | `vlie-analysis`                  | `StoreCosts` (`vlied-check`)                                                                         | `MemoryCostLedger`          |
| `LibrarySourceReader`           | `vlie-ide-declaration-rendering` | `ZipLibrarySourceReader` (`vlie-ide-declaration-rendering`, via `SourceArchive`)                     | `MemoryLibrarySourceReader` |
| `Analysis`                      | `vlie-script-execution`          | `CheckAnalysis` (`vlied-script-commands`)                                                            | `MemoryScriptAnalysis`      |
| `EvalHost`                      | `vlie-mcp`                       | `ScriptHost` (`vlied`)                                                                               | `MockEvalHost`              |
| `DiskStageSource`               | `vlie-vfs`                       | `DiskReader`                                                                                         | `MemoryDiskStageSource`     |
| `WatchFactory` / `WatchBackend` | `vlie-vfs`                       | Native notify factory and watcher                                                                    | `MemoryWatchFactory`        |
| `TransactionStorage`            | `vlie-workspace-writes`          | `NativeTransactionStorage`                                                                           | `ScriptedFault`             |

`ProcessRequest` describes inherited environment removals as well as
additional variables. `ProcessRunner` supports optional piped input; the
native adapter captures both output streams and preserves a failing
child's stderr when it closes its input early. Git source scopes and
workspace dirty checks invoke Git through this port. The project-model
`git_read_request` function binds both callers to the discovered
worktree and removes inherited repository selectors. The paired process
contract exercises empty and binary input, both output streams,
inherited environment removal and override, and a failing child that
returns before consuming its input. The probe is an executable in the
companion test crate that reports its exit status through `ExitCode`.

Paired contract tests in
`tests/crates/vlie-test-mocks-tests/tests/it/ports.rs` and owner
companion test crates exercise substitutes and production adapters
against the same trait contract. Automated checks in
`tests/crates/vlie-testsuite/tests/it/port_boundaries.rs` fail whenever
a core crate links an outside-system adapter (`ureq`, `vlie-config`,
`vlie-store` in `vlie-analysis*`, `gix-index` in `vlie-workspace`,
concrete extension runtimes in core engine layers, or `vlie-script` in
`vlie-mcp`), bypasses `LibrarySourceReader` or `ProcessRunner` in
`vlie-ide-declaration-rendering` or `vlie-sync-core`, or invokes
`std::process::Command`, `ureq::`, or `std::fs::` past a port.

The workspace dependency graph flows strictly downward across ten
grouped directories under `crates/` plus root `vlie` (omitting
`crates/tools/` and `tests/crates/`):

```mermaid
graph TD
  CLI["root: vlie"]
  AGENT["crates/app: vlie-agent-setup"]
  APP["crates/app: vlied, vlied-engine, vlied-check, vlied-navigation, vlied-watch, vlied-edit-commands, vlied-script-commands, vlied-format, vlied-logging, vlied-transport, vlied-output, vlie-lsp*, vlie-mcp"]
  EXT["crates/ext: vlie-script, vlie-extension-starlark, vlie-extension-wasm, vlie-extension-abi"]
  IDE["crates/ide: vlie-ide-*"]
  ANA["crates/analysis: vlie-analysis*, vlie-cfg-*"]
  INF["crates/infer: vlie-inference-*, vlie-type-*"]
  FRT["crates/frontend: name resolution, HIR, declarations, type model, binary library owners"]
  WSP["crates/workspace: vlie-workspace*, vlie-project-model, vlie-sync-*, vlie-vfs"]
  SYN["crates/syntax: vlie-parse-queries, vlie-parser-*, vlie-ast-*, vlie-lexing, vlie-syntax*, vlie-documentation-comment, vlie-format-document, vlie-formatter"]
  BAS["crates/base: vlie-runtime, vlie-salsa, vlie-store, vlie-compiler-options, vlie-diagnostics, vlie-core, vlie-config, vlie-ipc, vlie-release-check"]

  CLI --> BAS
  CLI --> AGENT
  AGENT --> BAS
  APP --> CLI
  APP --> EXT
  APP --> IDE
  APP --> WSP
  APP --> ANA
  EXT --> IDE
  EXT --> FRT
  EXT --> BAS
  IDE --> ANA
  IDE --> FRT
  IDE --> SYN
  IDE --> BAS
  ANA --> INF
  ANA --> FRT
  INF --> FRT
  FRT --> SYN
  FRT --> WSP
  FRT --> BAS
  WSP --> EXT
  WSP --> BAS
  SYN --> BAS
```

Key structural properties of the workspace graph:

- The root `vlie` package links `vlie-config`, `vlie-ipc`,
  `vlie-release-check`, and `vlie-agent-setup`, so `cargo tree -p vlie`
  lists no analysis or compiler crate (`REQ-6222`). `vlied` depends on
  `vlie`'s library for the shared command line, and `vlie` runs `vlied`
  as a sibling program, never as a dependency.
- Shipped binaries (`vlie` and `vlied`) never depend transitively on any
  crate under `crates/tools/` or `tests/crates/`, nor enable any
  `test-utils` feature — including optional dependencies enabled through
  default or transitive features (enforced by
  `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`).
- `vlie-vfs` and `vlie-project-model` never depend on `vlie-salsa`;
  `vlie-workspace` bridges them into `vlie-salsa` (`SPC-0150`), while
  `vlie-workspace-git` isolates `gix-index` and
  `vlie-workspace-extensions` isolates concrete Starlark and WebAssembly
  hosts.
- `vlie-extension-abi` depends only on `vlie-core` among workspace
  crates, and its dependency tree holds no `starlark`, `wasmtime`,
  `salsa`, or `rowan`. `vlie-extension-starlark` and
  `vlie-extension-wasm` sit behind `ExtensionHost`, so
  `vlie-declaration-index`, `vlie-declarations-kotlin`,
  `vlie-extension-declarations`, and `vlie-inference-bodies` depend on
  neither runtime.
- `vlie-formatter`, `vlie-format-document`, and all syntax
  implementation crates (`vlie-lexing`, `vlie-syntax*`,
  `vlie-parser-java`, `vlie-parser-kotlin`, `vlie-ast-*`,
  `vlie-documentation-comment`) are Salsa-free; `vlie-parse-queries`
  alone adds the tracked Salsa parse queries (`SPC-0110`, `SPC-0340`).
- `vlie-script` sits above the IDE owner crates, `vlie-workspace`, and
  `vlie-analysis`, and below `vlied`. `vlie-mcp` has no direct analysis
  or script dependency; `vlied` connects them through `EvalHost`.
- A small, bounded set of link-time `inventory` hooks decouples lower
  crates from cold-path higher query implementations without creating
  crate cycles: `vlie-declaration-index` (`DeclarationResolver`,
  `KotlinDefPort`, and `SourceDeclarationsPort`), `vlie-hir-model`
  (`InnerMethodResolver`), `vlie-inference-interface`
  (`BodyInferenceProvider`), and `vlie-inference-context`
  (`LoweringInferenceProvider`, `CallbackThrownProvider`,
  `SamSignatureProvider`, and `ResolveHooksProvider`). Each registry is
  cached once in `OnceLock`. Hot-path expression walking, condition
  narrowing, Kotlin overload target checking, and SAM subtyping never
  cross a link-time registry: the walk uses static monomorphic
  `<Walk: ExprWalk<'db>>` dispatch and direct calls inside
  `vlie-type-relations`.

### Workspace crates

The root `vlie` crate owns the shared logging filter (`src/logging.rs`).
The engine installs its process subscriber in
`crates/app/vlied-logging/src/logging.rs`; the thin client installs its
own subscriber for locally executed commands. Both select the stderr log
formatter from the global `--log-format` option, with human-readable
records by default and structured line-delimited JSON on request.
Per-file query stage spans and completion events use the shared debug
target `vlie_analysis::stage` (`SPC-0830`), with the driver carrying
tracing context to its workers (`SPC-0130`).

The workspace comprises root `vlie`, 180 member crates grouped in ten
directories under `crates/<group>/`, and 69 test crates under
`tests/crates/`. A plain `cargo build` builds `vlie` and `vlied`
together (`default-members`).

#### Root and `crates/base/`

| Crate                   | Purpose                                                                                                             |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `vlie` (root)           | Thin client, shared CLI argument parser, daemon relay, logging, terminal helpers, and build identity.               |
| `vlie-compiler-options` | Pure javac and kotlinc option parsers with injectable PathProbe checks.                                             |
| `vlie-config`           | Per-user configuration directory, daemon schema, defaults, and shared build argument validation (SPC-0770).         |
| `vlie-core`             | Pure foundational types, FileId, ContentHash, Language, language versions, JLS character tables, and ProcessRunner. |
| `vlie-diagnostics`      | Diagnostic model, diagnostics! descriptor registry, severity rules, globs, compiler key map, and baselines.         |
| `vlie-ipc`              | Per-user local daemon endpoints, wire protocol (SPC-0755), and JSON-RPC framing (SPC-0260).                         |
| `vlie-release-check`    | User-scoped release notice worker with injectable ReleaseTransport and Clock ports (SPC-0884).                      |
| `vlie-runtime`          | Process scheduler, async context, cancellation handles, confined filesystem, telemetry counters, and OsPathProbe.   |
| `vlie-salsa`            | VlieDatabase, Db trait, Salsa inputs, interned IDs, AvailabilityLevel, and TestDb behind test-utils.                |
| `vlie-store`            | Workspace and shared library LMDB environments (heed) with versioned rkyv tables and PersistedReader (SPC-0175).    |

#### `crates/syntax/`

| Crate                        | Purpose                                                                                                    |
| ---------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `vlie-ast-java`              | Salsa-free generated typed Java AST wrappers and builders.                                                 |
| `vlie-ast-kotlin`            | Salsa-free generated typed Kotlin AST wrappers and builders.                                               |
| `vlie-documentation-comment` | Salsa-free structured Javadoc and KDoc documentation comment parser.                                       |
| `vlie-format-document`       | Language-independent formatting document IR and layout printer.                                            |
| `vlie-formatter`             | Salsa-free Java/Kotlin CST formatting, comment attachment, ranges, and canonical import layout (SPC-0340). |
| `vlie-lexing`                | Java and Kotlin lexers, incremental token snapshots, lexer faults, and source-text edits.                  |
| `vlie-parse-queries`         | Tracked full/diet parse and incremental reparse queries.                                                   |
| `vlie-parser-java`           | Salsa-free lossless recursive-descent Java CST parser.                                                     |
| `vlie-parser-kotlin`         | Salsa-free lossless recursive-descent Kotlin CST parser.                                                   |
| `vlie-syntax`                | Salsa-free event parser core, line index, binary-search positioning, and syntax-check framework.           |
| `vlie-syntax-check-java`     | Salsa-free Java CST syntax and version-gate validation checks.                                             |
| `vlie-syntax-check-kotlin`   | Salsa-free Kotlin CST syntax and version-gate validation checks.                                           |
| `vlie-syntax-kind`           | Salsa-free SyntaxKind taxonomy and token classification for Java and Kotlin.                               |

#### `crates/workspace/`

| Crate                       | Purpose                                                                                                                             |
| --------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-project-model`        | .vlie/project.json schema, .vlie.toml configuration loading, workspace trust, and convention detection (SPC-0160).                  |
| `vlie-sync-bazel`           | Bazel build-system sync backend, aspect runner, and aquery parser.                                                                  |
| `vlie-sync-core`            | Shared build-sync runtime, classpath resolution, capture kit, and nested build merging.                                             |
| `vlie-sync-dispatch`        | Build-system sync dispatch and project access.                                                                                      |
| `vlie-sync-gradle`          | Gradle build-system sync backend and bundled init script.                                                                           |
| `vlie-sync-inputs`          | Build input discovery, content snapshots, and model freshness checks.                                                               |
| `vlie-sync-maven`           | Maven build-system sync backend, effective POM parser, and reactor resolution.                                                      |
| `vlie-vfs`                  | Canonical file interning, editor overlays, encoding decode, TextLoader / DiskReader, native watcher, and ChangePipeline (SPC-0140). |
| `vlie-workspace`            | Workspace bootstrap, layout placement, VFS-to-Salsa application, and source loading.                                                |
| `vlie-workspace-extensions` | Composite Starlark/WebAssembly extension host wiring, rule file discovery, and script discovery.                                    |
| `vlie-workspace-git`        | Git worktree delta, Git source scopes, read-only ref overlays, and sibling worktree attach (gix-index).                             |
| `vlie-workspace-writes`     | Atomic workspace write transactions, recovery, and dirty-path checks.                                                               |

#### `crates/frontend/`

| Crate                         | Purpose                                                                                                              |
| ----------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `vlie-binary-archives`        | Binary archive, JDK image, KLIB, and module descriptor readers.                                                      |
| `vlie-binary-declarations`    | Owned JVM and Kotlin binary declaration records and type models.                                                     |
| `vlie-class-file`             | Class-file decoding, JVM signatures, and reference extraction.                                                       |
| `vlie-constant-evaluation`    | Pure Java and Kotlin constant value evaluation and intrinsics.                                                       |
| `vlie-declaration-resolution` | Import maps, declaration hierarchies, written receiver and type resolution, visibility, and inherited member lookup. |
| `vlie-declaration-index`      | Declaration providers, tracked scoped queries, canonicalization, and Java source nullability.                        |
| `vlie-declaration-types`      | Owned declaration type and member records, contracts, and pure type projections.                                     |
| `vlie-declaration-visibility` | Compilation and module visibility, source path ranking, archive views, and JPMS export scope.                        |
| `vlie-declarations-kotlin`    | Kotlin type aliases, expanded alias types, JVM projection, expect/actual index, and override visibility.             |
| `vlie-extension-declarations` | Runtime-neutral ExtensionHost declaration adapter, API model, and Kotlin serialization synthesis.                    |
| `vlie-hir-lower-java`         | Java CST-to-HIR lowering, field initialization, detached expression lowering, and syntax site recording.             |
| `vlie-hir-lower-kotlin`       | Kotlin CST-to-HIR lowering, class initialization parts, detached lowering, and syntax site recording.                |
| `vlie-hir-model`              | Owned HIR arenas, scopes, source maps, and lowering context.                                                         |
| `vlie-hir-queries`            | Tracked HIR lowering and body queries, flow analysis, contracts, and inference fact tables.                          |
| `vlie-item-tree`              | Per-file ItemTree data model, CST collector, queries, and persistent index.                                          |
| `vlie-library-index`          | Tracked library indexes, archive lookup, cache lifecycle, and prefetch.                                              |
| `vlie-metadata-kotlin`        | Kotlin metadata decoding, reconciliation, built-in declarations, module mappings, and name decoding.                 |
| `vlie-name-completion`        | Visible-name enumeration, candidate names, and completion query capacity.                                            |
| `vlie-name-resolution`        | Body lexical name lookup, capture scopes, flow-sensitive Java scope completion, and query-aware constants.           |
| `vlie-source-index`           | Source word filters, declaration tokens, subtype edges, and source-path diagnostics.                                 |
| `vlie-statement-flow`         | Java statement normal-completion graph traversal.                                                                    |
| `vlie-type-model`             | Interned type representation, nullability, and mapped Java/Kotlin type conversions.                                  |
| `vlie-workspace-type-index`   | Raw workspace type lookup, Kotlin file facades, and source callable tables.                                          |

#### `crates/infer/`

| Crate                                        | Purpose                                                                                                                                            |
| -------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-inference-bodies`                      | Tracked body inference, inference diagnostics, and cyclic body queries.                                                                            |
| `vlie-inference-constraints`                 | Shared constraint solving sessions, bounds, forks, substitution, and constraint reduction.                                                         |
| `vlie-inference-branch-coverage`             | Type-dependent branch coverage and exhaustiveness of Java switch and Kotlin when expressions.                                                      |
| `vlie-inference-call-completion`             | Call result and argument completion, postponed callback scheduling, receiver and function-value dispatch, and Java generic invocation attribution. |
| `vlie-inference-call-selection`              | Call applicability and overload selection, retained argument facts, smartcast selection, diagnostics, and delegate operator selection.             |
| `vlie-inference-call-snapshots`              | Speculative call inference state snapshots, rollback, and clearing recorded call results.                                                          |
| `vlie-inference-callback-attribution`        | Lambda and method-reference target attribution, callback compatibility, implicit parameters, and functional throws clauses.                        |
| `vlie-inference-candidate-mapping`           | Mapping callable, extension, constructor and property-invoke candidates to arguments and receivers in Java and Kotlin.                             |
| `vlie-inference-candidate-preparation`       | Candidate preparation and diagnostics, receiver and property lookup, and argument binding across Java and Kotlin.                                  |
| `vlie-inference-contract-attribution-kotlin` | Kotlin contract effects and stable places for flow narrowing.                                                                                      |
| `vlie-inference-expression-disambiguation`   | Callable-reference matching, argument and pattern attribution, path and field resolution, and qualified invocation candidate disambiguation.       |
| `vlie-inference-flow-attribution`            | Flow narrowing, contract effects, equality, assignment and loop invalidation, and smart-cast attribution in Java and Kotlin.                       |
| `vlie-inference-functional`                  | Functional-interface and callable-value applicability, method reference targets, and lambda argument constraints.                                  |
| `vlie-inference-invocation-checks`           | Invocation applicability and argument diagnostics, constructor selection, and receiver nullability checks.                                         |
| `vlie-inference-member-attribution`          | Class, field and member type resolution, implicit receivers, property cycles, and callable receiver attribution.                                   |
| `vlie-inference-operand-attribution`         | Numeric, conditional, assignment annotation, and switch case operand attribution.                                                                  |
| `vlie-inference-receiver-constraints`        | Receiver call constraints, convention receiver types, and extension receiver compatibility.                                                        |
| `vlie-inference-type-lookup`                 | Type lookup in a body scope, enclosing classes and local property declarations.                                                                    |
| `vlie-inference-constraints-java`            | Java constraint solving policy and JLS applicability reductions.                                                                                   |
| `vlie-inference-constraints-kotlin`          | Kotlin constraint solving policy, readiness, completion modes, capture approximation, and bounds checks.                                           |
| `vlie-inference-context`                     | Per-body inference state, type and resolution tables, worklist, walker interface, and postponed lambda constraint store.                           |
| `vlie-inference-dataframe-kotlin`            | Kotlin DataFrame compiler plugin schema inference and generated column property lookup.                                                            |
| `vlie-inference-diagnostics`                 | Post-walk diagnostic passes: checked exceptions, lints, deprecation, switch labels, DSL scopes, final fields, and guards.                          |
| `vlie-inference-expressions`                 | Expression and statement attribution for operators, assignments, calls, delegates, parameters, and literals.                                       |
| `vlie-inference-flow-facts`                  | Persistent control-flow facts, narrowing, aliases, graph edges, and joins.                                                                         |
| `vlie-inference-interface`                   | Cold-path body-inference provider registration and shared inference work accounting.                                                               |
| `vlie-inference-lowering-facts`              | Opt-in per-body lowering facts extraction and compiler-independent semantic type records.                                                          |
| `vlie-inference-nullability-kotlin`          | Kotlin diagnostic checks for Java type annotations, nullability, and read-only collection mutability.                                              |
| `vlie-inference-overload-applicability`      | Overload applicability, receiver compatibility, functional signatures, candidate constraint assembly, and selection.                               |
| `vlie-inference-receiver-lookup`             | Receiver and member scope lookup, candidate signatures, callable and operand types, and lookup constraints.                                        |
| `vlie-inference-type-attribution`            | Context-sensitive type projections, functional targets, invocation, operand, iteration, and property type attribution.                             |
| `vlie-type-display`                          | Human-readable type rendering and structured type text.                                                                                            |
| `vlie-type-hierarchy`                        | Type-reference resolution, parameterized supertypes, declared bounds, known_subtypes, and body class signatures.                                   |
| `vlie-type-nullability-java`                 | Java declaration nullability enhancement.                                                                                                          |
| `vlie-type-overrides`                        | Override tables, abstract inherited member closures, super-member lookup, and Kotlin interface delegation.                                         |
| `vlie-type-relations`                        | Subtype, cast, member, and SAM relations.                                                                                                          |
| `vlie-type-views`                            | Java and Kotlin type projections and platform type reads.                                                                                          |

#### `crates/analysis/`

| Crate                               | Purpose                                                                                                               |
| ----------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| `vlie-analysis`                     | File and workspace analysis orchestration, diagnostic aggregation, and the parallel driver with its cost ledger port. |
| `vlie-analysis-annotations-java`    | Java annotation declaration, value and deprecation checks.                                                            |
| `vlie-analysis-compilation`         | Compilation configuration, class-file availability, annotation processing, and extension failures.                    |
| `vlie-analysis-declarations-java`   | Java declaration, class-kind, construction, generic, checked-exception, and serialization diagnostics.                |
| `vlie-analysis-declarations-kotlin` | Kotlin declaration, generic, type resolution, receiver, redeclaration, delegation, and visibility diagnostics.        |
| `vlie-analysis-documentation`       | Documentation link and target resolution.                                                                             |
| `vlie-analysis-documentation-java`  | Java documentation and reference diagnostics.                                                                         |
| `vlie-analysis-hir-context`         | Shared typed-model check context, visitor traits, multiplexed HIR walker, and diagnostic dispatch.                    |
| `vlie-analysis-hir-java`            | Java typed-model diagnostic checks, including division by zero and library-call analysis.                             |
| `vlie-analysis-hir-kotlin`          | Kotlin typed-model diagnostic checks for opt-in usage, literals, operators, receivers, tested types, and imports.     |
| `vlie-analysis-inheritance-java`    | Java inheritance, override, abstract-member, and hierarchy diagnostics.                                               |
| `vlie-analysis-inheritance-kotlin`  | Kotlin construction, inheritance cycles, expansive inheritance, overrides, and class-kind diagnostics.                |
| `vlie-analysis-modules`             | JPMS module graph, module visibility, and module descriptor checks.                                                   |
| `vlie-analysis-references`          | Tracked per-file reference indexes and use-site queries.                                                              |
| `vlie-analysis-semantic-context`    | Semantic check context, cached declaration facts, and traversal.                                                      |
| `vlie-analysis-suppression`         | Tracked source diagnostic suppression scopes.                                                                         |
| `vlie-analysis-symbols`             | Symbol identity, navigation, spelling, scope, and reference type helpers.                                             |
| `vlie-analysis-types-java`          | Java type-use, conversion, overload, and related type diagnostics.                                                    |
| `vlie-cfg-model`                    | Control-flow graph representation, builder, and dataflow algorithms.                                                  |
| `vlie-cfg-queries`                  | Tracked flow queries and flow diagnostic checks.                                                                      |

#### `crates/ide/`

| Crate                            | Purpose                                                                                                                                                    |
| -------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-ide-change-signature`      | Full Change Signature transactions across families and call sites.                                                                                         |
| `vlie-ide-completion`            | Code completion, override insertion, and inline suggestions (SPC-0300).                                                                                    |
| `vlie-ide-declaration-rendering` | Source and binary declaration rendering, attached library documents and documentation, hover, library-aware destinations, and owned API type presentation. |
| `vlie-ide-decorations`           | Inlay hints, inline values, code lenses, and document colors.                                                                                              |
| `vlie-ide-diagnostic-reports`    | Diagnostic report merging, severity floors, compilation selection, and report caching.                                                                     |
| `vlie-ide-edit`                  | Validated refactoring transactions, code-action provider contracts, document formatting, and edit construction.                                            |
| `vlie-ide-source-generation`     | Generation of source type syntax, member declarations, import text, and formatting of generated source.                                                    |
| `vlie-ide-extract`               | Extraction refactorings and expression selection.                                                                                                          |
| `vlie-ide-invalidation`          | Declaration fingerprints, dependency closures, affected-file selection, and portable index representation.                                                 |
| `vlie-ide-navigation-targets`    | Cross-document definition, declaration and hierarchy targets, call hierarchy, document links, and target parsing.                                          |
| `vlie-ide-parameter-edits`       | Parameter removal, reordering, and default parameter edits.                                                                                                |
| `vlie-ide-code-actions`          | Built-in code action registry, resolution, and diagnostic repair fixpoints.                                                                                |
| `vlie-ide-rename`                | Symbol rename, file-move refactorings, and signature compatibility checks.                                                                                 |
| `vlie-ide-semantic-tokens`       | Semantic token classification, ranges, and protocol-neutral token legend.                                                                                  |
| `vlie-ide-signature`             | Signature help, overload presentation, argument mapping, and active parameter selection.                                                                   |
| `vlie-ide-symbol-queries`        | Symbol identity, references, usage indexes, monikers, implementation and hierarchy queries, source structure, and navigation primitives.                   |
| `vlie-ide-symbol-search`         | Per-file declaration indexes, symbol match ranking, library symbol search, and importable type queries.                                                    |
| `vlie-ide-text-search`           | Trigram indexes, regular expression filtering, and attached library source search.                                                                         |
| `vlie-ide-workspace-indexes`     | Shared persisted content and usage index roster and IDE memo capacity policy.                                                                              |

#### `crates/ext/`

| Crate                     | Purpose                                                                                                                                   |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-extension-abi`      | Versioned extension data model, compatibility rules, ExtensionHost, ActiveExtensions, and wit/vlie-ext.wit contract (SPC-0330, SPC-0333). |
| `vlie-extension-starlark` | Sandboxed StarlarkHost runtime with deterministic tick and heap budgets (SPC-0330).                                                       |
| `vlie-extension-wasm`     | Deterministic Wasmtime component host with reviewed WIT imports and cancellation trampoline (SPC-0333).                                   |
| `vlie-script`             | Starlark script host and workspace query and edit bindings.                                                                               |
| `vlie-script-api`         | Script binding declarations, API introspection, reference rendering and skill discovery.                                                  |
| `vlie-script-execution`   | Script execution state, error construction, path projection, snapshot analysis, resource limits and staged transaction validation.        |

#### `crates/app/`

| Crate                         | Purpose                                                                                                          |
| ----------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `vlie-agent-setup`            | Local coding-agent configuration, patching, hooks, and packaged skills.                                          |
| `vlie-lsp`                    | LSP 3.18 request handlers, router, capability filter, and server entry point.                                    |
| `vlie-lsp-protocol`           | LSP 3.18 protocol types, transport, middleware, capability negotiation, and stateless conversions (SPC-0260).    |
| `vlie-lsp-scheduling`         | LSP admission priority, cancellation, snapshot leases, and scheduling policy.                                    |
| `vlie-lsp-editor-state`       | LSP document identity, connection-owned buffers, read selection, and versioned editor edits.                     |
| `vlie-lsp-build-state`        | Build-input observations, model freshness generation ordering, and per-folder sync lifecycle for LSP workspaces. |
| `vlie-lsp-session`            | LSP session actor, workspace lifecycle, and orchestration of analysis, delivery, and synchronization.            |
| `vlie-lsp-execution`          | LSP analysis work, resuming snapshot leases, and disk worker admission.                                          |
| `vlie-lsp-usage-collection`   | LSP workspace usage collection, persisted file membership, and writeback.                                        |
| `vlie-lsp-delivery`           | LSP diagnostic batches, publication history, unsolicited feature refreshes, and window channels.                 |
| `vlie-lsp-disk-changes`       | LSP disk event admission, membership discovery, and staged rescans.                                              |
| `vlie-lsp-memory`             | LSP idle memory reclamation, database memo capacities, and pressure policy.                                      |
| `vlie-lsp-workspace-indexing` | LSP workspace source indexing, checkout stores, and sibling publication.                                         |
| `vlie-lsp-watch`              | LSP native file watch lifecycle, path coverage, and registration planning.                                       |
| `vlie-mcp`                    | Stream-based Model Context Protocol adapter behind EvalHost with no direct analysis dependency (SPC-0750).       |
| `vlied`                       | Engine binary, background daemon server, admin RPC handlers, and vlie bench workspace (SPC-0755).                |
| `vlied-engine`                | Retained workspace command sessions and coordination of checks, navigation, scripts and edit operations.         |
| `vlied-check`                 | Loading, checking and reporting workspace diagnostics, incremental analysis, and source scope selection.         |
| `vlied-edit-commands`         | Fix and refactor command execution, editor buffer checks, transaction preview and workspace writes.              |
| `vlied-watch`                 | Watch-mode diagnostic updates, source change batches, and interruption of the watch loop.                        |
| `vlied-navigation`            | Read-only workspace navigation, symbol search, outline, hover and type-at query answers.                         |
| `vlied-script-commands`       | Workspace-backed script execution, staged overlay drafts, semantic admission and transaction reporting.          |
| `vlied-format`                | Daemon formatting and import organization for workspace documents.                                               |
| `vlied-logging`               | Daemon and command logging, bounded relay, and request tracing.                                                  |
| `vlied-output`                | CLI diagnostic formatters (text, compact, json, sarif, agent, github, gitlab), streams, init, and doctor.        |
| `vlied-transport`             | Daemon listeners, canonical root grants, confined path translation, pipes, and stream forwarding.                |

#### `crates/tools/`

| Crate                            | Purpose                                                                                                                |
| -------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| `vlie-bench`                     | Local benchmark workloads, memory and work checks, and server comparison commands (SPC-0830).                          |
| `vlie-bench-harness`             | Shared LSP client, javac facts oracle, server installer, and benchmark recording harness.                              |
| `vlie-bench-interactive`         | Interactive LSP latency, memory, and soak budgets.                                                                     |
| `vlie-bench-servers`             | Multi-server comparison scenarios and drivers.                                                                         |
| `vlie-fixtures`                  | Fixture splitting, verdict hashing, reference compiler pins, and testdata utilities shared by conformance tools.       |
| `vlie-oracle`                    | javac and kotlinc conformance oracle (oracle) and recorded fixture verdict runner (verdict).                           |
| `vlie-real-project-corpus`       | Pinned real-world project checkout, model preparation, diagnostic baselines, and corpus reporting.                     |
| `vlie-source-conformance-corpus` | Pinned upstream source files, lexer/parser/HIR conformance, and compiler verdict comparison.                           |
| `vlie-xtask`                     | Cargo xtask command dispatcher for development automation without linking analysis crates.                             |
| `vlie-xtask-core`                | Shared workspace discovery, GitHub actions, reporting, worktree seeding, slot budgeting, and build-directory sweeping. |
| `vlie-xtask-editor-checks`       | Editor client verification and input protocol test server.                                                             |
| `vlie-xtask-guide`               | User-guide example extraction and executable project verification.                                                     |
| `vlie-xtask-release`             | Release packaging and PGO orchestration.                                                                               |
| `vlie-xtask-test-stores`         | Offline Maven and Gradle stores and editor fixture preparation.                                                        |
| `vlie-xtask-verify`              | Code generation, repository verification, dependency-based CI job selection, and coverage planning.                    |

#### `tests/crates/`

All test infrastructure, shared port substitutes, gold harnesses, meta
suites, and per-crate integration test crates live under
`tests/crates/`. The shared test helpers isolate `XDG_CONFIG_HOME`,
write and copy executable fixtures, locate workspace binaries, and seed
Gradle homes. The gold harness owns fixture headers, reference type
comparisons and JDK/Kotlin stdlib wiring. The test suite also checks the
crate graph, layering, port boundaries, production crate sizes,
requirement links, workspace lints, configuration isolation, crate
testing documents, fixpoint queries and semantic tier dependencies.
Every companion test crate exercises its production owners through their
public APIs. The crate graph and each owner's testing inventory record
the companion test boundaries.

| Crate                                            | Purpose                                                                                                               |
| ------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------- |
| `vlie-agent-setup-tests`                         | Tests of agent configuration patching, adapters, commands, and skill installation.                                    |
| `vlie-analysis-tests`                            | Public Java and Kotlin semantic and HIR analysis, module, diagnostic, and analysis-driver contract tests.             |
| `vlie-bench-tests`                               | Compiler-backed benchmark workload and result contract tests.                                                         |
| `vlie-bench-harness-tests`                       | Public benchmark harness facts, answer judging, protocol client, process lifecycle, and comparison contract tests.    |
| `vlie-bench-interactive-tests`                   | Public interactive LSP budget and sampling contract tests.                                                            |
| `vlie-binary-library-tests`                      | Public binary declarations, class-file decoding, Kotlin metadata, archive, and library index tests.                   |
| `vlie-cfg-tests`                                 | Control-flow graph model, query, and flow diagnostic contract tests.                                                  |
| `vlie-compiler-options-tests`                    | Public compiler option parser and filesystem probe contract tests.                                                    |
| `vlie-config-tests`                              | Public configuration loading and validation tests.                                                                    |
| `vlie-core-tests`                                | Public foundational data, language, and pure algorithm tests.                                                         |
| `vlie-corpus-tests`                              | Source-conformance and real-project corpus reader, catalog, comparison, and report contract tests.                    |
| `vlie-declaration-tests`                         | Public declaration indexing, visibility, type projection, Kotlin facade, and declaration provider tests.              |
| `vlie-diagnostics-tests`                         | Public diagnostic model, configuration, and compiler key tests.                                                       |
| `vlie-extension-abi-tests`                       | Versioned extension data model and host interface contract tests.                                                     |
| `vlie-extension-starlark-tests`                  | Unit tests for Starlark manifests, arguments, value conversion, runtime and rules.                                    |
| `vlie-extension-wasm-tests`                      | WebAssembly extension admission, deterministic execution, cancellation, and resource-limit contract tests.            |
| `vlie-fixtures-tests`                            | Public fixture splitting, verdict hashing, reference compiler pins, inferred type records, and Kotlin testdata tests. |
| `vlie-format-document-tests`                     | Public document IR and printer contract tests.                                                                        |
| `vlie-formatter-tests`                           | Public Java and Kotlin formatting and import layout tests.                                                            |
| `vlie-gold`                                      | Shared gold rendering, fixture headers, strict type record comparison, and reference compiler environment.            |
| `vlie-gold-tests`                                | Public gold rendering, fixture header, verdict agreement, layer discovery, and type-record comparison tests.          |
| `vlie-hir-tests`                                 | Public HIR lowering, body query, source map, and HIR data model tests.                                                |
| `vlie-ide-tests`                                 | Shared public IDE queries, rendering, decorations, reports, indexes, editing and refactoring tests and fixtures.      |
| `vlie-ide-text-search-tests`                     | Public workspace text search, attached source search, and trigram candidate selection tests.                          |
| `vlie-inference-branch-coverage-tests`           | Public contract tests for vlie-inference-branch-coverage.                                                             |
| `vlie-inference-call-completion-tests`           | Isolated call completion, candidate targeting and postponed callback tests.                                           |
| `vlie-inference-expression-disambiguation-tests` | Unit contracts for expression disambiguation.                                                                         |
| `vlie-inference-flow-attribution-tests`          | Public contract tests for vlie-inference-flow-attribution.                                                            |
| `vlie-inference-lowering-facts-tests`            | Isolated tests of lowering fact extraction and semantic type records.                                                 |
| `vlie-inference-tests`                           | Public Java and Kotlin body inference, constraints, flow, attribution, and overload contract tests.                   |
| `vlie-ipc-tests`                                 | Public local daemon endpoint and JSON-RPC framing tests.                                                              |
| `vlie-lsp-scheduling-tests`                      | LSP scheduling, budgeting, snapshot, and cancellation contract tests.                                                 |
| `vlie-lsp-tests`                                 | Language server protocol, session, diagnostics, and shared editor test fixtures.                                      |
| `vlie-lsp-watch-tests`                           | LSP file-watch coverage planning contracts.                                                                           |
| `vlie-mcp-tests`                                 | Model Context Protocol message and request isolation contract tests.                                                  |
| `vlie-name-resolution-tests`                     | Name resolution, completion, constants, source indexing, and statement flow contract tests.                           |
| `vlie-oracle-tests`                              | Conformance oracle CLI, compiler fixture parsing, verdict hashing, and type-record format tests.                      |
| `vlie-parser-tests`                              | Lexer, syntax, Java and Kotlin parser, AST, incremental parse, and syntax-check tests.                                |
| `vlie-project-model-tests`                       | Public project model, configuration, trust, and convention contracts.                                                 |
| `vlie-sync-dispatch-tests`                       | Cross-backend dispatch and sync orchestration contracts.                                                              |
| `vlie-sync-bazel-tests`                          | Bazel extraction and action-model contracts.                                                                          |
| `vlie-sync-core-tests`                           | Shared execution, capture, resolution, and nested-build contracts.                                                    |
| `vlie-sync-gradle-tests`                         | Gradle extraction and build-model contracts.                                                                          |
| `vlie-sync-maven-tests`                          | Maven extraction, reactor, and build-model contracts.                                                                 |
| `vlie-release-check-tests`                       | Public release policy and HTTP transport tests.                                                                       |
| `vlie-runtime-tests`                             | Public runtime scheduler, cancellation, confined filesystem, and telemetry tests.                                     |
| `vlie-salsa-tests`                               | Public Salsa database, input, identity, memoization, and cancellation tests.                                          |
| `vlie-script-api-tests`                          | Script API catalog, description, ranking, reference and skill contract tests.                                         |
| `vlie-script-execution-tests`                    | Script execution state, selection, resource limits and staged edit contract tests.                                    |
| `vlie-script-tests`                              | Starlark script host, owned values, argument binding and workspace call contract tests.                               |
| `vlie-store-tests`                               | Public persistent workspace and shared library storage tests.                                                         |
| `vlie-sync-inputs-tests`                         | Public build input discovery, content snapshot, and model freshness tests.                                            |
| `vlie-syntax-check-java-tests`                   | Public Java CST syntax check unit tests.                                                                              |
| `vlie-syntax-check-kotlin-tests`                 | Public Kotlin CST syntax check unit tests.                                                                            |
| `vlie-syntax-kind-tests`                         | Public syntax token taxonomy and classification tests.                                                                |
| `vlie-test-mocks`                                | Shared in-memory test substitutes for Vlie outside-system ports.                                                      |
| `vlie-test-mocks-tests`                          | Public port contract tests and standalone unit tests for shared test mocks.                                           |
| `vlie-test-support`                              | Shared test setup, isolated settings, executable fixtures, optional prerequisite reporting, and Gradle store seeding. |
| `vlie-test-support-tests`                        | Public isolated configuration, executable fixture, prerequisite, workspace binary, and Gradle store seeding tests.    |
| `vlie-tests`                                     | Public client CLI, daemon relay, integration, and workspace command tests.                                            |
| `vlie-testsuite`                                 | Diagnostics and layer gold suites, counting checks, and workspace governance tests.                                   |
| `vlie-type-tests`                                | Public type model, type display, and Java and Kotlin type view tests.                                                 |
| `vlie-vfs-tests`                                 | Public virtual filesystem, editor overlays, change pipeline, and watcher tests.                                       |
| `vlie-workspace-extensions-tests`                | Public workspace extension, rule, script, and composite host discovery tests.                                         |
| `vlie-workspace-git-tests`                       | Public Git source scope, worktree attachment, and read-only revision overlay tests.                                   |
| `vlie-workspace-tests`                           | Public workspace bootstrap, classpath, VFS bridge, and project lifecycle tests.                                       |
| `vlie-xtask-tests`                               | Development dispatcher, CI and nightly contracts, repository workflow checks, and executable substitutes.             |
| `vlie-workspace-writes-tests`                    | Atomic workspace writes, preflight, recovery, and dirty-path contract tests.                                          |
| `vlie-xtask-core-tests`                          | Shared filesystem, process, report, workspace and resource coordination contracts.                                    |
| `vlie-xtask-guide-tests`                         | Verified guide parsing, shell-block execution decisions, and support-page consistency.                                |
| `vlie-xtask-release-tests`                       | Release packaging, publishing, version and PGO contracts.                                                             |
| `vlie-xtask-test-stores-tests`                   | Gradle and Maven test-store preparation contracts.                                                                    |
| `vlie-xtask-verify-tests`                        | Repository verification, code generation, policy and test-selection contracts.                                        |
| `vlie-xtask-editor-checks-tests`                 | Editor configuration checks, test protocol, and subprocess contracts.                                                 |
| `vlied-tests`                                    | Daemon engine, editor-attached sessions, transport, logging, formatting, and public command tests.                    |

### Reading and writing

Language, inference and IDE reader crates, daemon checking, navigation,
watching and output, and the protocol and LSP state readers depend only
on read queries and pure data construction. Completion obtains
importable type queries from `vlie-ide-symbol-search` and source
generation from `vlie-ide-source-generation`. It returns text,
replacement range, and needed imports. The writer owners
(`vlie-ide-edit`, code actions, rename, parameter edits, extraction,
change signature and `vlie-workspace-writes`) construct and apply
validated transactions. Daemon edit and script commands provide optional
diagnostic code action enrichment to the read-only check owner. The
crate graph test checks the transitive dependencies of readers against
the writing owners. The session writer encodes transactions as protocol
data. `vlie-lsp-protocol` owns no disk state and depends on no
source-writing crate; library document cache and served copies belong to
editor state, and usage collection owns its process admission permits.

### Crate naming rule

A crate name identifies its domain and responsibility using full words.
Language-specific crates put `java` or `kotlin` last. Established
acronyms such as HIR, CFG, LSP, IDE, VFS, IPC, and ABI name the domain
when they are used consistently in code. The published binaries retain
`vlie` and `vlied`. Consumers import the owner of the required API; a
forwarding-only crate has no independent responsibility.

### Crate sizing, division, and release inlining rules

- **Target size and hard cap**: Production crates target a median near
  5,000 production lines (excluding tests) and stay below a hard ceiling
  of 15,000 production lines (including root `vlie`). Handwritten Rust
  source files under `crates/` and root `src/` stay below 3,000
  production lines (generated `generated.rs` AST files are exempt).
- **Documented cohesion exceptions**: None. All production crates are
  below the 15,000-line ceiling.
- **When to add, divide, or merge a crate**: Add or divide a crate when
  a subsystem has a clear acyclic dependency boundary, distinct rebuild
  closure, or approaches 15,000 production lines; merge crates when two
  siblings share mutual types with no independent consumer and together
  stay well below 10,000 production lines. Never introduce `dyn`
  dispatch on an inference, resolution, or analysis hot path solely to
  cut a crate boundary.
- **Rebuild and critical-path trade-offs**: Dividing large crates into
  leaf and mid-layer crates shrinks incremental rebuild closures for
  edits in IDE, analysis, sync, CLI output, and late inference stages,
  and lets independent siblings compile in parallel. Edits to low-layer
  syntax or type foundations still fan out to downstream crates, and the
  serial chain inside `crates/infer/` trades parallel fan-out for small
  acyclic crates with concrete static types.
- **Release LTO and cross-crate inlining**: Because divided crates use
  concrete types and static dispatch on hot paths, release and
  distribution builds recover full cross-crate inlining through
  link-time optimization (`[profile.release]` uses `lto = "thin"` and
  `[profile.dist]` uses `lto = "fat"` with `codegen-units = 1`). Debug
  builds gain smaller incremental rebuild closures while shipped release
  binaries pay no cross-crate call overhead.

Every development job starts through `cargo xtask <job>`, which runs
`codegen`, `check-jobs`, `check-contribution`, `check-editor-protocol`,
`check-python`, `check-zed`, `ci`, `editor-test`, `gradle-test-store`,
`guide-test`, `license-headers`, `maven-test-repository`, `nightly`,
`pgo`, `pgo-train`, `release`, `release-version`, `release-notes`,
`release-sbom`, `release-smoke`, `release-first-use`, `installer-smoke`,
`release-acceptance`, `server-notices`, `sweep`, `test-jobs`, `verify`,
and `worktree-seed` directly and forwards `corpus`, `check-corpus`,
`bench`, `oracle`, and `verdict` to their own crates in its active build
profile (`REQ-9460`). `cargo xtask check-python` refuses any tracked
`.py` file outside the documented allowlist for `editors/sublime/`
(corpus and test-data trees are excluded), and any call of Python in a
workflow, a local action, or `tools/`, except in `editor-sublime.yml`.
Explicit Windows interpreter executable names (`python.exe`, versioned
`python*.exe`, and `py.exe`) count as invocations. The check rejects an
invalid Git path inventory or an unreadable tracked command source.
Deleted and binary sources have no command text to inspect. So building,
checking, and releasing Vlie requires only the Rust, JVM/Kotlin,
Node.js, and auxiliary tools pinned in the root `mise.toml` and no
Python toolchain. Hot-loop tasks in `mise.toml` invoke
`vlie-source-conformance-corpus`, `vlie-bench`, and `vlie-oracle`
directly to avoid nested `cargo run` overhead while `cargo xtask <job>`
remains the single CLI entry point forwarding every job. Because
`vlie-xtask`, `vlie-xtask-core`, `vlie-xtask-verify`,
`vlie-xtask-release`, `vlie-xtask-editor-checks`, `vlie-xtask-guide`,
and `vlie-xtask-test-stores` link no compiler or analysis crate,
`cargo xtask codegen` builds and runs even when `vlie-parse-queries` or
`vlie-core` does not compile, and edits to analysis crates leave
`vlie-xtask` nothing to recompile (`REQ-9461`). Code generation renders
and formats all target sources before writing any, so grammar or
formatter failure does not partially update them.

## Behaviour

The Kotlin library boundary accepts class metadata, built-ins, module
mappings and metadata KLIBs. Compiler settings and source-set edges live
in the compilation model. Semantic consumers read these records without
a running JVM.

### Syntax and semantics are separate layers

| Property  | Syntax layer                                            | Semantic layer                                        |
| --------- | ------------------------------------------------------- | ----------------------------------------------------- |
| Contains  | Tokens, trivia, `SyntaxNode`, `TextRange`, lossless CST | `ItemTree`, HIR, `Type`, `DefId`, arenas              |
| Invariant | Preserves every byte: whitespace, comments, `ERROR`     | Compact IDs and interned values; no `SyntaxNode`      |
| On error  | Never panics; emits `ERROR` nodes                       | Returns partial results; `Type::Error` stops cascades |

Lowering is a one-way dehydration from lossless CST to compact semantic
structures; no long-lived semantic data or Salsa query return stores a
`SyntaxNode` (`REQ-1003`, `REQ-0401`, `SPC-0110`). Keeping syntax
pointers out of semantic structures prevents trivia and formatting edits
from invalidating semantic queries and allows `full_cst` and `diet_cst`
to be LRU-evicted without affecting semantic results; the trade-off is a
one-way lowering pass and routing reverse source-location lookups
through `BodySourceMap` (`SPC-0610`). When the parser or a semantic
analyzer encounters a local error, it emits an error node or sentinel,
records the diagnostic, and returns partial results rather than aborting
(`REQ-3509`).

Each Java diagnostic descriptor in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs` carries an
optional `JavacStage` (`Options`, `Lexer`, `Parser`, `Syntax`,
`Attribution`, `Flow`, `Modules`) defaulting from its emitting stage.
`vlie-analysis::all_diagnostics` runs every Java stage when the per-file
availability cap (`SPC-0240`) permits full analysis, using `JavacStage`
to match `javac`'s syntax-error mark pruning (`REQ-9787`) and per-body
flow gating (`SPC-0200`). In a Kotlin file, a syntax error drops no
other stage's diagnostics: flow analysis withholds the codes `REQ-2723`
names in the body that holds the error, and every other body and stage
reports as usual (`REQ-1209`).

### Compiler errors and configurable diagnostics

Every diagnostic is defined once in the `diagnostics!` table in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs` with a letterless
code `<Lang><MM><NNN>` (for example `J03001` or `K12002`), where
severity is a descriptor field (`LevelRule::Fixed` or
`LevelRule::Gated`), never part of the code (`SPC-0230`).

| Property     | Non-configurable compiler errors                           | Configurable diagnostics (warnings, lints, hints)                                                          |
| ------------ | ---------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| Suppressible | No, except a few Kotlin errors by `@Suppress` (`SPC-0240`) | Yes — `.vlie.toml` and compiler `-Xlint` / `-nowarn` / `-Wextra` control them                              |
| Config input | None — `check_enabled` returns `true` without reading      | `DiagnosticsConfig` and compilation `JavacOptions` / `KotlincOptions`                                      |
| Resolution   | `FileDiagnosticsConfig::resolve` ignores overrides         | `FileDiagnosticsConfig::resolve` applies path, per-code, per-category, `[lint.groups]`, and `[lint]` rules |

Hard compiler errors (including lexer, parser, and syntax-analysis
errors) never depend on `DiagnosticsConfig` and cannot be disabled or
downgraded (`REQ-1004`), except that a Kotlin `@Suppress` silences
invisible-access errors (`K04002`–`K04004`), `K13005` and `K15001` by
their kotlinc names (`SPC-0240`). Syntax and hard compiler errors remain
non-configurable so users cannot silence broken syntax that would
corrupt downstream analysis and so `.vlie.toml` edits never invalidate
parse, lexer, or `ItemTree` caches; the accepted trade-off is that a
false parser or lexer error on new syntax cannot be suppressed in
configuration and must be fixed in the parser. For configurable
diagnostics, stages call `vlie_salsa::check_enabled` before running a
check so disabled checks cost zero work (`REQ-3915`, `REQ-7420`). This
reads `DiagnosticsConfig` inside configurable check queries
(`syntax_check_diagnostics`, `syntax_diagnostics`,
`semantic_diagnostics`, `hir_diagnostics`, and gated checks inside
`vlie-inference-bodies`), while leaving `diet_cst`, `full_cst`,
`lexer_diagnostics`, and `item_tree` independent of configuration
(`SPC-0250`).

### Processing pipeline

1. **Input and VFS (`vlie-vfs` -> `vlie-workspace` -> `vlie-salsa`)**:
   Disk changes enter at `Durability::MEDIUM` and editor buffer overlays
   at `Durability::LOW`. Updating a `SourceFile` bumps the Salsa
   revision and cancels in-flight read queries on other snapshots. For
   the ranged changes of an editor notification, `vlie-lsp` coalesces
   them into one edit and calls
   `vlie_parse_queries::queries::edit_open_document` to preserve
   incremental reparse bases (`SPC-0170`); `SPC-0260` defines which
   notifications replace the text instead. Source file contents enter
   analysis through `vlie-vfs` (`REQ-1008`, `SPC-0140`), with
   `vlie-workspace` bridging VFS state into `vlie-salsa` (`SPC-0150`).
2. **Parsing (`vlie-parse-queries`)**. `diet_cst` (LRU 1,024) skips
   method bodies and feeds `parser_diagnostics`, `item_tree`, Java and
   Kotlin declaration hashes, and module graphs. `full_cst` (LRU 64)
   supplies complete bodies for syntax checks, HIR lowering, and usage
   queries. The word filter lexes file contents directly. Background
   index builders execute no full parses of unopened files (`REQ-1007`).
   Background usage collection selects only open document views for
   semantic resolution; closed files contribute current archived usage
   lists. Resolution of an open Kotlin body can demand a full parse of a
   closed declaration whose type is inferred from its body (`SPC-0470`,
   `SPC-0300`). Syntax checks read only the materialized `SyntaxNode`
   and call no tracked query (`REQ-1006`).
3. **Declarations and persistent store (`vlie-item-tree`,
   `vlie-declaration-index`, `vlie-library-index`, `vlie-store`)**:
   `item_tree` acts as the invalidation firewall between syntax and
   semantics, reading pre-populated entries from `vlie-store` (LMDB)
   when content hashes match. `workspace_type_index` combines workspace
   declarations and `ClasspathInput` archive indexes
   (`vlie-library-index`), with per-compilation views
   (`FileCompilations`, `SPC-0160`).
4. **Semantic and flow queries (`vlie-hir-queries`,
   `vlie-name-resolution`, `vlie-inference-bodies`, `vlie-cfg-queries`,
   `vlie-analysis`)**: `function_body` lowers CST bodies to HIR;
   `file_import_map` builds per-file imports; `inference` /
   `type_diagnostics` types bodies; `file_flow_diagnostics` runs CFG
   dataflow; `semantic_diagnostics`, `hir_diagnostics`,
   `module_diagnostics`, and `external::file_diagnostics` complete file
   diagnostics. `all_diagnostics` merges, filters, and sorts them, and
   `vlie_analysis::diagnostics_for` drives multi-file parallel execution
   over cloned `Db + Clone + Send` handles.
5. **Service and protocol layers (IDE owner crates, `vlie-lsp`,
   `vlie`)**: `vlie-ide-diagnostic-reports` resolves severity and merges
   compilation views. The IDE query and rendering crates answer editor
   requests, and `vlie-ide-workspace-indexes` composes the persisted
   content and usage indexes produced by symbol queries, invalidation,
   symbol search, text search, item tree and source index. `vlie-lsp`
   and the `vlie` CLI translate service and driver outputs without
   holding external locks across Salsa calls (`REQ-1013`).

### Availability levels

The server serves features progressively before workspace indexing and
classpath loading finish (`REQ-1012`). One four-level enum,
`AvailabilityLevel` (`crates/base/vlie-salsa/src/lib.rs`), is shared
across the database, service layer, and LSP registration (`REQ-9891`):

| Level             | Meaning                                                       | Current transitions and LSP gating                                                                                                                                                                                                                                                                                                                                          |
| ----------------- | ------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Lexical`         | Initial state; VFS and open buffers available                 | Default at DB creation; unlocks text sync, folding, selection ranges, document links, linked editing, document and range formatting, on-type indentation                                                                                                                                                                                                                    |
| `OpenFilesParsed` | Open files have full CST and syntax diagnostics               | The first open buffer or the workspace scan enables declaration hover, source signatures, syntax diagnostics and lexical semantic tokens                                                                                                                                                                                                                                    |
| `FullyParsed`     | Workspace source files indexed into Salsa                     | Set by `apply_workspace_scan` (`vlie-workspace`), and by the language server once it has installed every scan, also when there is none; unlocks document/workspace symbols, definition, declaration, implementation, type hierarchy, monikers and outline declaration tokens                                                                                                |
| `FullSemantic`    | JDK, Kotlin stdlib, and dependency classpath wired into Salsa | Set by `apply_classpath` (`vlie-workspace`); unlocks complete diagnostics, completion, inline completion (`inlineCompletion`), inferred hover and overload selection, type definition (`typeDefinition`), document highlight (`documentHighlight`), references, rename, resolved reference tokens, inlay hints, code actions, lenses, call hierarchy, inline values, colors |

During startup, `AvailabilityLevel` only rises in declaration order
(`REQ-9910`). It is stored outside Salsa in an `AtomicU8` on
`VlieDatabase` (`crates/base/vlie-salsa/src/db.rs`) and advanced via
compare-and-exchange in `set_availability`, so advancing availability
invalidates no memoized queries (`REQ-1035`, `SPC-0110`). The LSP
executor gates requests before snapshot creation. References wait for a
usable index or report its unavailability (`SPC-0290`). Untracked
service entry points select partial answers and diagnostic stages.
`vlie check` always requests the full pipeline. Diagnostic composition
reduces the requested level for individual pathological files
(`SPC-0240`), independently of workspace availability.

Every language server session reaches `FullSemantic`, because the server
indexes whatever the workspace holds (`SPC-0260`). A session with no
workspace root has no source to scan, so it reaches `FullyParsed` at
once and `FullSemantic` with the platform classpath alone: the detected
JDK and the Kotlin standard library. A session whose client cancels the
source scan installs none of the workspace's sources and continues the
same way. No session stays below `FullSemantic` once its disk jobs end.

### One engine for every interface

CLI and LSP call the same IDE owner functions, `vlie-analysis::driver`,
and Salsa queries so results carry the same meaning across interfaces
(`REQ-1009`). Protocol adapters translate requests, positions, and wire
formats only and own no semantic rules (`REQ-1010`).

Java calls use the JLS overload phases in
`vlie-inference-member-attribution::overload`. Kotlin calls use
`vlie-inference-call-completion::kotlin_call_postponed` and the ordered
scope tower from `vlie-name-resolution`. Both use the body-local
constraint engine and declaration queries (SPC-0550, SPC-0570).

Vlie implements its own native Rust semantic model (`vlie-type-model`,
`vlie-declaration-index`, `vlie-hir-queries`, `vlie-name-resolution`,
`vlie-inference-bodies`, `vlie-cfg-queries`, `vlie-analysis`, and the
IDE owner crates) rather than embedding an existing IDE analysis API or
JVM compiler frontend so analysis remains zero-JVM, Salsa-incremental,
headless, and exposed through the same public owner APIs across
interfaces; accuracy against `javac` and `kotlinc` is verified through
compiler-conformance testing (`vlie-oracle`,
`vlie-source-conformance-corpus`, and `tests/diagnostics`).

Normal analysis never starts a JVM; only build synchronization
(`vlie sync`, trusted pre-answer sync for an absent or stale model, or
trusted LSP sync) invokes Gradle, Maven, or Bazel to produce
`.vlie/project.json` (`REQ-1011`, `REQ-0756`, `REQ-0678`, `REQ-9519`).
Every build-execution path checks workspace trust in
`vlie-sync-dispatch` before spawning Gradle, Maven, Bazel, or a wrapper
script. The extension discovery gate in `vlie-workspace` checks the same
workspace trust decision before evaluating repository-supplied
processors and scripts (SPC-0330). Keeping normal analysis zero-JVM
avoids requiring a JDK runtime for startup or distribution and keeps
cold start fast, because Rust-native bytecode stubs
(`vlie-library-index`, `SPC-0730`) provide the declaration facts needed
for resolution and type checking without executing bytecode. The
trade-off is maintaining Vlie's own class-file, JAR, and `jimage`
readers plus the shared LMDB stub cache (`SPC-0175`), and requiring
`vlie sync` for build-generated sources unless modeled by a live
extension (`SPC-0330`, `SPC-0331`).

### Product targets

Each night, CI enforces both RAM targets on a reference workspace and
checks latency and editing-session memory growth on pinned corpus
projects. The local benchmarks measure performance on other workspaces
(`SPC-0830`).

| Target                    | Value                                       |
| ------------------------- | ------------------------------------------- |
| Server RAM                | Under 2 GB (`REQ-1476`)                     |
| Batch check peak RAM      | Under 4 GB (`REQ-1476`)                     |
| Cold startup              | Under one second (`REQ-1477`)               |
| Warm interactive response | Under 50 ms (`REQ-1478`)                    |
| CLI output                | Deterministic (`REQ-1479`)                  |
| Code scanning             | SARIF output from `vlie check` (`REQ-1482`) |

### Workspace lints and Rust hygiene

Every workspace crate (the root `vlie` package, all 180 crates grouped
under `crates/`, and all 69 test crates under `tests/crates/`) inherits
`[lints] workspace = true` from root `Cargo.toml`, with
`[workspace.lints.clippy]` and root `clippy.toml` enforcing Vlie's Rust
hygiene rules at compile time (`REQ-6213`, verified by
`tests/crates/vlie-testsuite/tests/it/workspace_lints.rs`):

- **Denied Clippy lints (`[workspace.lints.clippy]`):** All 22 workspace
  lints declared in root `Cargo.toml`, enforcing suppression hygiene
  (`allow_attributes`, `allow_attributes_without_reason`), `unsafe`
  documentation (`undocumented_unsafe_blocks`, `missing_safety_doc`),
  debugging and unimplemented placeholder macros (`dbg_macro`,
  `unimplemented`, and placeholder-macro denial), non-test `.unwrap()`
  denial (`unwrap_used`), banned standard collections and locks
  (`disallowed_types`), banned methods (`disallowed_methods`), library
  stdout/stderr isolation (`print_stdout`, `print_stderr`), safe
  teardown (`exit`, `mem_forget`), compact enums and errors
  (`large_enum_variant`, `result_large_err`), allocation and ownership
  hygiene (`redundant_clone`, `cloned_instead_of_copied`,
  `inefficient_to_string`, `needless_pass_by_value`), and uniform
  control flow (`manual_let_else`, `semicolon_if_nothing_returned`).
  Blanket `panic` and `expect_used` denial is deliberately absent,
  because a proven invariant may `.expect("invariant: ...")` and an
  `assert!` may guard one.
- **Workspace thresholds, banned methods and banned types
  (`clippy.toml`):** `allow-unwrap-in-tests = true`,
  `allow-print-in-tests = true`, `enum-variant-size-threshold = 128`
  (the byte difference between an enum's largest variant and its second
  largest above which `large_enum_variant` fires, not a bound on a
  variant's own size), `disallowed-methods` forbidding
  `vlie_type_model::kind::Type::new_raw`,
  `vlie_salsa::interned::TypeId::new_raw` and the unchecked slice and
  string accessors (`slice::get_unchecked`, `slice::get_unchecked_mut`,
  `str::get_unchecked`, `str::get_unchecked_mut`,
  `core::str::from_utf8_unchecked`,
  `core::str::from_utf8_unchecked_mut`, the inherent
  `str::from_utf8_unchecked` and `str::from_utf8_unchecked_mut`, and
  `String::from_utf8_unchecked`), and `disallowed-types` forbidding
  `std::collections::HashMap`, `std::collections::HashSet`,
  `std::sync::Mutex`, and `std::sync::RwLock`. `result_large_err` fires
  on an error type of 128 bytes or more, its default threshold.
- **Workspace-wide hashing and cancellation-safe locks:** Internal maps
  and sets use `rustc_hash::{FxHashMap, FxHashSet}` (or
  `BTreeMap`/`BTreeSet`/`IndexMap` where deterministic order is
  observable) and internal locks use `parking_lot::{Mutex, RwLock}`,
  both pinned once in `[workspace.dependencies]`. Using `parking_lot`
  prevents Salsa cancellation unwinds from poisoning locks (`REQ-1013`).
  Where an external protocol type requires `std::collections::HashMap`
  (`gen_lsp_types::WorkspaceEdit::changes` in
  `crates/app/vlie-lsp-session/src/edits.rs`), the wire map is
  constructed directly at that boundary under a reasoned
  `#[expect(clippy::disallowed_types, ...)]`.
- **Library I/O and process teardown isolation:** Library crates, the
  library halves of the command-line packages, and test harnesses log
  exclusively through `tracing`, with no `log` dependency and zero
  `print_stdout`/`print_stderr` suppressions, protecting `vlie lsp`'s
  stdio JSON-RPC stream and stderr pipes (`REQ-8876`). A library hands
  what its caller must show back as data or through a caller-supplied
  sink: `vlie_workspace::apply_classpath` returns each
  `ClasspathWarning`, `vlie_analysis::forcing_totals` returns the
  forcing pass's measurements, `vlied_engine::run_check_scoped` and
  `vlied_check::Session::open` deliver classpath and extension warnings
  to the caller's sink at discovery, and
  `vlie_sync_dispatch::SyncOptions::with_progress` takes the caller's
  sink for sync progress lines. Only the three CLI binary crate roots
  (`crates/tools/vlie-xtask/src/main.rs`,
  `crates/tools/vlie-bench/src/main.rs`,
  `crates/tools/vlie-oracle/src/main.rs`) declare crate-root
  `#![expect(clippy::print_stdout|print_stderr, reason = "...")]`, so
  only modules those roots declare use the print macros. The
  source-corpus and project-corpus commands write their reports through
  explicit I/O at the command boundary.
  `vlie-source-conformance-corpus`, `vlie`, and `vlied` expect neither
  lint: they write through `writeln!` and handle a failed write.
  `workspace_lints.rs` scans workspace Rust sources for actual
  print-lint attributes outside comments and string literals and
  inspects every Cargo dependency table (including
  `[workspace.dependencies]`, target-specific
  `[target.<cfg>.*-dependencies]` tables, and renamed `package = "log"`
  entries) so any unexpected expectation or `log` dependency fails the
  suite. Only `fn main` in a command-line binary root, `vlie`'s and
  `vlied`'s included, calls `std::process::exit` (enforced by both
  `clippy::exit` on free functions and `workspace_lints.rs`'s lexical
  scan across `impl`/`trait` methods and non-root modules), ensuring
  destructors run on every exit path below `main`.
- **Compact enum layouts and zero `#[allow]`:** Oversized cold enum
  variants (such as `NestedCall` payloads in `vlie-inference-bodies`'s
  `LambdaResult` and `JoinedKind`) are boxed behind `Box<T>`, and every
  excused lint uses `#[expect(clippy::..., reason = "...")]` so stale
  suppressions fail the build.

### Developer environment

`mise.toml` configures the repository as a monorepo root covering the
Rust workspace, `grammars/`, and `editors/*` (`SPC-0880`). The stable
Rust release and components are pinned in `rust-toolchain.toml`, which
`rustup toolchain install` and mise read. Root `mise.toml` pins JDK
(`temurin-27.0.1.1+4`), Kotlin (the
[reference kotlinc](SPC-0790-gold-test-harness.md#reference-compilers),
read from `tests/oracle/reference.toml`), Node.js (`26.14.0`), Gradle,
Maven, `cargo-nextest`, `cargo-deny`, `cargo-about` (`0.8.4`),
`cargo-fuzz` (`0.13.1`), `sccache`, `markdownlint-cli2`, and `prettier`.
The `mise.lock` beside each `mise.toml` holds the address and the
SHA-256 of every archive for the six systems, and an archive with
another checksum isn't installed. A `url_replacements` setting in
`mise.toml` sends the Maven binary and checksum downloads to the
Google-hosted mirror of Maven Central in place of `archive.apache.org`.

A workflow is a graph of jobs, and what a job runs is a `mise` task,
which runs `cargo xtask` for anything that needs more than one command.
`mise run` starts the same task in CI and on a contributor's machine.
The variables `VLIE_XTASK`, `VLIE_CORPUS`, `VLIE_ORACLE` and
`VLIE_BENCH` name a built program that the tasks run in place of
`cargo run`, so a job behind a build compiles nothing. Jobs share these
parts:

- `.github/actions/setup-mise` installs `mise`, whose program has a
  pinned SHA-256 for each of the six systems, and the tools a job names.
  It is the one place that installs a tool, and gives the job's
  read-only token to that step alone, so its GitHub API requests don't
  draw on the anonymous rate limit.
- `.github/actions/setup-xtask` restores `xtask` from a cache whose key
  is a hash of its sources, or builds it, and sets `VLIE_XTASK`. No
  release workflow uses a cache.
- `tools/attempt.sh` runs a download with a time limit and three
  attempts, logs how long each took, and names the download when all
  fail. By default all attempts together end within ten minutes.
  `tools/download.sh` fetches a file that way, from the first of its
  addresses that answers, and keeps it only when its SHA-256 matches.

`cargo xtask ci` holds the logic of the CI run: which jobs a change
needs, the exact build, the test environment, the coverage reports, the
caches to retire, and the verdict. `cargo xtask nightly`, `release` and
`pgo` do the same for the other pipelines. The repository has a 50 GB
cache quota, with a default operating budget of 45 GB. The compiler
cache keeps separate families for ordinary debug and instrumented
builds, keyed by the Rust toolchain. Each needed build restores a
compatible snapshot of `main` that fits its runner and imports up to
three finished deltas from its own run. It records the existing
content-addressed keys and publishes only the new objects in a short-
lived artifact. No job waits for another subject to compile its tests.
The jobs log the cache hits, misses, and retained and newly compiled
bytes. Cache setup and statistics failures give warnings. The CI report
names the compiling subjects whose cache statistics are unavailable.
Cache unavailability never changes the verdict. Instrumented tests wait
for selection and the test environment. The normal debug build is
selected only for parallel determinism or the editor integrations that
start the server. Other checks have their own dependencies, including
the independent nightly release builds.

After CI completes for a push to `main`, `compiler-cache.yml`
consolidates objects from builds of that run and from a merge group of
this repository whose head is exactly the checked-out commit. Its
concurrency group can replace obsolete pending maintenance without
changing the CI result. It never imports from a pull request or compiles
solely to populate a cache. The adopter counts distinct object sizes
before retention. It verifies all archive entries and stages the
selected objects before publishing new keys or evicting old ones. An
invalid archive or a failed object publication leaves the earlier object
set untouched. It keeps each family within the available repository and
runner disk capacity, and saves a new immutable snapshot only when
needed. The local ceiling is 20 GiB or half the free runner disk,
whichever is smaller. Repository variables `VLIE_CACHE_BUDGET_BYTES`,
`VLIE_COMPILER_CACHE_LOCAL_BYTES` and `VLIE_COMPILER_CACHE_FAMILY_BYTES`
can lower the budget or set a different ceiling. The two compiler
families share the remaining repository budget equally after other
caches have been accounted for. `ci retire-caches` keeps the newest of
each family of keys. Both operations are outside the required check and
skip a checkout that `main` has left behind. Retirement validates the
cache inventory and usage and rechecks the head of `main` before each
deletion. Exact-build restoration validates every required executable
and the complete manifest before changing file modes. It rejects
duplicate or unsafe paths and missing, empty, or linked executables.
Build publication verifies the required ordinary binaries before copying
and writes the manifest only after every copy succeeds. A retry removes
the old manifest before replacing any program. Lookup orders artifacts
by their parsed creation times and refuses future timestamps. The merge
queue checks one pull request per entry, with up to eight entries
concurrently and `ALLGREEN` required. Each entry runs the gate against
its own merge commit and may select checks against the entry ahead.
Concurrency never cancels another merge-group run. A push to `main`
reuses only the result and coverage of its exact merge-group commit,
including when several entries land together.
`tests/crates/vlie-xtask-tests/tests/it/workflow_rules.rs` holds every
workflow and action to the shared rules, such as a time limit for each
job, a lock file for each Cargo command, a name that starts with the
group of the workflow, and a checksum for each download. Composite
actions receive repository variables and secrets through inputs from
their calling workflows.

The JDK pin (`temurin-27.0.1.1+4`) matches the `javac` version recorded
in `tests/oracle/reference.toml` (27.0.1.1 by default, with
release-specific pins) so `cargo xtask verdict` accepts
`$(mise where java)/bin/java` directly, and both pins move together.
Development helpers that no gate check depends on (`gh`, `cargo-watch`,
`flamegraph`, `cargo-machete`) follow the latest release that
`mise.lock` was refreshed with. No workflow pins a tool of its own:
`editors/<name>/mise.toml` pins the editors,
`tests/toolchains/gold/mise.toml` the JDKs of the explicit releases that
gold fixtures name, and `tests/toolchains/sync/mise.toml` Gradle 5.5.1
with `java@temurin-11.0.33.1+1` for the legacy Gradle model test
(REQ-8721). `editor-neovim.yml` and `editor-emacs.yml` pin the commits
of the plugins they test with. CI downloads the reference kotlinc's
`kotlin-stdlib` jar, verified by the SHA-256 checksum
`tests/oracle/reference.toml` states, and runs the JDK 27 `jimage` 1.1
test (`REQ-6036, REQ-6037`) on the `java` pin of `mise.toml`. Every
GitHub Action in `.github/` is pinned to a full commit SHA, every job
pins an explicit runner image release (never `*-latest`, though weekly
runner image updates can shift preinstalled system packages), and each
tool pin moves in a dedicated commit alongside any fixes required by the
new release (or immediately if a pinned release becomes unavailable
upstream).

The fuzzing jobs in `fuzz.yml` use the nightly Rust that the variable
`fuzz_toolchain` of `mise.toml` names, for sanitizer instrumentation,
alongside the stable toolchain, and `cargo-fuzz` from `mise.toml`. mise
builds that one from source and refuses to do so before the `sccache` of
`mise.toml` is installed, so a job names `rust` and `sccache` ahead of a
`cargo:` tool, and `node` ahead of an `npm:` one.

`mise run lint-workflows` runs `actionlint`, with `shellcheck` on `run:`
scripts, over every file in `.github/workflows/`, at the versions
`mise.toml` pins (REQ-9465). The static checks job of `policies.yml`
runs it, so the required `CI` check fails on a workflow that does not
parse. `.github/actionlint.yaml` allows the `if: false` of the editor
placeholder jobs.

Local verification runs through tiered `mise` tasks backed by
`cargo xtask verify` (`mise run verify-fast` for inner-loop crate and
affected gold checks, `mise run verify` before commits, and
`mise run verify-push` for full CI-parity local checks), alongside
`mise run gate` (formatting, Clippy, `cargo xtask codegen --check`, the
workflow lint, rustdoc, build, and Markdown checks), `mise run test`
(full workspace tests, doctests, layer tests, and the diagnostics gold
suite, `SPC-0790`), and `mise run worktree-seed` (copy-on-write
`target/debug` seeding across parallel worktrees). `verify` and
`verify-push` fail before any step when `PATH` lacks a tool that an
applicable check needs, and skip only checks that do not apply. The
tiers scope their checks to the worktree's uncommitted paths and the
commits `HEAD` adds to the main line, measured from the newer of its
merge bases with `main` and `origin/main`
(`crates/tools/vlie-xtask-verify/src/verify/changes.rs`), so work merged
into `origin/main` after the local `main` was last updated never counts
as the branch's change; `--base <rev>` measures from `rev` instead, and
without git or a main line every check runs. The commit tier tests each
crate that depends on a changed crate, and each crate whose Rust sources
name a changed file or its directory in a string literal
(`crates/tools/vlie-xtask-verify/src/verify/inputs.rs`), as
`include_str!` and fixture paths do. When such a path stands in `src/`
or in a `build.rs` and holds no `tests` directory, the crate is built
from the file: the commit tier then also tests the crates that depend on
it, and runs every gold if it renders golds. A changed file under
`editors/`, `guide/`, or `grammars/` that IDE and development tool tests
read selects the tests of those owners (`test_readers` in
`crates/tools/vlie-xtask-verify/src/verify/scope.rs`), in CI as well.
`--fast` tests the changed crates, their named companion test packages,
and those that name a changed file itself. No step inherits
`VLIE_GOLD_ONLY` or `UPDATE_EXPECT`. The test planner respects Cargo's
`autotests = false` and finds only regular Rust source files as implicit
test targets. Its execution plan selects the workspace when Git cannot
determine changed paths. Git path parsing preserves whitespace and
widens scope when the command fails or path text is invalid UTF-8. The
verifier's changed-path tests supply scripted Git results.

Changes under `skills/` select the script host for embedded skill
ranking tests. Changes under `skills/` and `tests/fixtures/skills/`
select the root `vlie` package in the fast and commit verification
tiers, as do edits under `src/`. Its binary tests validate Agent Skill
documents and their command examples (`SPC-0750`). The push tier and CI
include these tests in their workspace runs. The commit tier checks
changed skill Markdown with Markdownlint and Prettier.

Root `Cargo.toml` bounds disk usage during development builds:
`[profile.dev]` sets `debug = "line-tables-only"` for workspace crates
(preserving `file:line` backtraces) and `[profile.dev.package."*"]` sets
`debug = false` for dependencies (preventing ~120 MiB test binaries and
runner disk exhaustion), while `[profile.debugging]` provides full debug
info in its own target directory when a debugger needs local variables.
`cargo xtask sweep` (`mise run sweep`,
`crates/tools/vlie-xtask-core/src/sweep.rs`) prunes Cargo 1.100
`target/<profile>/build/<crate>/<hash>/` variants unused for `--days`
(default `1`, by fingerprint access time) and incremental caches (by
modification time), always retaining the newest variant of each crate
and unit kind, skipping profiles that a build holds and directories
without Cargo's lock file or with unreadable unit age or kind. The sweep
refuses linked build and incremental roots, and deletes `fingerprint/`
before outputs so an interrupted sweep stays rebuildable.
`cargo xtask worktree-seed` keeps the modification times of the files it
copies, so Cargo rebuilds each crate whose sources are newer than the
donor's build; it replaces an existing profile only with `--force`, and
refuses while a build holds either profile. The seed prepares its copy
beside the destination, rechecks the destination after taking both Cargo
locks, and retains the existing lock-file identities throughout
replacement. Old fingerprints move before outputs, and new fingerprints
arrive after the other contents. A failed transfer restores the previous
profile. If restoration fails, the backup remains on disk. Agent leases
are published only after the exclusive lock is held, and an unreadable
peer lock counts as active. Shared filesystem copy operations refuse an
existing destination. The copy and seed commands resolve the destination
from its nearest existing ancestor, including links and parent
components, before creating directories. They refuse a destination
within the source and a staging directory within the donor profile.
Recursive fixture copies detect directory cycles while following links
and refuse a linked directory containing the new output. The report
reader, workspace discovery, GitHub API transport and Actions message
sink have explicit effect boundaries. GitHub API commands write request
input concurrently with draining both response streams, so a large
request and response cannot block one another on full pipes. The seed,
sweep, and lease workflows use filesystem and advisory-lock ports.
Companion tests exercise those decisions with in-memory files and
scripted calls.

## Failure paths

- **Layer violations**: A dependency added in the wrong direction
  violates `REQ-1000` and `REQ-0305`.
- **Parser and semantic resilience**: The parser never panics, runs on
  explicit heap-backed task stacks bounded by `vlie_runtime::depth`, and
  returns a lossless CST with `ERROR` nodes (`SPC-0190`, `SPC-0430`).
  HIR lowering and downstream semantic passes run iteratively without a
  per-pass recursion cap and return poisoned partial results
  (`SPC-0200`); `vlie-analysis::driver` isolates unexpected stage
  panics, retains findings from the stages that complete, and marks
  recovered reports partial with `J90001` or `K90001` (`SPC-0130`).
- **Salsa cancellation**: Salsa signals cancellation by unwinding with
  `salsa::Cancelled`; `Cargo.toml` keeps `panic = "unwind"` across all
  profiles (`REQ-1045`, `SPC-0110`).
- **Starlark sandboxing**: Processor plugins and scripts execute without
  filesystem access, network access, `load` (`enable_load = false`), or
  any host function that grants or revokes workspace trust.
  `Budget::default` (`82,430` ticks, `10 MiB` heap) bounds a plugin call
  and `vlie_script::Limits` a script run, both with
  `MAX_CALL_STACK = 200` (`SPC-0330`); the threat model is `SPC-0332`.
