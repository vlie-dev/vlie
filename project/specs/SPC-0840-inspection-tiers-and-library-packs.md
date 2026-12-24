---
id: SPC-0840
artifact: spec
status: live
revised: 2026-12-24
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

# Inspection tiers and library inspection packs

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state    | **Partially implemented**                                                                                                                                                                                                                                                                                                            |
| Owning crates / modules | `vlie-starlark` (`lib.rs`, `manifest.rs`, `engine.rs`, `api.rs`), `vlie-workspace::extensions`, `vlie-def::extensions`, `vlie-analysis`, `vlie-lsp` (`diagnostics.rs`, `delivery.rs`), `extensions/lombok/`, `vlie-bench` (`bench/edit.rs`), `vlie::Session::enable_all_diagnostics`, `vlie-salsa` (`DiagnosticsConfig::enable_all`) |

## Scope

This specification defines how Vlie places inspections beyond compiler parity across three architectural homes (the Rust binary, WebAssembly library packs, and repository Starlark rules), how Vlie executes incremental source-based diagnostics and Starlark processor plugins, and the architectural constraints, trade-offs, and reversal conditions governing placement and library inspections. Diagnostic codes and `.vlie.toml` `[lint]` configuration live in `SPC-0250` and `SPC-0770`; the Starlark extension runtime lives in `SPC-0330`.

## Boundary

This specification governs the owning workspace crate(s) listed in `## Status`. Callers interact exclusively through the public traits, Salsa queries, and data structures documented in `## Behaviour`; cross-layer dependencies follow the workspace layer hierarchy enforced by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

```mermaid
flowchart TD
 SRC["Source files (Java / Kotlin)"] --> CORE["Rust core Salsa queries (vlie-parser, vlie-def, vlie-infer, vlie-cfg, vlie-analysis)"]
 LOMBOK["Bundled / project Starlark plugin (vlie-starlark, kinds = ['plugin'])"] -->|"Java synthetic members + diagnostics"| DEF["vlie-def::extensions"]
 DEF --> CORE
 CORE --> DIAG["Incremental diagnostics via all_diagnostics (vlie check, vlie lsp)"]
```

### Placement model

A check's placement follows what it inspects, never what an extension interface exposes at a given moment, and each bug pattern has one canonical implementation (`REQ-1419`, `REQ-1423`, `REQ-1444`, `REQ-7140`):

| Place             | Owns                                                                                                 | Runtime / language                                                                                                            | Implemented surface                                                                                                 |
| ----------------- | ---------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| The `vlie` binary | Language and JDK/stdlib compiler-parity checks, built-in advisory checks, and core semantic analyses | Rust                                                                                                                          | Compiler parity and sixteen built-in advisories (`J43001`–`J43006`, `J50001`–`J50003`, `J54001`–`J54006`, `K46001`) |
| Library packs     | Checks, fixes, and plugins for one third-party library or framework                                  | WebAssembly packs for third-party library checks and fixes; bundled or project Starlark for Java annotation-processor plugins | Bundled and project Starlark processor plugins (`extensions/lombok/` and `.vlie/extensions/`)                       |
| Repository rules  | One repository's own conventions                                                                     | Starlark source in the repository (`[starlark].rule_dirs`, no build step)                                                     | None (`vlie-starlark` accepts `kinds = ["plugin"]` only)                                                            |

#### Canonical suppression and configuration boundary

Each canonical check answers to the existing foreign suppression names and rule identifiers that Java source code carries for that bug pattern, so one finding reports per defect without breaking existing inline suppressions (`REQ-7140`). Project configuration under `[lint.rules]` stays keyed by Vlie diagnostic code.

#### Placement trade-offs and reversal conditions

- **WebAssembly fuel metering versus epoch interruption**: WebAssembly library packs use `wasmtime` fuel metering rather than epoch interruption to enforce repeatable step budgets (`REQ-1428`), accepting a 2-3x fuel-metering overhead (alongside NaN canonicalization and deterministic relaxed SIMD costs). This split between WebAssembly library packs and Starlark repository rules reverses if `wasmtime` cannot preserve deterministic fuel counts for one pack and input across machines so `REQ-1428` fails, or if library maintainers overwhelmingly ship thin Starlark wrappers so one runtime suffices.
- **Incremental source-based execution**: Running inspections directly on source avoids compilation and batch latency, at the cost of requiring source-level symbol resolution, type inference, control-flow graphs, and dataflow analyses. This choice reverses if source analyses miss the editor latency budget for keystroke feedback, or if bytecode-only defect classes such as concurrency bugs outrank real-time feedback for users.
- **Library inspection delivery phases and embedded parsers**: Library inspections follow a three-phase delivery constraint—structural checks, single-file semantic checks, and cross-file Salsa-backed checks—and checks over embedded expression or query languages such as SpEL and JPQL carry the cost of embedded mini-parsers. If cross-file library inspections fail the corpus latency budget, cross-file checks fall back to batch execution.

