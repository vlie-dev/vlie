---
id: SPC-0100
artifact: spec
status: live
revised: 2027-01-01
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
| Owning crates        | Workspace root `vlie` (`src/`), 103 member crates grouped under `crates/<group>/` (`base`, `syntax`, `workspace`, `frontend`, `infer`, `analysis`, `ide`, `ext`, `app`, `tools`), and 35 test crates under `tests/crates/`                                                                                            |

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
  transactions (`SPC-0350`), rename (`SPC-0360`), and quick fixes and
  code actions (`SPC-0370`).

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

| Port trait            | Owning crate            | Production adapter                                                                                   | Shared test substitute      |
| --------------------- | ----------------------- | ---------------------------------------------------------------------------------------------------- | --------------------------- |
| `TextLoader`          | `vlie-salsa`            | `DiskTextLoader` (`vlie-workspace` over `vlie-vfs::DiskTextSource`)                                  | `MemoryTextLoader`          |
| `PersistedReader`     | `vlie-salsa`            | `CheckoutReader` (`vlie-def-item-tree` over `vlie-store::Store`)                                     | `MemoryPersistedReader`     |
| `ExtensionHost`       | `vlie-ext-abi`          | `StarlarkHost` (`vlie-ext-starlark`), `WasmHost` (`vlie-ext-wasm`)                                   | `MockExtensionHost`         |
| `ProcessRunner`       | `vlie-core`             | `OsProcessRunner` (`vlie-core`), `TimedProcessRunner` and `TimedLoginShellRunner` (`vlie-sync-core`) | `MockProcessRunner`         |
| `ReleaseTransport`    | `vlie-release-check`    | `UreqReleaseTransport` (`vlie-release-check`)                                                        | `MockReleaseTransport`      |
| `Clock`               | `vlie-release-check`    | `SystemClock` (`vlie-release-check`)                                                                 | `FakeClock`                 |
| `PathProbe`           | `vlie-compiler-options` | `OsPathProbe` (`vlie-runtime`)                                                                       | `MockPathProbe`             |
| `CostLedger`          | `vlie-analysis`         | `StoreCosts` (`vlied-engine`)                                                                        | `MemoryCostLedger`          |
| `LibrarySourceReader` | `vlie-ide-view`         | `ZipLibrarySourceReader` (`vlie-ide-view`, via `SourceArchive`)                                      | `MemoryLibrarySourceReader` |
| `EvalHost`            | `vlie-mcp`              | `ScriptHost` (`vlied`)                                                                               | `MockEvalHost`              |

`tests/crates/vlie-test-mocks/tests/ports.rs` carries paired contract
tests exercising both the in-memory substitute and the real production
adapter against the same trait contract. Automated checks in
`tests/crates/vlie-testsuite/tests/it/port_boundaries.rs` fail whenever
a core crate links an outside-system adapter (`ureq`, `vlie-config`,
`vlie-store` in `vlie-analysis*`, `gix-index` in `vlie-workspace`,
concrete extension runtimes in core engine layers, or `vlie-script` in
`vlie-mcp`), bypasses `LibrarySourceReader` or `ProcessRunner` in
`vlie-ide-view` or `vlie-sync-core`, or invokes `std::process::Command`,
`ureq::`, or `std::fs::` past a port.

The workspace dependency graph flows strictly downward across ten
grouped directories under `crates/` plus root `vlie` (omitting
`crates/tools/` and `tests/crates/`):

```mermaid
graph TD
  CLI["root: vlie"]
  APP["crates/app: vlied, vlied-engine, vlied-output, vlie-lsp*, vlie-mcp"]
  EXT["crates/ext: vlie-script, vlie-ext-starlark, vlie-ext-wasm, vlie-ext-abi"]
  IDE["crates/ide: vlie-service, vlie-ide-*"]
  ANA["crates/analysis: vlie-analysis*, vlie-cfg*"]
  INF["crates/infer: vlie-infer*, vlie-ty-*"]
  FRT["crates/frontend: vlie-resolve, vlie-hir*, vlie-def*, vlie-types, vlie-stubs"]
  WSP["crates/workspace: vlie-workspace*, vlie-project*, vlie-sync-*, vlie-vfs"]
  SYN["crates/syntax: vlie-parser*, vlie-ast-*, vlie-syntax*, vlie-doc-comment, vlie-formatter"]
  BAS["crates/base: vlie-runtime, vlie-salsa, vlie-store, vlie-compiler-options, vlie-diagnostics, vlie-core, vlie-config, vlie-ipc, vlie-release-check"]

  CLI --> BAS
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

- The root `vlie` package links only `vlie-config`, `vlie-ipc`, and
  `vlie-release-check`, so `cargo tree -p vlie` lists no analysis or
  compiler crate (`REQ-6222`). `vlied` depends on `vlie`'s library for
  the shared command line, and `vlie` runs `vlied` as a sibling program,
  never as a dependency.
- Shipped binaries (`vlie` and `vlied`) never depend transitively on any
  crate under `crates/tools/` or `tests/crates/`, nor enable any
  `test-utils` feature — including optional dependencies enabled through
  default or transitive features (enforced by
  `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`).
- `vlie-vfs` and `vlie-project-model` never depend on `vlie-salsa`;
  `vlie-workspace` bridges them into `vlie-salsa` (`SPC-0150`), while
  `vlie-workspace-git` isolates `gix-index` and `vlie-workspace-ext`
  isolates concrete Starlark and WebAssembly hosts.
- `vlie-ext-abi` depends only on `vlie-core` among workspace crates, and
  its dependency tree holds no `starlark`, `wasmtime`, `salsa`, or
  `rowan`. `vlie-ext-starlark` and `vlie-ext-wasm` sit behind
  `ExtensionHost`, so `vlie-def*` and `vlie-infer*` depend on neither
  runtime.
- `vlie-formatter` and all syntax implementation crates (`vlie-syntax*`,
  `vlie-parser-java`, `vlie-parser-kotlin`, `vlie-ast-*`,
  `vlie-doc-comment`) are Salsa-free; `vlie-parser` alone adds the
  tracked Salsa parse queries (`SPC-0110`, `SPC-0340`).
- `vlie-script` sits above `vlie-service`, `vlie-workspace`, and
  `vlie-analysis`, and below `vlied`. `vlie-mcp` has no direct analysis
  or script dependency; `vlied` connects them through `EvalHost`.
- A small, bounded set of link-time `inventory` hooks decouples lower
  crates from cold-path higher query implementations without creating
  crate cycles: `vlie-def-model` (`DeclarationResolver`,
  `KotlinDefPort`, and `SourceDeclarationsPort`), `vlie-hir-def`
  (`InnerMethodResolver`), `vlie-ty-base` (`BodyInferenceProvider`), and
  `vlie-infer-ctx` (`LoweringInferenceProvider`,
  `CallbackThrownProvider`, `SamSignatureProvider`, and
  `ResolveHooksProvider`). Each registry is cached once in `OnceLock`.
  Hot-path expression walking, condition narrowing, Kotlin overload
  target checking, and SAM subtyping never cross a link-time registry:
  the walk uses static monomorphic `<Walk: ExprWalk<'db>>` dispatch and
  direct calls inside `vlie-ty-subtype`.

