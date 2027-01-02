---
id: SPC-0840
artifact: spec
status: live
revised: 2026-12-28
states:
  [
    REQ-1419,
    REQ-1423,
    REQ-1444,
    REQ-1427,
    REQ-1428,
    REQ-1429,
    REQ-1430,
    REQ-1431,
    REQ-1432,
    REQ-1433,
    REQ-1434,
    REQ-7112,
    REQ-7140,
    REQ-7147,
    REQ-7205,
    REQ-7250,
    REQ-7251,
    REQ-7253,
    REQ-7254,
    REQ-7255,
    REQ-7256,
  ]
---

# Inspection placement and incremental source-based diagnostics

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented** for diagnostics built into the binary and Starlark processor plugins. Scripts and transforms add none, and the WebAssembly runtime admits import-only components                                                                                                                                                                                                                                                                                                                                                                                                               |
| Owning crates / modules | `vlie-extension-abi` (data model and `API_VERSION`), `vlie-extension-starlark` (`lib.rs`, `manifest.rs`, `engine.rs`, `rules.rs`, `convert.rs`), `vlie-extension-wasm`, `vlie-workspace-extensions::extensions`, `vlie-workspace-extensions::rules`, `vlie-extension-declarations::extensions`, `vlie-analysis-modules` (`class_files.rs`), `vlie-lsp-protocol` (`diagnostics.rs`), `vlie-lsp-session` (`delivery.rs`), `extensions/lombok/`, `vlie-bench` (`bench/edit.rs`), `vlied_check::Session` (`crates/app/vlied-check/src/session.rs`), `vlie-salsa` (`DiagnosticsConfig::enable_all`) |

## Scope

This specification defines where Vlie's diagnostics are implemented (the
Rust binary, Starlark processor plugins, and failures of admitted
WebAssembly components), how they run incrementally on source, and how
the edit latency budget is evaluated. Diagnostic codes and `.vlie.toml`
`[lint]` configuration live in `SPC-0250` and `SPC-0770`, source
suppression lives in `SPC-0240`, the Starlark extension runtime lives in
`SPC-0330`, and the WebAssembly binding of the extension interface lives
in `SPC-0333`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

```mermaid
flowchart TD
 SRC["Source files (Java / Kotlin)"] --> CORE["Rust core Salsa queries (vlie-parse-queries, vlie-declaration-index, vlie-inference-bodies, vlie-cfg-queries, vlie-analysis)"]
 LOMBOK["Bundled / project Starlark plugin (vlie-extension-starlark, kinds = ['plugin'])"] -->|"Java synthetic members + diagnostics"| DEF["vlie-extension-declarations::extensions"]
 WASM["Admitted WebAssembly component (vlie-extension-wasm)"] -->|"call failure"| DEF
 DEF --> CORE
 CORE --> DIAG["Incremental diagnostics via all_diagnostics (vlie check, vlie lsp)"]
```

### Placement model

A check's placement follows what it inspects, and each check has one
implementation (`REQ-1419`, `REQ-7140`):

| Place             | Owns                                                                                                              | Language | Implemented surface                                                                                                             |
| ----------------- | ----------------------------------------------------------------------------------------------------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------- |
| The `vlie` binary | Language and JDK/stdlib compiler-parity checks, built-in advisory checks, and core semantic analyses (`REQ-1423`) | Rust     | Compiler parity and seventeen built-in advisories (`J43001`–`J43006`, `J50001`–`J50003`, `J54001`–`J54006`, `K46001`, `K50001`) |
| Processor plugins | The members a Java annotation processor generates, and the diagnostics it reports                                 | Starlark | The bundled `extensions/lombok/` and project plugins in `.vlie/extensions/`                                                     |

`Manifest::parse` accepts the kinds `plugin`, `script`, and `transform`
and refuses any other. Scripts and transforms run on demand and add no
diagnostic (`SPC-0330`). Project configuration under `[lint.rules]` is
keyed by Vlie diagnostic code.

Running on source needs no compiled classes, so a diagnostic is
available while a file is edited. It relies on Vlie's own symbol
resolution, type inference, control-flow graphs, and dataflow analyses.