### What runs today

- **Incremental source-based execution (`REQ-7205`)**: Every implemented diagnostic runs directly on source inside Salsa tracked stage queries (`vlie-parser`, `vlie-resolve`, `vlie-infer`, `vlie-cfg`, `vlie-analysis`) with no bytecode compilation step and no whole-project batch prerequisite. Both `vlie check` and `vlie lsp` read the reports of the untracked diagnostic composer through the analysis driver. In editor sessions, `vlie lsp` (`crates/vlie-lsp/src/diagnostics.rs` and `crates/vlie-lsp/src/delivery.rs`) refreshes diagnostics incrementally on `textDocument/didChange` in both push mode (200 ms debounce) and pull mode (`textDocument/diagnostic` with a content-hashed `resultId`).
- **Built-in language and JDK/stdlib diagnostics (`REQ-1423`)**: All implemented Java and Kotlin compiler-parity checks and the sixteen implemented built-in advisories (`J43001`–`J43006`, `J50001`–`J50003`, `J54001`–`J54006`, `K46001`) run in Rust inside the core analysis crates.
- **Bundled and project Starlark processor plugins**:
- `crates/vlie-starlark` parses and validates `vlie-extension.toml` manifests (`API_VERSION = 1.4.0`, `kinds = ["plugin"]`, rejecting unknown fields and unsupported kinds) and evaluates `members(cls)` under deterministic statement and heap budgets (`Budget`).
- `extensions/lombok/` (`vlie-extension.toml` and `lombok.star`) is compiled into the binary and models Lombok 1.18 synthetic members, modifier and annotation changes, `val`/`var`, `@SneakyThrows`, `@ExtensionMethod`, `@Delegate`, `@FieldNameConstants`, `lombok.config`, and plugin-emitted diagnostics (`J33059`, `J33060`).
- `crates/vlie-workspace/src/extensions.rs` discovers project extensions under `.vlie/extensions/<dir>/` (rejecting symlinks, oversized files, and duplicate IDs) and applies `.vlie.toml` `[extensions].enable` and `[extensions].disable`.
- `crates/vlie-def/src/extensions.rs` activates plugins per Java compilation via `[enable].processor` (matching `META-INF/services/javax.annotation.processing.Processor`) or `[enable].always`. In the current crate graph, `vlie-def` links `vlie-starlark` directly.
- `vlie-extension.toml` parses optional `[enable].library = "group:artifact"` and `library_versions` metadata (`crates/vlie-starlark/src/manifest.rs:200-220`) in addition to the active `[enable].processor` and `[enable].always` triggers.
- **Failure isolation for processor plugins**: When a Starlark processor plugin raises an error, exceeds its statement or heap budget, or returns an invalid member, the class receives none of that plugin's members and reports `J33058 ExtensionFailed` while all other analysis continues (`REQ-1448`).

### Edit latency evaluation (`REQ-7112`)

`cargo xtask bench edit` evaluates the 50 ms budget for recomputing a changed file's diagnostics. It loads a corpus project in process, analyzes every file once, inserts a statement into the first method body of the median-size Java file, and times `Session::diagnostics` for that file alone; the minimum over `--runs` is the `body:file` figure. The report prints each project's figure with a `within` or `OVER` verdict against `EDIT_BUDGET` (50 ms) and the work each phase re-ran.

- `--all-diagnostics` calls `Session::enable_all_diagnostics` before the initial analysis, which clears disabled rules and categories and the severity floor, turns linting of generated files on and gives every configurable code a level, so the measurement includes every off-by-default advisory that exists.
- `--check` exits non-zero when any project's `body:file` minimum exceeds the budget, naming the project, the edited file and the figure.
- The timing is a local evaluation and no CI job gates it, because absolute timings on shared runners are noisy. The verdict holds for the advisory catalog present when it is measured, so it is measured again as the catalog grows.

#### Latest figures

The budget does not hold on the probe set. Measured with `--all-diagnostics --runs 3` at revision `48d6fbd5` with this evaluation's changes applied, `dist` profile, auto worker count, warm stub cache, linux aarch64 with 6 available cores:

| Project            | `body:file` minimum | Verdict      |
| ------------------ | ------------------- | ------------ |
| `disruptor`        | 11,114.3 ms         | over         |
| `hikaricp`         | 47.5 ms             | within       |
| `vavr`             | 115,682.2 ms        | over         |
| `jackson-databind` | 141,422.4 ms        | over         |
| `pmd`              | no figure           | not measured |

The machine carried a load average of 100 to 165 from unrelated processes, so the times are inflated and are not a baseline for comparing changes. The `hikaricp` project model is partial because its build fails in one step. `pmd` has no figure: its run did not finish within one hour on that machine.

## Failure paths

Invalid CLI arguments, unreadable configuration files, missing toolchains, or unavailable external tools return structured non-zero exit statuses and actionable error messages rather than panicking. Partial workspace or per-file failures isolate the failing unit and report diagnostics cleanly.