### Workspace crates

The root `vlie` crate owns the shared logging filter (`src/logging.rs`).
The engine installs its process subscriber in
`crates/app/vlied/src/logging.rs`; the thin client installs its own
subscriber for locally executed commands. Both select the stderr log
formatter from the global `--log-format` option, with human-readable
records by default and structured line-delimited JSON on request.
Per-file query stage spans and completion events use the shared debug
target `vlie_analysis::stage` (`SPC-0830`), with the driver carrying
tracing context to its workers (`SPC-0130`).

The workspace comprises root `vlie`, 102 member crates grouped in ten
directories under `crates/<group>/`, and 37 test crates under
`tests/crates/`. A plain `cargo build` builds `vlie` and `vlied`
together (`default-members`).

#### Root and `crates/base/`

| Crate                   | Purpose                                                                                                                                                     |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie` (root)           | Thin client binary, shared CLI argument parser, daemon relay, local coding-agent setup (`src/agent_setup/`), usage/terminal helpers, and `build_id` script. |
| `vlie-core`             | Pure foundational types, `FileId`, `ContentHash`, `Language`, language versions, JLS character tables, and `ProcessRunner`.                                 |
| `vlie-diagnostics`      | Diagnostic model, `diagnostics!` descriptor registry, severity rules, globs, compiler key map, and baselines.                                               |
| `vlie-compiler-options` | Pure `javac` and `kotlinc` option parsers with injectable `PathProbe` checks.                                                                               |
| `vlie-config`           | Per-user configuration directory, daemon schema, defaults, and shared build argument validation (`SPC-0770`).                                               |
| `vlie-ipc`              | Per-user local daemon endpoints, wire protocol (`SPC-0755`), and JSON-RPC framing (`SPC-0260`).                                                             |
| `vlie-release-check`    | User-scoped release notice worker with injectable `ReleaseTransport` and `Clock` ports (`SPC-0884`).                                                        |
| `vlie-runtime`          | Process scheduler, async context, cancellation handles, confined filesystem, telemetry counters, and `OsPathProbe`.                                         |
| `vlie-salsa`            | `VlieDatabase`, `Db` trait, Salsa inputs, interned IDs, `AvailabilityLevel`, and `TestDb` behind `test-utils`.                                              |
| `vlie-store`            | Workspace and shared library LMDB environments (`heed`) with versioned `rkyv` tables and `PersistedReader` (`SPC-0175`).                                    |

#### `crates/syntax/`

| Crate                      | Purpose                                                                                                                           |
| -------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-syntax-kind`         | Salsa-free `SyntaxKind` taxonomy and token classification for Java and Kotlin.                                                    |
| `vlie-syntax`              | Salsa-free Java/Kotlin lexers, token cache, event parser core, line index, binary-search positioning, and syntax-check framework. |
| `vlie-parser-java`         | Salsa-free lossless recursive-descent Java CST parser.                                                                            |
| `vlie-parser-kotlin`       | Salsa-free lossless recursive-descent Kotlin CST parser.                                                                          |
| `vlie-ast-java`            | Salsa-free generated typed Java AST wrappers and builders.                                                                        |
| `vlie-ast-kotlin`          | Salsa-free generated typed Kotlin AST wrappers and builders.                                                                      |
| `vlie-doc-comment`         | Salsa-free structured Javadoc and KDoc documentation comment parser.                                                              |
| `vlie-syntax-check-java`   | Salsa-free Java CST syntax and version-gate validation checks.                                                                    |
| `vlie-syntax-check-kotlin` | Salsa-free Kotlin CST syntax and version-gate validation checks.                                                                  |
| `vlie-parser`              | Salsa tracked parse queries (`diet_cst`, `full_cst`, incremental reparse) and public syntax facade.                               |
| `vlie-formatter`           | Salsa-free `FormatElement` IR, Wadler-Lindig printer, Java/Kotlin CST frontends, and canonical import layout (`SPC-0340`).        |

#### `crates/workspace/`