### What runs today

- **Incremental source-based execution (`REQ-7205`)**: Every implemented
  diagnostic runs directly on source inside Salsa tracked stage queries
  (`vlie-parse-queries`, `vlie-name-resolution`,
  `vlie-inference-bodies`, `vlie-cfg-queries`, `vlie-analysis`) with no
  bytecode compilation step and no whole-project batch prerequisite.
  Both `vlie check` and `vlie lsp` read the reports of the untracked
  diagnostic composer through the analysis driver. In editor sessions,
  `vlie lsp` (`crates/app/vlie-lsp-protocol/src/diagnostics.rs` and
  `crates/app/vlie-lsp-session/src/delivery.rs`) refreshes diagnostics
  incrementally on `textDocument/didChange` in both push mode (200 ms
  debounce) and pull mode (`textDocument/diagnostic` with a
  content-hashed `resultId`).
- **Built-in language and JDK/stdlib diagnostics (`REQ-1423`,
  `REQ-7140`)**: All implemented Java and Kotlin compiler-parity checks
  and all seventeen implemented built-in advisories (`J43001`–`J43006`,
  `J50001`–`J50003`, `J54001`–`J54006`, `K46001`, `K50001`) run in Rust
  inside the core analysis crates. Each built-in advisory declares a
  preferred `Vlie` suppression name alongside its foreign-tool aliases
  in `vlie-diagnostics`'s descriptor table (`SPC-0780`), never in a pack
  manifest, verified by
  `tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs`,
  `crates/analysis/vlie-analysis-suppression/src/suppression.rs`, and
  the suppression gold fixtures under `tests/diagnostics/`.
- **Repository Starlark rule discovery and loading libraries
  (`REQ-1433`, `REQ-8894`)**:
  `crates/workspace/vlie-workspace-extensions/src/rules.rs` walks
  `[starlark].rule_dirs` (defaulting to `[".vlie/rules"]`) in order,
  collects `*.star` files sorted by path with their text,
  `vlie_core::ContentHash`, and origin (`Bundled` or `User`), and
  `crates/ext/vlie-extension-starlark/src/rules.rs` evaluates each file
  in the sandboxed plugin globals with no manifest or build step.
  Neither `vlie check` nor `vlie lsp` invokes these library functions,
  so repository rule files produce no diagnostics.
- **Bundled and project Starlark processor plugins**:
- `crates/ext/vlie-extension-starlark` parses and validates
  `vlie-extension.toml` manifests (API versions `2.0.0` and `1.5.0`,
  rejecting unknown fields and unsupported kinds) and evaluates
  `members(cls)` under deterministic tick and heap budgets (`Budget`).
- `extensions/lombok/` (`vlie-extension.toml` and `lombok.star`) is
  compiled into the binary and models Lombok 1.18 synthetic members,
  modifier and annotation changes, `val`/`var`, `@SneakyThrows`,
  `@ExtensionMethod`, `@Delegate`, `@FieldNameConstants`,
  `lombok.config`, and plugin-emitted diagnostics (`J33059`, `J33060`).
- `crates/workspace/vlie-workspace-extensions/src/extensions.rs` loads
  trusted project extensions under `.vlie/extensions/<dir>/` (rejecting
  symlinks, oversized files, and duplicate IDs) and applies `.vlie.toml`
  `[extensions].enable` and `[extensions].disable`.
- `crates/frontend/vlie-extension-declarations/src/extensions.rs`
  activates plugins per Java compilation via `[enable].processor`
  (matching `META-INF/services/javax.annotation.processing.Processor`)
  or `[enable].always`. `vlie-extension-declarations` calls the
  database’s `ExtensionHost` through `vlie-extension-abi`.
  `vlie-workspace-extensions` installs the Starlark and Wasmtime
  implementations together. The Wasmtime runtime admits pinned binary
  components to the import-only WIT world (`SPC-0333`).
- `Manifest::parse` validates the optional
  `[enable].library = "group:artifact"` and `library_versions` metadata.
  Activation reads only `[enable].processor` and `[enable].always`.