| Crate                | Purpose                                                                                                                                     |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-vfs`           | Canonical file interning, editor overlays, encoding decode, `TextLoader` / `DiskReader`, native watcher, and `ChangePipeline` (`SPC-0140`). |
| `vlie-project-model` | `.vlie/project.json` schema, `.vlie.toml` configuration loading, workspace trust, and convention detection (`SPC-0160`).                    |
| `vlie-sync-core`     | Shared build-sync runtime, classpath resolution, capture kit, and nested build merging.                                                     |
| `vlie-sync-gradle`   | Gradle build-system sync backend and bundled init script.                                                                                   |
| `vlie-sync-maven`    | Maven build-system sync backend, effective POM parser, and reactor resolution.                                                              |
| `vlie-sync-bazel`    | Bazel build-system sync backend, aspect runner, and aquery parser.                                                                          |
| `vlie-project`       | Public project-model facade and build-system sync dispatcher.                                                                               |
| `vlie-workspace`     | Core workspace bootstrap, layout placement, VFS-to-Salsa change application, and atomic disk writes (`SPC-0150`).                           |
| `vlie-workspace-ext` | Composite Starlark/WebAssembly extension host wiring, rule file discovery, and script discovery.                                            |
| `vlie-workspace-git` | Git worktree delta, Git source scopes, read-only ref overlays, and sibling worktree attach (`gix-index`).                                   |

#### `crates/frontend/`

| Crate                   | Purpose                                                                                                                                |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-stubs`            | `.class`, JAR, `jimage`/`ct.sym`, and Kotlin `@Metadata` / `.kotlin_builtins` readers, `ClassStub`, and LMDB persistence (`SPC-0170`). |
| `vlie-types`            | Interned `Type<'db>`, `TypeKind`, `Nullability`, `TypeArg`, `PrimitiveType`, `InferTy`, and Java/Kotlin mapped-type conversions.       |
| `vlie-def-item-tree`    | Per-file `ItemTree` data model, CST collector, queries, and persistent index.                                                          |
| `vlie-def-model`        | `DeclProvider`, `type_decl`, `workspace_type_index`, canonicalization, and source nullability queries.                                 |
| `vlie-def-kotlin`       | Kotlin type aliases, expanded alias types, JVM projection, expect/actual index, and override visibility.                               |
| `vlie-def-ext`          | Runtime-neutral `ExtensionHost` declaration adapter, API model, and Kotlin serialization synthesis.                                    |
| `vlie-def`              | Public declaration-layer facade re-exporting `ItemTree`, declaration queries, and extension synthesis.                                 |
| `vlie-hir-def`          | Unified Java/Kotlin HIR arenas (`Body`, `Expr`, `Pat`, `Stmt`), `DefId`, `BodySourceMap`, `BodyScopes`, and `LoweringCtx`.             |
| `vlie-hir-lower-java`   | Java CST-to-HIR lowering, field-initialization lowering, and syntax site recording.                                                    |
| `vlie-hir-lower-kotlin` | Kotlin CST-to-HIR lowering, class initialization parts, detached lowering, and syntax site recording.                                  |
| `vlie-hir`              | HIR lowering queries (`function_body`), structural flow skeletons, contracts, and inference tables facade.                             |
| `vlie-resolve`          | Name resolution, `file_import_map`, declaration hierarchy, constant evaluation, sealed hierarchies, word filter, and subtype edges.    |

#### `crates/infer/`

| Crate                       | Purpose                                                                                                                      |
| --------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `vlie-ty-base`              | Foundational Java/Kotlin type views, type printers, inference counters, and body-inference hook.                             |
| `vlie-ty-hierarchy`         | Type-reference resolution, parameterized supertypes, declared bounds, `known_subtypes`, and body class signatures.           |
| `vlie-ty-subtype`           | Subtype checking, LUB/GLB computation, castability, type tests, and override return compatibility.                           |
| `vlie-ty-members`           | Member parameter resolution, erasure, functional interface shapes, inline arguments, and schema properties.                  |
| `vlie-ty-overrides`         | Override tables, abstract member closures, super-member lookup, Kotlin delegation, and Java nullability enhancement.         |
| `vlie-infer-solver`         | Constraint solver core: bounds, fork points, substitution, reduction, and Java JLS §18 inference engine.                     |
| `vlie-infer-solver-kt`      | Kotlin constraint solver policy: completion modes, direction, literals, readiness, capture approximation, and bounds checks. |
| `vlie-infer-ctx`            | Per-body `InferenceContext`, iterative worklist steps, PCLA store, and refinements core.                                     |
| `vlie-infer-resolve`        | Core expression, member, and type resolution helpers, capture projection, and shared inference utilities.                    |
| `vlie-infer-solve`          | Inference problem assembly, constraint solving bridge, refinements join/facts, and match flow.                               |
| `vlie-infer-java-func`      | Java functional interfaces, lambda attribution, method references, and conversions.                                          |
| `vlie-infer-java-call`      | Java overload selection, applicability diagnostics, diamond inference, and processor facts.                                  |
| `vlie-infer-kt-lookup`      | Kotlin receiver tower, property and Java-property lookup, class references, and implicit `it`.                               |
| `vlie-infer-kt-call`        | Kotlin call candidate mapping, applicability, selection, diagnostics, and smart casts.                                       |
| `vlie-infer-kt-dispatch`    | Kotlin bare calls, extension resolution, `invoke` dispatch, and member resolution.                                           |
| `vlie-infer-kt-plugins`     | Kotlin contracts, DataFrame schema refinement, and Java nullability checks.                                                  |
| `vlie-infer-lowering`       | Per-body lowering facts extraction and compiler-independent semantic type records.                                           |
| `vlie-infer-kt-conventions` | Kotlin operators, assignments, delegates, loops, callable references, and postponed calls.                                   |
| `vlie-infer-flow`           | Control-flow statement, pattern, and branch inference, refinement conditions, and class facts.                               |
| `vlie-infer-checks`         | Post-walk diagnostic passes: checked exceptions, lints, deprecation, switch labels, DSL scopes, final fields, and guards.    |
| `vlie-infer`                | Public inference facade exposing `inference`, `inference_cyclic`, `infer_body`, and `type_diagnostics`.                      |

#### `crates/analysis/`

| Crate                     | Purpose                                                                                                                                                       |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-cfg-core`           | Control-flow graph IR, builder, worklist dataflow solver, dominators, SSA, liveness, reachability, and definite assignment.                                   |
| `vlie-cfg`                | Salsa-tracked CFG queries (`file_flow_diagnostics`) and flow diagnostic checks.                                                                               |
| `vlie-analysis-nav`       | Analysis navigation, symbol identity, spelling, suppression, callables, and scope helpers.                                                                    |
| `vlie-analysis-jpms`      | JPMS `module_graph`, class-file diagnostics, annotation processing, reference indexing (`SPC-0290`), and semantic context.                                    |
| `vlie-analysis-java-decl` | Java declaration, inheritance, generics, class-kind, construction, and serialization semantic checks.                                                         |
| `vlie-analysis-java-meta` | Java annotation, deprecation, doc-comment, overload, module, and auxiliary semantic checks.                                                                   |
| `vlie-analysis-java-hir`  | HIR check framework, division-by-zero checks, and Java HIR diagnostic analyses.                                                                               |
| `vlie-analysis-kotlin`    | Kotlin semantic and HIR diagnostic analyses.                                                                                                                  |
| `vlie-analysis`           | Public analysis facade, `all_diagnostics` composition (`SPC-0240`), `CostLedger` port (`src/driver/costs.rs`), and multi-file parallel `driver` (`SPC-0130`). |

#### `crates/ide/`

| Crate                   | Purpose                                                                                                                                       |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-ide-core`         | Core IDE navigation, symbol identity, monikers, structure, references, implementations, hierarchy, usages, and dependency tracking.           |
| `vlie-ide-view`         | Read-only IDE views: library documents (`LibrarySourceReader`), hover, signature help, inlay hints, lenses, colors, symbols, and text search. |
| `vlie-ide-edit`         | Editing primitives: transactions (`SPC-0350`), formatting, on-type indentation, imports, member stubs, overrides, and fix-provider contracts. |
| `vlie-ide-completion`   | Code completion, override insertion, and inline suggestions (`SPC-0300`).                                                                     |
| `vlie-ide-rename`       | Symbol rename and file-move refactorings (`SPC-0360`).                                                                                        |
| `vlie-ide-change-sig`   | Parameter removal, reordering, and Kotlin default-parameter insertion refactorings.                                                           |
| `vlie-ide-refactor-sig` | Full Java and Kotlin Change Signature refactoring across override families and call sites.                                                    |
| `vlie-ide-refactor`     | Extract refactorings, selection analysis, and the built-in quick-fix and code-action registry (`SPC-0370`).                                   |
| `vlie-service`          | Protocol-agnostic IDE service facade and semantic tokens (`SPC-0220`, `SPC-0320`).                                                            |

#### `crates/ext/`

| Crate               | Purpose                                                                                                                             |
| ------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-ext-abi`      | Versioned extension data model, `ExtensionHost`, `ActiveExtensions`, and `wit/vlie-ext.wit` contract (`SPC-0330`, `SPC-0333`).      |
| `vlie-ext-starlark` | Sandboxed `StarlarkHost` runtime with deterministic tick and heap budgets (`SPC-0330`).                                             |
| `vlie-ext-wasm`     | Deterministic Wasmtime component host with reviewed WIT imports and cancellation trampoline (`SPC-0333`).                           |
| `vlie-script`       | Starlark script host over `vlie-service` with stability table, run budgets, and semantic transaction gate (`SPC-0330`, `SPC-0350`). |

#### `crates/app/`

| Crate              | Purpose                                                                                                                     |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------- |
| `vlie-lsp-proto`   | LSP 3.18 protocol types, transport, middleware, URI/encoding codecs, and stateless converters (`SPC-0260`).                 |
| `vlie-lsp-runtime` | LSP server runtime state, session actor, executor, file watcher coordination, and diagnostic delivery engine.               |
| `vlie-lsp`         | LSP 3.18 request handlers, router, capability filter, and server entry point.                                               |
| `vlie-mcp`         | Stream-based Model Context Protocol adapter behind `EvalHost` with no direct analysis dependency (`SPC-0750`).              |
| `vlied-output`     | CLI diagnostic formatters (`text`, `compact`, `json`, `sarif`, `agent`, `github`, `gitlab`), streams, `init`, and `doctor`. |
| `vlied-engine`     | Core engine workspace sessions, `check`, `fix`, `fmt`, `refactor`, `script`, watch loop, and LMDB `CostLedger` adapter.     |
| `vlied`            | Engine binary, background daemon server, admin RPC handlers, and `vlie bench workspace` (`SPC-0755`).                       |

#### `crates/tools/`

| Crate                | Purpose                                                                                                          |
| -------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `vlie-fixtures`      | Fixture splitting, verdict hashing, reference compiler pins, and testdata utilities shared by conformance tools. |
| `vlie-xtask-core`    | Shared workspace root, GitHub, reporting, and build-directory helpers for `xtask`.                               |
| `vlie-xtask-verify`  | Code generation (`codegen`) and repository verification (`verify`, lints, contribution, editor protocol) tasks.  |
| `vlie-xtask-release` | Release packaging, PGO orchestration, Maven/Gradle test-store setup, user guide, and editor test tasks.          |
| `vlie-xtask`         | `cargo xtask` dispatcher forwarding engine jobs while linking no analysis crate (`REQ-9460`, `REQ-9461`).        |
| `vlie-corpus`        | Upstream source corpus download and checks (`corpus`) and real-world project checking (`check-corpus`).          |
| `vlie-oracle`        | `javac` and `kotlinc` conformance oracle (`oracle`) and recorded fixture verdict runner (`verdict`).             |
| `vlie-bench-harness` | Shared LSP client, `javac` facts oracle, server installer, and benchmark recording harness.                      |
| `vlie-bench-servers` | Black-box LSP benchmark scenarios and multi-server comparison drivers.                                           |
| `vlie-bench`         | Local latency, memory, and server comparison CLI and CI budget gates (`SPC-0830`).                               |

#### `tests/crates/`

All test infrastructure, shared port substitutes, gold harnesses, meta
suites, and per-crate integration test crates live under `tests/crates/`
(zero `tests/` directories remain under `crates/` or at root
`tests/it/`):

- `vlie-test-support`: Zero-dependency shared test helpers
  (`write_executable`, `copy_executable`, `workspace_bin`, Gradle user
  home seeding, and per-process `XDG_CONFIG_HOME` isolation).
- `vlie-test-mocks`: Shared in-memory substitutes and contract tests for
  every chosen outside-system port.
- `vlie-gold`: Unified gold test output format, fixture headers, type
  record comparison, and JDK/Kotlin stdlib harness wiring (`SPC-0790`).
- `vlie-testsuite`: Diagnostics gold suite (`tests/diagnostics`), layer
  gold suite (`tests/layers`), counting/scaling checks, and workspace
  governance tests (`crate_graph`, `crate_layering`, `port_boundaries`,
  `crate_size`, `requirements`, `workspace_lints`, `config_isolation`,
  `crate_testing_docs`, `fixpoint_queries_never_evict`,
  `semantic_tier_reads_no_inference`).
- Per-crate test crates (`vlie-tests`, `vlied-tests`, and 31
  `vlie-*-tests` crates): Hold every integration test binary, public-API
  unit test crate, and fixture tree decoupled from production crate
  manifests.

### Crate names and planned ownership boundaries (ISS-3853)

A crate name identifies its domain and responsibility using full words.
Language-specific crates put `java` or `kotlin` last, never an abbreviated
language name. Use established acronyms such as HIR, CFG, LSP, IDE, VFS,
IPC and ABI where they describe the domain. The published binaries retain
`vlie` and `vlied`. Consumers import the owner of their required API. A
forwarding-only crate does not form an independent boundary.

The table is the planned division for ISS-3853. The workspace table above
records the implemented layout until the code moves land. Unchanged names
record the single responsibility that justifies retaining the boundary.

| Current crate | Planned owner(s) | Responsibility and reason |
| --- | --- | --- |
| `vlie` | `vlie`; `vlie-agent-setup` | Separate client and local agent installation. |
| `vlie-core` | `vlie-core` | Pure foundational types, `FileId`, `ContentHash`, `Language`, language versions, JLS character tables, and `ProcessRunner`. |
| `vlie-diagnostics` | `vlie-diagnostics` | Diagnostic model, `diagnostics!` descriptor registry, severity rules, globs, compiler key map, and baselines. |
| `vlie-compiler-options` | `vlie-compiler-options` | Pure `javac` and `kotlinc` option parsers with injectable `PathProbe` checks. |
| `vlie-config` | `vlie-config` | Per-user configuration directory, daemon schema, defaults, and shared build argument validation (`SPC-0770`). |
| `vlie-ipc` | `vlie-ipc` | Per-user local daemon endpoints, wire protocol (`SPC-0755`), and JSON-RPC framing (`SPC-0260`). |
| `vlie-release-check` | `vlie-release-check` | User-scoped release notice worker with injectable `ReleaseTransport` and `Clock` ports (`SPC-0884`). |
| `vlie-runtime` | `vlie-runtime` | Process scheduler, async context, cancellation handles, confined filesystem, telemetry counters, and `OsPathProbe`. |
| `vlie-salsa` | `vlie-salsa` | `VlieDatabase`, `Db` trait, Salsa inputs, interned IDs, `AvailabilityLevel`, and `TestDb` behind `test-utils`. |
| `vlie-store` | `vlie-store` | Workspace and shared library LMDB environments (`heed`) with versioned `rkyv` tables and `PersistedReader` (`SPC-0175`). |
| `vlie-syntax-kind` | `vlie-syntax-kind` | Salsa-free `SyntaxKind` taxonomy and token classification for Java and Kotlin. |
| `vlie-syntax` | `vlie-lexer`; `vlie-parser-core` | Tokenization and token cache; parser machinery and syntax analysis. |
| `vlie-parser-java` | `vlie-parser-java` | Salsa-free lossless recursive-descent Java CST parser. |
| `vlie-parser-kotlin` | `vlie-parser-kotlin` | Salsa-free lossless recursive-descent Kotlin CST parser. |
| `vlie-ast-java` | `vlie-ast-java` | Salsa-free generated typed Java AST wrappers and builders. |
| `vlie-ast-kotlin` | `vlie-ast-kotlin` | Salsa-free generated typed Kotlin AST wrappers and builders. |
| `vlie-doc-comment` | `vlie-documentation-comment` | Structured documentation comment parser. |
| `vlie-syntax-check-java` | `vlie-syntax-check-java` | Salsa-free Java CST syntax and version-gate validation checks. |
| `vlie-syntax-check-kotlin` | `vlie-syntax-check-kotlin` | Salsa-free Kotlin CST syntax and version-gate validation checks. |
| `vlie-parser` | `vlie-parse-queries` | Tracked parsing and reparse, with syntax consumers using owners. |
| `vlie-formatter` | `vlie-formatter` | Salsa-free `FormatElement` IR, Wadler-Lindig printer, Java/Kotlin CST frontends, and canonical import layout (`SPC-0340`). |
| `vlie-vfs` | `vlie-vfs` | Canonical file interning, editor overlays, encoding decode, `TextLoader` / `DiskReader`, native watcher, and `ChangePipeline` (`SPC-0140`). |
| `vlie-project-model` | `vlie-project-model` | `.vlie/project.json` schema, `.vlie.toml` configuration loading, workspace trust, and convention detection (`SPC-0160`). |
| `vlie-sync-core` | `vlie-sync-core`; `vlie-sync-inputs` | Build sync orchestration and input fingerprinting/inspection. |
| `vlie-sync-gradle` | `vlie-sync-gradle` | Gradle build-system sync backend and bundled init script. |
| `vlie-sync-maven` | `vlie-sync-maven` | Maven build-system sync backend, effective POM parser, and reactor resolution. |
| `vlie-sync-bazel` | `vlie-sync-bazel` | Bazel build-system sync backend, aspect runner, and aquery parser. |
| `vlie-project` | `vlie-sync-dispatch` | Build sync dispatch; project model consumers use its owner. |
| `vlie-workspace` | `vlie-workspace`; `vlie-workspace-writes` | Bootstrap and change application; atomic disk writes and placement. |
| `vlie-workspace-ext` | `vlie-workspace-extensions` | Workspace extension discovery and host assembly. |
| `vlie-workspace-git` | `vlie-workspace-git` | Git worktree delta, Git source scopes, read-only ref overlays, and sibling worktree attach (`gix-index`). |
| `vlie-stubs` | `vlie-binary-declarations`; `vlie-metadata-kotlin`; `vlie-class-file`; `vlie-binary-archives`; `vlie-library-index` | Owned binary data, Kotlin metadata, class decoding, container readers, tracked caching and indexing. |
| `vlie-types` | `vlie-types` | Interned `Type<'db>`, `TypeKind`, `Nullability`, `TypeArg`, `PrimitiveType`, `InferTy`, and Java/Kotlin mapped-type conversions. |
| `vlie-def-item-tree` | `vlie-item-tree`; `vlie-item-index` | Owned item data and collection; tracked item queries and persistence. |
| `vlie-def-model` | `vlie-declaration-index`; `vlie-declaration-types` | Declaration queries/provider and pure type projection. |
| `vlie-def-kotlin` | `vlie-declarations-kotlin` | Kotlin declaration semantics. |
| `vlie-def-ext` | `vlie-extension-declarations` | Extension declaration adapter. |
| `vlie-def` | Remove; use declaration owners | Forwarding exports have no independent responsibility. |
| `vlie-hir-def` | `vlie-hir-model` | Owned HIR data and lowering context. |
| `vlie-hir-lower-java` | `vlie-hir-lower-java` | Java CST-to-HIR lowering, field-initialization lowering, and syntax site recording. |
| `vlie-hir-lower-kotlin` | `vlie-hir-lower-kotlin` | Kotlin CST-to-HIR lowering, class initialization parts, detached lowering, and syntax site recording. |
| `vlie-hir` | `vlie-hir-queries` | Tracked HIR lowering and body queries. |
| `vlie-resolve` | `vlie-name-resolution`; `vlie-constant-evaluation`; `vlie-name-completion`; `vlie-source-index` | Name/scope resolution, constant evaluation, completion names and source indexing. |
| `vlie-ty-base` | `vlie-type-views`; `vlie-type-display`; `vlie-inference-interface` | Type projections, type printing and cold body provider; body table to context. |
| `vlie-ty-hierarchy` | `vlie-type-hierarchy` | Supertype and class traversal. |
| `vlie-ty-subtype` | `vlie-type-relations` | Mutually recursive subtype, cast and member/SAM relations. |
| `vlie-ty-members` | Remove; use type relations and DataFrame owners | Move inline arguments and schema properties to their respective owners. |
| `vlie-ty-overrides` | `vlie-type-overrides`; `vlie-type-nullability-java` | Override and delegation tables; Java nullability enhancements. |
| `vlie-infer-solver` | `vlie-inference-constraints`; `vlie-inference-constraints-java` | Constraint solver machinery; Java solver policy. |
| `vlie-infer-solver-kt` | `vlie-inference-constraints-kotlin` | Kotlin solver policy. |
| `vlie-infer-ctx` | `vlie-inference-context`; `vlie-inference-refinements` | Mutable body state, walker interface; pure flow refinement data. |
| `vlie-infer-resolve` | `vlie-inference-lookup` | Member lookup and receiver scopes. |
| `vlie-infer-solve` | `vlie-inference-attribution` | Context-sensitive typing and target projection. |
| `vlie-infer-java-func` | `vlie-inference-functional` | Lambda and method reference attribution, target adaptation. |
| `vlie-infer-java-call` | `vlie-inference-invocation-java` | Java invocation and constructor selection. |
| `vlie-infer-kt-lookup` | `vlie-inference-applicability` | Shared overload applicability and constraint assembly. |
| `vlie-infer-kt-call` | `vlie-inference-calls-kotlin`; `vlie-inference-dataframe-kotlin` | Kotlin call mapping and facts; DataFrame schema refinement. |
| `vlie-infer-kt-dispatch` | `vlie-inference-refinement-kotlin` | Contract and smart-cast refinement; move call helpers to call completion. |
| `vlie-infer-kt-plugins` | `vlie-inference-references-kotlin` | Callable-reference matching; transfer unrelated helpers to owners. |
| `vlie-infer-lowering` | `vlie-inference-lowering-facts` | HIR and syntax/type record extraction. |
| `vlie-infer-kt-conventions` | `vlie-inference-call-completion-kotlin`; `vlie-inference-nullability-kotlin` | Postponed calls and applicability; Java nullability checks on Kotlin calls. |
| `vlie-infer-flow` | `vlie-inference-expressions` | Expression dispatch, assignment and control flow. |
| `vlie-infer-checks` | `vlie-inference-diagnostics` | Post-walk body diagnostic rules. |
| `vlie-infer` | `vlie-inference-bodies` | Tracked body inference engine; direct imports for forwarded items. |
| `vlie-cfg-core` | `vlie-cfg-model` | Graph representation and dataflow algorithms. |
| `vlie-cfg` | `vlie-cfg-queries` | Tracked flow queries and diagnostics. |
| `vlie-analysis-nav` | `vlie-analysis-symbols`; `vlie-analysis-suppression` | Symbol navigation and spelling; source suppression queries. |
| `vlie-analysis-jpms` | `vlie-analysis-modules`; `vlie-analysis-compilation`; `vlie-analysis-semantic-context`; `vlie-analysis-documentation`; `vlie-analysis-references` | Module graph, compiler environment, semantic checks, documentation and references. |
| `vlie-analysis-java-decl` | `vlie-analysis-declarations-java`; `vlie-analysis-inheritance-java` | Declarations and inheritance checks. |
| `vlie-analysis-java-meta` | `vlie-analysis-annotations-java`; `vlie-analysis-documentation-java`; `vlie-analysis-types-java` | Annotation, documentation and type checks. |
| `vlie-analysis-java-hir` | `vlie-analysis-hir-java` | HIR semantic checks. |
| `vlie-analysis-kotlin` | `vlie-analysis-declarations-kotlin`; `vlie-analysis-bodies-kotlin` | Declaration and body checks. |
| `vlie-analysis` | `vlie-analysis` | Public analysis facade, `all_diagnostics` composition (`SPC-0240`), `CostLedger` port (`src/driver/costs.rs`), and multi-file parallel `driver` (`SPC-0130`). |
| `vlie-ide-core` | `vlie-ide-symbols`; `vlie-ide-dependencies` | IDE symbol identity and navigation; dependency tracking. |
| `vlie-ide-view` | `vlie-ide-views`; `vlie-ide-library` | Read-only editor views; archive-backed library documents. |
| `vlie-ide-edit` | `vlie-ide-edit` | Editing primitives: transactions (`SPC-0350`), formatting, on-type indentation, imports, member stubs, overrides, and fix-provider contracts. |
| `vlie-ide-completion` | `vlie-ide-completion` | Code completion, override insertion, and inline suggestions (`SPC-0300`). |
| `vlie-ide-rename` | `vlie-ide-rename` | Symbol rename and file-move refactorings (`SPC-0360`). |
| `vlie-ide-change-sig` | `vlie-ide-parameter-edits` | Individual parameter edits. |
| `vlie-ide-refactor-sig` | `vlie-ide-change-signature` | Full Change Signature transaction. |
| `vlie-ide-refactor` | `vlie-ide-extract-local`; `vlie-ide-quick-fixes` | Extract Local and selection; built-in quick-fix registry. |
| `vlie-service` | `vlie-ide-diagnostics`; `vlie-ide-semantic-tokens`; `vlie-ide-indexes` | Diagnostics cache, tokens, indexes; call feature owners directly. |
| `vlie-ext-abi` | `vlie-extension-abi` | Runtime-neutral plugin interface. |
| `vlie-ext-starlark` | `vlie-extension-starlark` | Starlark extension runtime. |
| `vlie-ext-wasm` | `vlie-extension-wasm` | WebAssembly extension runtime. |
| `vlie-script` | `vlie-script`; `vlie-script-api` | Script execution and policy; host API and owned values. |
| `vlie-lsp-proto` | `vlie-lsp-protocol` | Protocol types, transport and middleware. |
| `vlie-lsp-runtime` | `vlie-lsp-session`; `vlie-lsp-scheduling` | Session state and workspace lifecycle; admission and scheduling. |
| `vlie-lsp` | `vlie-lsp` | LSP 3.18 request handlers, router, capability filter, and server entry point. |
| `vlie-mcp` | `vlie-mcp` | Stream-based Model Context Protocol adapter behind `EvalHost` with no direct analysis dependency (`SPC-0750`). |
| `vlied-output` | `vlied-output` | CLI output formats and stream handling. |
| `vlied-engine` | `vlied-engine`; `vlied-workspace-session` | Engine command orchestration; workspace session lifecycle. |
| `vlied` | `vlied`; `vlied-daemon` | Published engine entry point; background daemon transport and administration. |
| `vlie-fixtures` | `vlie-fixtures` | Fixture splitting, verdict hashing, reference compiler pins, and testdata utilities shared by conformance tools. |
| `vlie-xtask-core` | `vlie-xtask-core` | Shared workspace root, GitHub, reporting, and build-directory helpers for `xtask`. |
| `vlie-xtask-verify` | `vlie-xtask-verify` | Code generation (`codegen`) and repository verification (`verify`, lints, contribution, editor protocol) tasks. |
| `vlie-xtask-release` | `vlie-xtask-release`; `vlie-xtask-test-stores` | Release and packaging; test-store setup. |
| `vlie-xtask` | `vlie-xtask` | `cargo xtask` dispatcher forwarding engine jobs while linking no analysis crate (`REQ-9460`, `REQ-9461`). |
| `vlie-corpus` | `vlie-corpus`; `vlie-corpus-projects` | Upstream fixture checks; real-project corpus verification. |
| `vlie-oracle` | `vlie-oracle`; `vlie-verdict` | Compiler oracle; recorded verdict runner. |
| `vlie-bench-harness` | `vlie-bench-harness` | Shared LSP client, `javac` facts oracle, server installer, and benchmark recording harness. |
| `vlie-bench-servers` | `vlie-bench-servers`; `vlie-bench-scenarios` | Server adapters; benchmark scenario definitions. |
| `vlie-bench` | `vlie-bench` | Local latency, memory, and server comparison CLI and CI budget gates (`SPC-0830`). |