- **Failure isolation for processor plugins**: When a Starlark processor
  plugin raises an error, exceeds its tick or heap budget, or returns an
  invalid or unsupported member or fact, the class receives none of that
  plugin's members or facts and reports `J33058 ExtensionFailed` while
  all other analysis continues (`REQ-1448`).

### Edit latency evaluation (`REQ-7112`)

`cargo xtask bench edit` evaluates the 50 ms budget for recomputing a
changed file's diagnostics. It loads a corpus project in process via
`vlied_check::Session`, analyzes every file once, and walks outward from
the median-size `.java` or `.kt` file until it finds a method or
function block body to edit. It inserts a statement into that body and
times from before `Session::set_text` through `Session::diagnostics` for
that file alone and for the whole project; the minimum over `--runs` is
the `body:file` figure. The report prints each project's figure with a
`within` or `OVER` verdict against `EDIT_BUDGET` (50 ms) and separates
the work each phase re-ran between the single-file refresh
(`<edit>:file:rerun:<phase>:<counter>`) and the project refresh
(`<edit>:project:rerun:<phase>:<counter>`).

- `vlied_check::Session`, `vlied_watch` watch mode, and `vlie-lsp`
  workspace pulls share `vlie_ide_diagnostic_reports::DiagnosticCache`,
  which retains complete (`!report.partial`) per-file reports and each
  file's `CrossFileSurface`
  (`vlie_ide_invalidation::file_declaration_hash` plus Kotlin
  `function_contract` effects), cross-file `related` file targets, and
  pre-deduplication `J06010` source-path miss status.
  `vlied_check::Session` also retains `CompletedClassFiles` per analyzed
  file. A body-only edit that leaves the edited file's cross-file
  surface equal invalidates only the edited file, any cached file whose
  diagnostics carry a `related` location into it, and any cached file
  with a pre-deduplication `J06010` source-path miss; untouched files
  reuse their retained reports and completed class files without
  re-parsing, re-lowering, re-inferring, or re-checking evicted Salsa
  memos. Partial reports are never retained, so transient failures retry
  on the next pass. Declaration edits, Kotlin expression-body or
  contract edits, membership changes, availability changes, and
  configuration updates clear the retained cache so dependent files
  recompute.
- `Session::diagnostics` scopes class-file diagnostics to the requested
  file set through `CompletedClassFiles::subset`, so a single-file
  refresh never scans untouched workspace files.
- `--all-diagnostics` calls `Session::enable_all_diagnostics` before the
  initial analysis, which clears disabled rules and categories and the
  severity floor, turns linting of generated files on and gives every
  configurable code a level, so the measurement includes every
  off-by-default advisory that exists.
- `--check` exits non-zero when any project's `body:file` minimum
  exceeds the budget, naming the project, the edited file and the
  figure.
- The timing is a local evaluation and no CI job gates it, because
  absolute timings on shared runners are noisy. The verdict holds for
  the advisory catalog present when it is measured, so it is measured
  again as the catalog grows.

#### Latest figures

Measured with `--all-diagnostics --runs 3` at revision `48d6fbd5`,
`dist` profile, auto worker count, warm stub cache, linux aarch64 with 6
available cores:

| Project            | `body:file` minimum | Verdict      |
| ------------------ | ------------------- | ------------ |
| `disruptor`        | 11,114.3 ms         | over         |
| `hikaricp`         | 47.5 ms             | within       |
| `vavr`             | 115,682.2 ms        | over         |
| `jackson-databind` | 141,422.4 ms        | over         |
| `pmd`              | no figure           | not measured |

The machine carried a load average of 100 to 165 from unrelated
processes, so the times are inflated and are not a baseline for
comparing changes. The `hikaricp` project model is partial because its
build fails in one step. `pmd` has no figure: its run did not finish
within one hour on that machine. No `dist`-profile probe run is recorded
for the current revision.

## Failure paths

Invalid CLI arguments, unreadable configuration files, missing
toolchains, or unavailable external tools return structured non-zero
exit statuses and actionable error messages rather than panicking.
Partial workspace or per-file failures isolate the failing unit and
report diagnostics cleanly.