### Crate sizing, division, and release inlining rules

- **Target size and hard cap**: Production crates target a median near
  5,000 production lines (excluding tests) and stay below a hard ceiling
  of 15,000 production lines (including root `vlie`). Handwritten Rust
  source files under `crates/` and root `src/` stay below 3,000
  production lines (generated `generated.rs` AST files are exempt).
- **Documented cohesion exceptions**: Five cohesive production crates
  exceed 15,000 production lines and are explicitly capped in
  `tests/crates/vlie-testsuite/tests/it/crate_size.rs`:
  - `vlie` (cap 16,500): Cohesive thin client binary, daemon relay, and
    single-consumer coding-agent setup commands (`src/agent_setup/`),
    linking zero analysis crates.
  - `vlie-stubs` (cap 21,000): Cohesive bytecode, JAR,
    `jimage`/`ct.sym`, and Kotlin metadata decoder sharing binary
    archive tables and cache wire format.
  - `vlie-resolve` (cap 20,000): Cohesive Java/Kotlin import resolution,
    scope tower, declaration hierarchy, and constant-evaluation engine.
  - `vlie-lsp-runtime` (cap 18,000): Cohesive LSP session actor,
    workspace state machine, watch coordinator, and delivery scheduler.
  - `vlie-def-model` (cap 17,000): Cohesive declaration provider,
    canonicalization, and scoped type-index queries.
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
So building, checking, and releasing Vlie requires only the Rust,
JVM/Kotlin, Node.js, and auxiliary tools pinned in the root `mise.toml`
and no Python toolchain. Hot-loop tasks in `mise.toml` invoke
`vlie-corpus`, `vlie-bench`, and `vlie-oracle` directly to avoid nested
`cargo run` overhead while `cargo xtask <job>` remains the single CLI
entry point forwarding every job. Because `vlie-xtask`,
`vlie-xtask-core`, `vlie-xtask-verify`, and `vlie-xtask-release` link no
compiler or analysis crate, `cargo xtask codegen` builds and runs even
when `vlie-parser` or `vlie-core` does not compile, and edits to
analysis crates leave `vlie-xtask` nothing to recompile (`REQ-9461`).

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
`vlie-infer`), while leaving `diet_cst`, `full_cst`,
`lexer_diagnostics`, and `item_tree` independent of configuration
(`SPC-0250`).

### Processing pipeline

1. **Input and VFS (`vlie-vfs` -> `vlie-workspace` -> `vlie-salsa`)**:
   Disk changes enter at `Durability::MEDIUM` and editor buffer overlays
   at `Durability::LOW`. Updating a `SourceFile` bumps the Salsa
   revision and cancels in-flight read queries on other snapshots. For
   the ranged changes of an editor notification, `vlie-lsp` coalesces
   them into one edit and calls
   `vlie_parser::queries::edit_open_document` to preserve incremental
   reparse bases (`SPC-0170`); `SPC-0260` defines which notifications
   replace the text instead. Source file contents enter analysis through
   `vlie-vfs` (`REQ-1008`, `SPC-0140`), with `vlie-workspace` bridging
   VFS state into `vlie-salsa` (`SPC-0150`).
2. **Parsing (`vlie-parser`)**. `diet_cst` (LRU 1,024) skips method
   bodies and feeds `parser_diagnostics`, `item_tree`, Java and Kotlin
   declaration hashes, and module graphs. `full_cst` (LRU 64) supplies
   complete bodies for syntax checks, HIR lowering, and usage queries.
   The word filter lexes file contents directly. Background index
   builders execute no full parses of unopened files (`REQ-1007`).
   Background usage collection selects only open document views for
   semantic resolution; closed files contribute current archived usage
   lists. Resolution of an open Kotlin body can demand a full parse of a
   closed declaration whose type is inferred from its body (`SPC-0470`,
   `SPC-0300`). Syntax checks read only the materialized `SyntaxNode`
   and call no tracked query (`REQ-1006`).
3. **Declarations and persistent store (`vlie-def`, `vlie-stubs`,
   `vlie-store`)**: `item_tree` acts as the invalidation firewall
   between syntax and semantics, reading pre-populated entries from
   `vlie-store` (LMDB) when content hashes match. `workspace_type_index`
   combines workspace declarations and `ClasspathInput` archive indexes
   (`vlie-stubs`), with per-compilation views (`FileCompilations`,
   `SPC-0160`).
4. **Semantic and flow queries (`vlie-hir`, `vlie-resolve`,
   `vlie-infer`, `vlie-cfg`, `vlie-analysis`)**: `function_body` lowers
   CST bodies to HIR; `file_import_map` builds per-file imports;
   `inference` / `type_diagnostics` types bodies;
   `file_flow_diagnostics` runs CFG dataflow; `semantic_diagnostics`,
   `hir_diagnostics`, `module_diagnostics`, and
   `external::file_diagnostics` complete file diagnostics.
   `all_diagnostics` merges, filters, and sorts them, and
   `vlie_analysis::diagnostics_for` drives multi-file parallel execution
   over cloned `Db + Clone + Send` handles.
5. **Service and protocol layers (`vlie-service`, `vlie-lsp`, `vlie`)**:
   `vlie-service` resolves diagnostic severity and merges compilation
   views for CLI and LSP reporting, answers IDE queries, and maintains
   persisted per-file indexes (`text_search`, `workspace_symbols`,
   `declarations`, `usages`, and `vlie-resolve`'s `word_filter` and
   `subtype_edges`). `vlie-lsp` and the `vlie` CLI translate service and
   driver outputs without holding external locks across Salsa calls
   (`REQ-1013`).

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

CLI and LSP call the same `vlie-service` functions,
`vlie-analysis::driver`, and Salsa queries so results carry the same
meaning across interfaces (`REQ-1009`). Protocol adapters translate
requests, positions, and wire formats only and own no semantic rules
(`REQ-1010`).

Java calls use the JLS overload phases in `vlie-infer::walk::overload`.
Kotlin calls use `walk::kotlin_call` and the ordered scope tower from
`vlie-resolve`. Both use the body-local constraint engine and
declaration queries (SPC-0550, SPC-0570).

Vlie implements its own native Rust semantic model (`vlie-types`,
`vlie-def`, `vlie-hir`, `vlie-resolve`, `vlie-infer`, `vlie-cfg`,
`vlie-analysis`, `vlie-service`) rather than embedding an existing IDE
analysis API or JVM compiler frontend so analysis remains zero-JVM,
Salsa-incremental, headless, and exposed through one stable service API
across interfaces; accuracy against `javac` and `kotlinc` is verified
through compiler-conformance testing (`vlie-oracle`, `vlie-corpus`, and
`tests/diagnostics`).

Normal analysis never starts a JVM; only build synchronization
(`vlie sync`, trusted pre-answer sync for an absent or stale model, or
trusted LSP sync) invokes Gradle, Maven, or Bazel to produce
`.vlie/project.json` (`REQ-1011`, `REQ-0756`, `REQ-0678`, `REQ-9519`).
Every build-execution path checks workspace trust in `vlie-project`
before spawning Gradle, Maven, Bazel, or a wrapper script. The extension
discovery gate in `vlie-workspace` checks the same workspace trust
decision before evaluating repository-supplied processors and scripts
(SPC-0330). Keeping normal analysis zero-JVM avoids requiring a JDK
runtime for startup or distribution and keeps cold start fast, because
Rust-native bytecode stubs (`vlie-stubs`, `SPC-0730`) provide the
declaration facts needed for resolution and type checking without
executing bytecode. The trade-off is maintaining Vlie's own class-file,
JAR, and `jimage` readers plus the shared LMDB stub cache (`SPC-0175`),
and requiring `vlie sync` for build-generated sources unless modeled by
a live extension (`SPC-0330`, `SPC-0331`).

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

Every workspace crate (the root `vlie` package, all 103 crates grouped
under `crates/`, and all 35 test crates under `tests/crates/`) inherits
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
  `vlie_types::kind::Type::new_raw`,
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
  `crates/app/vlie-lsp-proto/src/edits.rs`), the wire map is constructed
  directly at that boundary under a reasoned
  `#[expect(clippy::disallowed_types, ...)]`.
- **Library I/O and process teardown isolation:** Library crates, the
  library halves of the command-line packages, and test harnesses log
  exclusively through `tracing`, with no `log` dependency and zero
  `print_stdout`/`print_stderr` suppressions, protecting `vlie lsp`'s
  stdio JSON-RPC stream and stderr pipes (`REQ-8876`). A library hands
  what its caller must show back as data or through a caller-supplied
  sink: `vlie_workspace::apply_classpath` returns each
  `ClasspathWarning`, `vlie_analysis::forcing_totals` returns the
  forcing pass's measurements, `vlied::run_check_scoped` and
  `vlied::Session::open` deliver classpath and extension warnings to the
  caller's sink at discovery, and
  `vlie_project::SyncOptions::with_progress` takes the caller's sink for
  sync progress lines. Only the four CLI binary crate roots
  (`crates/tools/vlie-xtask/src/main.rs`,
  `crates/tools/vlie-bench/src/main.rs`,
  `crates/tools/vlie-oracle/src/main.rs`,
  `crates/tools/vlie-corpus/src/main.rs`) declare crate-root
  `#![expect(clippy::print_stdout|print_stderr, reason = "...")]`, so
  only modules those roots declare print; `vlie-corpus`'s library keeps
  only the shared, non-printing `rusage` module. `vlie` and `vlied`
  expect neither lint: they write through `writeln!` and handle a failed
  write. `workspace_lints.rs` scans workspace Rust sources for actual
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
  variants (such as `NestedCall` payloads in `vlie-infer`'s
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
`pgo` do the same for the other pipelines. The caches of the repository
have a budget of 10 GB, and `ci retire-caches` keeps the newest of each
family of keys. On a push to `main` it runs once every job that saves a
cache has ended, outside the required check, by the rules of the newest
`main`. `tests/crates/vlie-xtask-tests/tests/it/workflow_rules.rs` holds
every workflow and action to the shared rules, such as a time limit for
each job, a lock file for each Cargo command, a name that starts with
the group of the workflow, and a checksum for each download.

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
`editors/`, `guide/`, or `grammars/` that tests of `vlie-service` or
`vlie-xtask` read selects the tests of that crate (`test_readers` in
`crates/tools/vlie-xtask-verify/src/verify/scope.rs`), in CI as well.
`--fast` tests the changed crates and those that name a changed file
itself. No step inherits `VLIE_GOLD_ONLY` or `UPDATE_EXPECT`. The
verifier’s changed-path tests construct temporary Git repositories with
their own identity, excluding inherited system, global, and
command-scoped Git configuration when building the fixture history.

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
without Cargo's lock file, and deleting `fingerprint/` before outputs so
an interrupted sweep stays rebuildable. `cargo xtask worktree-seed`
keeps the modification times of the files it copies, so Cargo rebuilds
each crate whose sources are newer than the donor's build; it replaces
an existing profile only with `--force`, and refuses while a build holds
either profile.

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
