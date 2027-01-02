---
id: SPC-0830
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-2043,
    REQ-0774,
    REQ-9463,
    REQ-1338,
    REQ-1339,
    REQ-1340,
    REQ-1476,
    REQ-3900,
    REQ-3901,
    REQ-3902,
    REQ-3903,
    REQ-3904,
    REQ-3908,
    REQ-3909,
    REQ-3910,
    REQ-3912,
    REQ-3913,
    REQ-3914,
    REQ-3915,
    REQ-3916,
    REQ-3917,
    REQ-3918,
    REQ-3919,
    REQ-3920,
    REQ-7032,
    REQ-7060,
    REQ-7061,
    REQ-7062,
    REQ-7373,
    REQ-7374,
    REQ-7411,
    REQ-7413,
    REQ-7415,
    REQ-7416,
    REQ-7417,
    REQ-7426,
    REQ-7427,
    REQ-7928,
    REQ-7929,
    REQ-8077,
    REQ-8127,
    REQ-8132,
    REQ-8530,
    REQ-8539,
    REQ-8555,
    REQ-8874,
    REQ-8875,
    REQ-8876,
    REQ-8877,
    REQ-8934,
    REQ-8960,
    REQ-8973,
    REQ-9885,
    REQ-9886,
  ]
---

# Performance targets and measurement instruments

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Partially implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| Owning crates / modules | `crates/base/vlie-runtime/src/{counters,phase_spans,stage_spans,alloc_stats,depth}.rs`, `crates/analysis/vlie-analysis-symbols/src/counters.rs`, `crates/analysis/vlie-analysis/src/driver.rs`, `crates/base/vlie-salsa/src/lib.rs`, `crates/app/vlied/src/{main,lib,bench}.rs`, `crates/app/vlied-logging/src/logging.rs`, `crates/tools/vlie-bench/src/bench/`, `crates/tools/vlie-bench-harness/src/{compare,worktree_pair,budgets,record,soak}.rs`, `crates/tools/vlie-bench-interactive/src/lsp.rs`, `crates/tools/vlie-bench-servers/src/servers/`, `crates/tools/vlie-xtask/src/main.rs`, `crates/tools/vlie-xtask-verify/src/check_jobs.rs`, `crates/tools/vlie-xtask-release/src/pgo.rs`, `crates/tools/vlie-xtask-release/src/pgo/`, `crates/tools/vlie-xtask-release/src/release/pgo_train.rs`, `crates/tools/vlie-xtask-release/src/release/pgo_train/`, `crates/tools/vlie-real-project-corpus/src/rusage.rs`, `tests/crates/vlie-testsuite/tests/{counts,disabled_checks,body_scaling}.rs`, `crates/syntax/vlie-syntax/src/positioning.rs`, `crates/analysis/vlie-cfg-model/src/{bitset,counters}.rs`, `crates/frontend/vlie-hir-model/src/scope_index.rs`, `crates/app/vlie-lsp-protocol/src/logging.rs`, `Cargo.toml`, `crates/tools/vlie-xtask-release/src/release/first_use.rs`, `crates/tools/vlie-xtask-release/src/release/server.rs`, `.github/workflows/{ci,release,release-prepare,release-build,release-package,first-use,release-verify,lsp-budgets,kotlin-probes,nightly,memory}.yml` |

## Scope

This specification defines Vlie's performance targets, deterministic CI
work counters, runtime timing and memory instruments, local benchmark
harnesses, build profiles, and measurement reporting rules. CI checks
deterministic work counts and the two memory budgets on a fixed
reference workspace. Nightly CI gates LSP request latency, formatting a
corpus file of up to 1,000 lines, the 5,000-edit soak, first-use
diagnostic latency, and in-process keystroke reparse latency, and runs
`bench check` and `bench edit` on the Kotlin and mixed probe projects,
retaining their JSON records. Release verification also gates first-use
diagnostic latency. Other benchmarks measure wall-clock latency and
resident memory locally. No benchmark runs on a pull request or in the
merge queue.

Cross-server Java LSP benchmarking (`cargo xtask bench servers`) is
delegated to `SPC-0831`. LSP request latency budgets and protocol-level
metrics are specified in `SPC-0260` and `SPC-0264`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Measurement surfaces

| Surface                                                | Owning location                                                                                                         | What it reports                                                                                                                                                                                                                        |
| ------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie check` timing lines                              | `crates/app/vlied/src/command.rs`, `crates/app/vlied-check/src/check.rs`, `crates/app/vlied-check/src/check/metrics.rs` | Whole-run wall time split by startup step, stub decode, file analysis, and worker count/source                                                                                                                                         |
| `VLIE_PHASES=1`                                        | `vlie-diagnostics::phase_spans`, `crates/app/vlied/src/timings.rs`, `vlie-analysis::driver`                             | Eight phase rows (self time + counted work), per-diagnostic check execution counts, and the forcing pass's `estimate` / `force` records from `vlie_analysis::forcing_totals`; also enables phase spans for `vlie lsp` (`vlie/metrics`) |
| `VLIE_MEMORY=1`                                        | `vlie-salsa::memo_usage`, `crates/app/vlied/src/command.rs`                                                             | Salsa memo count and inline + metadata byte floor after analysis                                                                                                                                                                       |
| `VLIE_TIMINGS=1` / `<path>`                            | `crates/app/vlied/src/timings.rs`, `crates/app/vlied-check/src/check.rs`, `crates/app/vlied-check/src/check/metrics.rs` | Per-file wall time, line count, and body count as a concentration summary on stderr or JSON lines at `<path>`                                                                                                                          |
| `VLIE_ALLOC_STATS=1`                                   | `vlie-runtime::alloc_stats`, `crates/app/vlied/src/allocator.rs`                                                        | Process allocation totals and per-thread attributed spans (11 `Phase` variants) when built with `--features alloc-stats`                                                                                                               |
| `cargo xtask bench api-change`                         | `vlie-bench/src/bench/api_change.rs`, `vlie-bench/src/bench/api_change/text.rs`                                         | One Java API change in three mixed corpus projects, as a verified transaction and as text edits: compiler errors, tool calls, bytes exchanged, files changed, and edit time (`REQ-1418`)                                               |
| `cargo xtask bench attach`                             | `vlie-bench/src/bench/attach.rs`                                                                                        | Warm-daemon sibling worktree attach on a generated 10,000-file pair with 10 changes (`--files`, `--changes`, `--scaling`): time to first diagnostics against the 200 ms budget and daemon RSS delta                                    |
| `cargo xtask bench check`                              | `vlie-bench/src/bench/check.rs`                                                                                         | Repeated `vlie check` runs on the multilingual probe set (min, spread, peak RSS, memo bytes, stub cache size, and `--jobs 1` phase breakdown)                                                                                          |
| `cargo xtask bench daemon`                             | `vlie-bench/src/bench/daemon.rs`                                                                                        | Cold-process and warm-daemon wall-time minima and spread for a one-file check, references, rename preview, and workspace symbol search on `disruptor`, `hikaricp`, `vavr`, `jackson-databind`, and `pmd` (`REQ-0774`)                  |
| `cargo xtask bench delta`                              | `vlie-bench/src/bench/delta.rs`                                                                                         | Warm in-process worktree delta of a generated 10,000-file pair with 10 changes, against the 20 ms budget                                                                                                                               |
| `cargo xtask bench edit`                               | `vlie-bench/src/bench/edit.rs`                                                                                          | File-open latency (`vlie check --file`) and warm in-process body/signature edit latency + rerun counters (`vlied_check::Session`)                                                                                                      |
| `cargo xtask bench parse`                              | `vlie-bench/src/bench/parse.rs`                                                                                         | In-process Java or Kotlin parser throughput (`MB/s`, `files/s`) over a source corpus, in full, diet, or paired compare mode                                                                                                            |
| `cargo xtask bench flow`                               | `vlie-bench/src/bench/flow.rs`                                                                                          | In-process per-body latency of CFG construction, definite assignment, liveness and reachability (p50/p95/p99/max vs. budget)                                                                                                           |
| `cargo xtask bench infer`                              | `vlie-bench/src/bench/infer.rs`                                                                                         | In-process per-body cold type inference latency (p50/p95/p99/max vs. 1 ms target)                                                                                                                                                      |
| `cargo xtask bench format`                             | `vlie-bench/src/bench/format.rs`                                                                                        | In-process formatting latency of one file, parse through print, against the 100 ms budget for 1,000 lines                                                                                                                              |
| `cargo xtask bench keystroke`                          | `vlie-bench/src/bench/keystroke.rs`                                                                                     | In-process incremental reparse latency (`Full` and `Diet` trees, minimum/p50/p95 vs. whole parse, declined count)                                                                                                                      |
| `cargo xtask bench workspace` + `vlie bench workspace` | `vlie-bench/src/bench/workspace.rs`, `crates/app/vlied/src/bench.rs`                                                    | Workspace startup against the 50,000-file targets, peak/closed RSS, edit re-analysis time, and per-file retained bytes for never-evicted queries                                                                                       |
| `cargo xtask bench lsp`                                | `vlie-bench-interactive/src/lsp.rs`                                                                                     | End-to-end `vlie lsp` stdio session latencies: cold start, index time, keystroke p95, warm-up, and p50/p95 for 23 LSP requests                                                                                                         |
| `vlie-bench bench references`                          | `vlie-bench/src/bench/references.rs`                                                                                    | Exact-answer Java, Kotlin, and mixed references, index wait, time to first partial result, complete answer, repeat p50/p95, and edit latency                                                                                           |
| `vlie-bench bench memory --binary <vlie>`              | `vlie-bench/src/bench/memory.rs`, `vlie-lsp/src/debug.rs`                                                               | Three LSP RSS checkpoints with ranked query memos and cold batch peak RSS on 50,000 sources                                                                                                                                            |
| `cargo xtask bench compare <base> <change>`            | `vlie-bench-harness/src/compare.rs`                                                                                     | Markdown regression table, changed work counters, condition mismatch warnings, and `cargo flamegraph` commands                                                                                                                         |
| `cargo xtask bench servers`                            | `vlie-bench-servers/src/servers/`                                                                                       | Cross-server Java LSP comparison (delegated to `SPC-0831`)                                                                                                                                                                             |
| `tests/counting/counts.txt`                            | `tests/crates/vlie-testsuite/tests/counts.rs`                                                                           | Exact CI expectation for phase work counters and check executions on `tests/counting/`                                                                                                                                                 |
| `disabled_checks` test                                 | `tests/crates/vlie-testsuite/tests/disabled_checks.rs`                                                                  | Exact CI gate proving every configurable diagnostic executes zero times when turned off                                                                                                                                                |
| `release` and `dist` profiles                          | `Cargo.toml`, `.github/workflows/release-build.yml`                                                                     | Thin LTO for development (`release`), fat LTO + single codegen unit for shipped binaries and quoted benchmarks (`dist`)                                                                                                                |

`cargo xtask bench delta` generates a committed repository of 10,000
Java files and a linked worktree with 10 of them modified, in a
temporary directory, with `git`. The attach and delta workloads share
the worktree preparation port in
`vlie-bench-harness/src/worktree_pair.rs`. They use a fixed benchmark
identity and disable Git signing and hooks for the generated repository.
The delta workload runs `vlie_workspace::worktree_delta` once untimed,
to warm the file system cache, and then `--runs` times (default 20).
Every run must use the Git indexes and report exactly the 10 modified
paths. It prints the median, minimum and maximum and the number of runs
within 20 ms, and saves every sample with the machine conditions and
build profile to `target/bench/` under `--label` (default `delta`). It
gates nothing.

### Targets, budgets, and reporting rules

Elapsed-time targets are benchmark goals. The automated checks of CI,
nightly runs and release verification exercise correctness, memory and
counted work. Manual benchmark commands retain their measurement and
comparison behavior.

#### Component targets

| Component               | Metric                                                                 | Target                                        | Requirements           |
| ----------------------- | ---------------------------------------------------------------------- | --------------------------------------------- | ---------------------- |
| Lexer                   | Throughput (cold)                                                      | >= 200 MB/s                                   | `REQ-8001`, `REQ-8933` |
| Lexer                   | Latency (100 KB file)                                                  | < 0.5 ms                                      | `REQ-8001`, `REQ-8933` |
| Parser (full)           | Throughput                                                             | >= 100 MB/s                                   | —                      |
| Parser (full)           | Latency (10 KLOC file)                                                 | < 5 ms                                        | —                      |
| Incremental reparse     | Single char inside method body                                         | < 0.5 ms (parser) / < 5 ms (keystroke budget) | —                      |
| Workspace symbol search | Fuzzy search, 1M symbols                                               | < 10 ms                                       | —                      |
| Find references         | Private symbol, single file                                            | < 20 ms                                       | `REQ-3900`             |
| Find references         | Package-private symbol, repeated p95                                   | < 50 ms                                       | `REQ-1339`             |
| Find references         | Common public symbol, repeated p95                                     | < 200 ms                                      | `REQ-1340`             |
| Find references         | Mixed 2,000-source common public symbol, first complete after indexing | < 5 s                                         | `REQ-1338`             |
| Type inference          | Per-function, typical                                                  | < 1 ms                                        | `REQ-3901`             |
| Formatting              | 1,000-line file                                                        | < 100 ms                                      | `REQ-3902`             |
| Cold startup            | 50K-file project (no cache)                                            | < 10 s                                        | `REQ-3903`             |
| Warm startup            | 50K-file project (with cache)                                          | < 2 s                                         | `REQ-3904`             |

#### Imposed and chosen budgets

| Budget                                                                                                                                                                            | Kind                   | Requirements                                                                                                                                               |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Server RSS < 2,000,000,000 bytes at all three reference checkpoints                                                                                                               | Nightly CI gate        | `REQ-1476`                                                                                                                                                 |
| Cold batch peak RSS < 4,000,000,000 bytes on the same reference workspace                                                                                                         | Nightly CI gate        | `REQ-1476`                                                                                                                                                 |
| Product-wide SHOULD targets: 50K-file working set under 2 GB, cold start < 1 s (`initialized` to first syntax answer in `bench lsp`), warm interactive p95 < 50 ms in `bench lsp` | Measured SHOULD goals  | `REQ-1062`, `REQ-1477`, `REQ-1478`                                                                                                                         |
| LSP request p95, cold syntax and keystroke budgets (SPC-0260), full formatting under 100 ms                                                                                       | Manual benchmark goals | `REQ-3900`, `REQ-3902`, `REQ-1345`, `REQ-1365`, `REQ-1366`, `REQ-1478`, `REQ-1380`, `REQ-1381`, `REQ-8385`, `REQ-9881`, `REQ-9882`, `REQ-9883`, `REQ-9894` |
| Minimum in-process keystroke reparse time at most 5 ms per language and tree mode                                                                                                 | Manual benchmark goal  | `REQ-9883`, `REQ-9912`                                                                                                                                     |
| First correct semantic diagnostic within 60 seconds with cached build-tool dependencies                                                                                           | Manual benchmark goal  | `REQ-2043`                                                                                                                                                 |
| 5,000 edits, final window RSS no more than 10% above the first                                                                                                                    | Nightly CI gate        | `REQ-4014`, `REQ-3964`, `REQ-3967`                                                                                                                         |
| Per-function inference < 1 ms; 50K-file cold start < 10 s, warm start < 2 s                                                                                                       | Manual benchmark goals | `REQ-3901`, `REQ-3903`, `REQ-3904`                                                                                                                         |
| Per-body flow passes < 1 ms, 0.5 ms, 0.5 ms, and 0.1 ms                                                                                                                           | Manual benchmark goals | `REQ-2727`–`REQ-2730`                                                                                                                                      |
| A disabled configurable check runs zero times and stores no memo                                                                                                                  | Imposed                | `REQ-3915`                                                                                                                                                 |
| A check runs at most once per construct of the kind it inspects                                                                                                                   | Chosen                 | `REQ-3916`                                                                                                                                                 |
| Conformance work adds at most 10% warm wall time and 10% peak memory per probe project (tracked at default levels)                                                                | Chosen                 | `REQ-3919`                                                                                                                                                 |

### Reference workspace memory gate

The `memory` job of `.github/workflows/memory.yml` runs
`mise run bench:memory` on Ubuntu 24.04. The nightly run calls the
workflow, and it can be started by hand. The job measures the `release`
build of `vlie` that `binaries.yml` made. The driver generates 500
packages of 50 pairs of Java and Kotlin sources. Every file has a method
body, and each Kotlin file calls the Java method in its pair. The server
and batch check each get a fresh directory, workspace store, and user
cache. The server's background analysis is capped at two workers, and
batch analysis uses two workers.

The driver starts `vlie` without the daemon (`VLIE_NO_DAEMON=1`), so
`vlie` runs the `vlied` beside it in the same process and each reading
is the engine's. The benchmarks that measure a standalone process and
`check-corpus` opt out the same way. It runs the real LSP server over
stdio. It waits for the full file count, completed usage collection, and
the first closed-document idle flush. It samples RSS, opens one document
of each language, and makes 50 body edits in each with a completed
diagnostic pull after each edit. It samples RSS again with both
documents open. The last sample follows both closes and the next idle
flush. Each checkpoint reports total resident bytes and the ten largest
query memo families ranked by Salsa's inline value and metadata bytes.
No query currently supplies a heap size. The driver reports the
lower-bound attribution summed across all query families and the
unattributed remainder of RSS, which includes query heap allocations,
inputs, allocator overhead, and mapped pages. The server high-water mark
through each checkpoint is included for context.

The separate batch budget applies to the kernel-reported peak RSS in a
fresh `vlie check --all --no-sync --jobs 2 --project <dir>` process that
analyzes all 50,000 sources. The Markdown report on standard output goes
to the CI job summary. An unavailable measurement, failed workload, or
reading at or above its limit fails the job.

The driver also writes a record of kind `memory` to
`target/bench/<revision>-<label>.json` (`--label`, default `memory`),
even when the check fails, and names its path on standard error. The job
keeps it for 14 days as the artifact `memory-budgets`. The record holds
`server RSS after indexing`, `server RSS after 100 edits`,
`server RSS after closing documents` and `batch peak RSS`, each with its
limit. A reading that never came keeps its figure without a sample. Each
checkpoint adds the server's high-water mark (`server peak RSS <phase>`)
and the bytes attributed to queries (`query memos <phase>`), which have
no limit.

#### Reporting rules for performance changes

| Rule                                                                                                                | Requirement |
| ------------------------------------------------------------------------------------------------------------------- | ----------- |
| Report the minimum of repeated `vlie check` runs, never the mean                                                    | `REQ-7060`  |
| Report no change smaller than the project's own run-to-run spread                                                   | `REQ-7062`  |
| Validate performance or diagnostic changes on more than one corpus project                                          | `REQ-7411`  |
| Land every performance change with a recorded measurement of its effect                                             | `REQ-7374`  |
| Record the predicted speedup before landing so measurements confirm or refute it                                    | `REQ-7928`  |
| Answer mechanism questions with an operation counter before a wall-clock timer                                      | `REQ-7929`  |
| State whether generated sources were included in any recorded `pmd` timing                                          | `REQ-7417`  |
| Report before/after allocation counts for allocation-reduction changes and evaluate wall-time claims against spread | `REQ-8555`  |
| Measure and report any peak-memory increase added by parallel analysis per worker                                   | `REQ-7373`  |
| Attach a `cargo flamegraph` capture for each project flagged as regressed in a PR                                   | `REQ-7413`  |

Methodology and confirmation invariants behind these reporting rules:

- **Escalation ladder (`REQ-7929`):** Diagnose costs along project →
  file → body → call site → operation counter. Wall time normalized per
  file, body, or line leaves two of three confounds (body count, body
  length, and generic call-site density) uncontrolled, whereas operation
  counters are zero-variance integers independent of traversal order.
- **Counted-axis modeling and speedup prediction (`REQ-7928`):** Fit
  wall time only along counted axes and never leave an uncounted
  catch-all constant ("everything else") in a performance model, because
  uncounted terms absorb hidden variable work and mispredict changes;
  when an `alloc-stats` or phase span is large while its children are
  small, nest another span on the unnamed callee. Counters measure
  frequency rather than duration, so never quote a raw redundancy ratio
  as a speedup: predict speedup before fixing by fitting a
  fixed-overhead plus work model (`time = F + k * count`) across an
  input ladder, then verify the measured result against the prediction.
- **Wall-time confirmation (`REQ-7374`, `REQ-7929`):** A counter
  reduction proves a mechanism change, not a wall-time speedup: the
  checks a memoized query eliminates can be cheap repeats, while its
  lookup runs on every call. Confirm every claimed performance win from
  a counter reduction on local `bench check` wall time against
  run-to-run spread.
- **Single-threaded isolation for allocator and profile changes:**
  Measure global-allocator and build-profile changes single-threaded
  (`--jobs 1`) first so constant-factor allocator and codegen gains are
  not confounded with parallel scaling.
- **Per-worker memory measurement (`REQ-7373`):** Enforced through
  measurement and reporting via
  `vlie_real_project_corpus::rusage::command_reporting_peak_rss` in
  `check-corpus` and `bench check` / `bench compare` rather than a CI
  gate. The shared command builder resolves the executable path and
  rejects missing or non-file paths before starting the reporter.
  Baseline multi-worker scaling measures 2.3–5.3 MB/worker against a 334
  MB–1.1 GB base on `vavr`, `jackson-databind`, and `pmd` (dropping from
  16 workers to 1 saves ~80 MB on `pmd`). Any change that substantially
  shifts per-worker RSS requires re-measuring the `--jobs` 1/2/4/8/16
  curve.
- A falling work count with unchanged wall time can indicate a cost
  outside the measured phases. The benchmark reports timings alongside
  the counters.

### Deterministic work and check counters

Each pipeline crate declares phase work counters using
`vlie_runtime::work_counters!`, tagged with one of the eight
`AnalysisPhase` variants (`lexing`, `parsing`, `item-tree`,
`resolution`, `inference`, `flow`, `semantic-checks`, `collection`).
`vlie_analysis::counters::work_counts` aggregates all seven layer crates
(`vlie-parse-queries`, `vlie-declaration-index`, `vlie-hir-queries`,
`vlie-name-resolution`, `vlie-inference-bodies`, `vlie-cfg-queries`,
`vlie-analysis`) in phase and crate order:

| Phase             | Crate(s)                                     | Counters                                                                                                                                                            |
| ----------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lexing`          | `vlie-parse-queries`                         | `files_lexed`, `tokens_lexed`                                                                                                                                       |
| `parsing`         | `vlie-parse-queries`                         | `full_parses`, `diet_parses`, `parse_events`, `rollbacks`, `events_discarded`, `position_steps`                                                                     |
| `item-tree`       | `vlie-declaration-index`, `vlie-hir-queries` | `item_trees`, `top_level_items`, `imports`, `bodies_lowered`, `class_init_bodies_lowered`, `exprs_lowered`                                                          |
| `resolution`      | `vlie-hir-queries`, `vlie-name-resolution`   | `scope_probes`, `scope_steps`, `nonlocal_lookups`, `import_maps`, `names_resolved`, `paths_resolved`, `scopes_enumerated`                                           |
| `inference`       | `vlie-inference-bodies`                      | `bodies_inferred`, `lowering_facts_bodies`, `cycle_seeds`, `call_sites`, `generic_call_sites`, `parameterized_supertypes`, `subtype_checks`, `escaped_solver_state` |
| `flow`            | `vlie-cfg-queries`                           | `flow_bodies`, `cfgs_built`, `basic_blocks`, `flow_block_visits`, `flow_state_words`                                                                                |
| `semantic-checks` | `vlie-parse-queries`, `vlie-analysis`        | `syntax_check_files`, `syntax_check_visits`, `semantic_files`, `semantic_visits`, `hir_check_bodies`, `type_param_owners`                                           |
| `collection`      | `vlie-analysis`                              | `files_collected`, `diagnostics_collected`                                                                                                                          |

The `lexing` phase counts full-file and standalone lex runs in
`files_lexed` and every lexed token (full runs and incremental
token-cache windows) in `tokens_lexed`. In the `parsing` phase,
`rollbacks` counts the speculative parses `Parser::rollback` takes back
and `events_discarded` the events they had emitted; `parse_events`
counts the events of finished parses alone. The `item_trees` counter
counts live declaration extractions. Shared and persisted tree hits
increment none of `item_trees`, `top_level_items`, or `imports`. The
`collection` phase counts each full-stage diagnostic composition. The
composer runs outside Salsa and reads the stage memos.

`vlie-runtime::counters` maintains one `AtomicU64` execution counter per
diagnostic descriptor in `CHECK_EXECUTIONS`, indexed by `DiagnosticKind`
discriminant (`REQ-3916`). Stages increment non-configurable codes in
bulk (`record_stage`) or per visited construct (`record_check`):

| Stage              | Construct counted              | Where raised                                                                                                                                   |
| ------------------ | ------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| Lexer              | Token                          | Each language's `record_lexed_run` (called from `token_stream`, `TokenSnapshot::lex`, and checkpoint re-lex passes in `token_cache/splice.rs`) |
| Parser             | Parse event of a full file     | `parse_java` and `parse_kotlin`                                                                                                                |
| Syntax validator   | Node the check registers for   | Syntax validator walk via each check's `codes`                                                                                                 |
| Semantic validator | Node the visitor registers for | Shared semantic walk via each check's `codes`                                                                                                  |
| Import resolution  | Import declaration             | File import map                                                                                                                                |
| Inference          | Function body                  | Per-body inference query                                                                                                                       |
| Flow               | Function body                  | Per-body flow-diagnostics query                                                                                                                |
| Module graph       | Java compilation unit          | `module_diagnostics`                                                                                                                           |

Configurable diagnostics are excluded from `record_stage` and raise
their own counter only after `vlie_salsa::check_enabled` permits
execution (`REQ-3915`). The Java extension visitor reads reports at the
file root. The semantic walk counts J33059 there. The visitor counts
J33058 and J33060 when enabled. The counting fixture checks one
execution of each per Java file (`REQ-3916`).

Counters are always diffed as whole-project snapshots, never per file:
Salsa attributes memoized work to whichever file or worker forces it
first, and `vlie check` forces function bodies on its workers while it
collects per-file diagnostics.

- **CI expectation (`tests/counting/counts.txt`):**
  `tests/crates/vlie-testsuite/tests/counts.rs` runs as its own binary
  (to isolate process-wide atomics) over self-contained Java and Kotlin
  fixtures under `tests/counting/` with no JDK wired in, and asserts
  exact equality against `tests/counting/counts.txt` (`REQ-3912`,
  `REQ-3916`). A lexer or parser change that adds work fails it
  (`REQ-8077`, `REQ-8934`). The same test parses the Kotlin fixture on
  its own and fails when `events_discarded` reaches 5% of the events
  emitted (`REQ-8127`). Regenerate with
  `UPDATE_EXPECT=1 cargo test --workspace --test counts`.
- **Supertype memoization** keeps the computation count per generic call
  site independent of type-argument arity (`REQ-7415`). Computations per
  subtype check should approach one or fall below it (`REQ-7416`). The
  `parameterized_supertypes` counter increments once per execution of
  `compute_supertypes` in
  `crates/infer/vlie-type-hierarchy/src/supertypes/mod.rs`. A memo hit
  in the tracked query `supertypes_in_view` adds nothing. When
  `has_transient_capture` detects an invocation-local capture, the walk
  bypasses the query and increments the counter on every call. The same
  rule applies separately to each component closure of an intersection.
- **Subtype instrumentation:** Each subtype check increments one relaxed
  atomic counter. The counter uses constant space across checks.
- **Counter and timing guardrails:** Always-on counter increments must
  stay under 1% of single-worker file analysis on every probe project
  (otherwise they move behind a feature flag). CI checks counted work
  against `tests/counting/counts.txt`. Probe-set minima vary across
  measurement sessions on one host, so batch timings are measured
  locally with `bench check`. The nightly LSP checks exercise request
  correctness and editing-session memory budgets. Manual runs measure
  request latency.
- The `counts` check compares phase totals and individual check
  executions. Wall-clock measurements are reported separately and do not
  determine the result of `counts`.

### Body scaling (`REQ-8530`)

Every per-body pass costs time linear in the body's size, up to a
logarithmic factor for a lookup by binary search or a step down a tree
of dataflow words, so one large generated method, such as a parser's
token switch, costs what its length says rather than dominating a
project's analysis time.

- **Doubling test
  (`tests/crates/vlie-testsuite/tests/body_scaling.rs`):** Runs as its
  own binary, with one test, to isolate process-wide counters. For each
  shape that generated and machine-written code repeats, it analyzes one
  body of 100 statements and one of 200, each in a fresh database with
  no JDK or Kotlin standard library. The Java shapes are sequential
  locals, locals initialized by calls, an `if` chain, a `switch`, a
  token `switch` as parser generators emit it, labeled loops, nested
  labeled loops that break and continue both loops, generic calls,
  `try`/`catch`, try-with-resources with javac's `try` lint on, lambdas,
  lambdas with loops, a pattern binding beside sequential locals, and
  definite assignment. The Kotlin shapes are sequential locals, locals
  initialized by calls, member accesses on typed locals, an `if` chain,
  `when`, labeled loops, nested labeled loops, generic calls, lambdas,
  lambdas that write an outer `var`, lambdas with an implicit parameter,
  nested lambdas that each read the implicit parameter of the outermost,
  lambdas with a receiver, one receiver lambda around every statement,
  local functions, smart casts of a captured `var`, anonymous objects
  and local classes that write one, calls no candidate takes,
  `try`/`catch` and definite assignment, and a class whose
  initialization reads each property it sets. The test checks that each
  body parses clean and that `exprs_lowered` grows by more than the
  added statements, so the body is built as meant. It then checks that
  every work counter on the doubled body stays within
  `2 * small + small / 4 + 32`: twice the count on the smaller body,
  plus a quarter for a logarithmic factor, plus a fixed slack. A pass
  that repeats work over the whole body for each statement grows
  fourfold and fails.
- **Token at an offset
  (`vlie_parse_queries::positioning::token_at_offset`):** Descends from
  the node to the token by binary search over each node's children.
  Rowan's `SyntaxNode::token_at_offset` scans the children of every node
  on the way down, so `clippy.toml` disallows it. `position_steps`
  counts the children the lookup reads.
- **Type parameters in scope:** `SyntaxKind::owns_type_param_list` names
  the declarations that can own a type parameter list: Java classes,
  interfaces, enums, records, annotation interfaces, methods and
  constructors, and Kotlin classes, objects, type aliases, functions,
  anonymous functions and properties. The semantic checks' search for
  the type parameters in scope at a node (`semantic::type_param_owners`)
  visits only those ancestors, and `type_param_owners` counts them.
  Kotlin alias and class lookup search Kotlin declaration parameters;
  the Java-specific type-variable and body-scope walk applies only to
  non-Kotlin type references.
  `tests/crates/vlie-parser-tests/tests/it/type_param_owners.rs` checks
  that the parent of every Java and Kotlin type parameter list is such a
  declaration.
- **Scope walks:** A body's scope tree is as deep as its sequence of
  statements is long, so no per-body pass walks it from a use to the
  root. Passes read the body's scope index (`SPC-0610`) instead, and
  `scope_probes` counts the positions it inspects and the entries it
  steps through. Flow, including the unreferenced `try` resource check,
  and inference refinements resolve a local's name with
  `BodyScopes::local_named`. Inference finds the receivers of the
  function literals around a name among the lambda scopes around it
  (`BodyScopes::lambda_scopes`), reads the implicit parameter a name
  `it` means from the entry of the innermost lambda without a parameter
  list around it (`SPC-0560`), and decides whether a write in a Kotlin
  lambda captures an outer local by comparing intervals
  (`BodyScopes::strictly_encloses`). Java's pattern variable
  redeclaration check reads only the scopes around a binding that
  declare its name (`BodyScopes::bindings_named`), and whether a block
  lies between the two from the nearest block around the binding
  (`BodyScopes::block_scope`). Outside `vlie-hir-queries`, a scope's
  parent is read through `ScopeData::parent`, which counts each step as
  `scope_steps`, as `KotlinSites::parameterless_lambda_around` does for
  a step from a lambda without a parameter list to the next, so a walk
  outward that the index doesn't answer shows in the doubling test.
  Whether a binding is a `try` resource is a set lookup.
- **Flow graphs:** A body's nested lambda graphs share one table of
  tracked locals and one set of locals declared with a value (`Arc`), so
  building a lambda's graph copies neither.
- **Dataflow states (`vlie_cfg_queries::BitSet`):** A dataflow state is
  a set of tracked locals held as a tree of 64-bit words, eight children
  to a node. Sets cloned from one another share their unchanged
  subtrees, and a subtree whose bits are all equal is a single node, so
  the form is canonical and equality compares trees. A clone, the empty
  set and the full set cost one node. An insert or a removal copies the
  path to one word, and an intersection, a union or a comparison skips
  the subtrees the two sets share or that one of them settles, so it
  costs the paths where they differ. Setting a bit to the value it has
  changes nothing, and a merge equal to one of its operands is that
  operand's tree, so states stay shared along the blocks that leave them
  alike. The solver visits a block again only when one of its inputs
  changed, and merges a run of predecessors that share one state once,
  which keeps the exit of a body cheap however many statements can throw
  to it. A body's dataflow therefore costs its block visits times the
  depth of the tree, `log8(locals / 64) + 1`, rather than its blocks
  times its locals. `flow_block_visits` counts the blocks the solver
  transfers a state through, repeated visits included.
  `flow_state_words` counts the nodes the set operations build, combine
  or compare, gathered per thread and added once per solve and per flow
  body.
- **Local and anonymous class types (Java):** `SemanticContext` indexes
  the type declarations of each block and anonymous class body once per
  file. Resolving a simple type name in a body, and the static-context
  and local-class checks, read that index for each enclosing block.
- **Local variable redeclaration:** Keeps, for each name, a stack of the
  scopes that declare it and are still open at the declaration being
  checked, instead of comparing every pair of declarations.
- **Reachability (`vlie_resolve::completion::body_walks`):** Walks the
  body and each statement root, a block or a switch arm, once. Flow
  diagnostics read the completion, unreachable-statement and switch-arm
  checks from those walks.
- **Local declarations:** `Body::local_declarations` maps each local
  whose pattern is a plain binding to the `let` statement that declares
  it, so the constant evaluator reads a local's initializer directly,
  with no table built per evaluation, and inference finds the function
  literal of a Kotlin local function that a call names.
- **Kotlin argument errors:** Whether an argument's type depends on an
  expression of error type walks that argument's own HIR subtree, and
  once each the initializers of the inferred `val`s it reads.
- **Body expression sets:** `Body::for_update_exprs`,
  `loop_condition_tests` and `statement_exprs` are `ExprSet`s, sorted
  when the body is lowered, so the CFG builder, flow diagnostics and
  inference test an expression's membership by binary search rather than
  a scan of the list. `Body::properties`, the member properties a Kotlin
  class initialization gives a value, is sorted by name for the same
  reason.
- **Lambda and assignment lookups in inference:** Kotlin's check for a
  deferred lambda parameter with no inferred type finds the call each
  call argument belongs to in one pass over the body's expressions, made
  only when the body defers a lambda. The unsafe varargs check collects
  the locals whose type may be an assigned value, those declared `var`
  or without a type and the implicitly typed lambda parameters, in one
  pass over the body, rather than one pass per assignment.

### Gating disabled checks

Before executing any configurable check, the owning stage calls
`vlie_salsa::check_enabled(db, file, kind)` or `compilation_level`
(`crates/base/vlie-salsa/src/lib.rs`, `REQ-3915`, `REQ-7420`):

- Fixed levels require no language feature lookup. A gated level reads
  the file’s language settings before deciding configurability. A
  compiler error in that file bypasses `DiagnosticsConfig`.
- Configurable diagnostics read the `DiagnosticsConfig` selected for the
  file or compilation (including `--min-severity` as `min_severity`)
  and, for javac lint/doclint/hidden-option warnings, the compilation's
  `JavacOptions` and `TargetVersions` (`-Xlint`, `-Xdoclint`, `-XD`,
  `-nowarn`).
- The settings a file's path selects, from `[lint].exclude` and
  `[[lint.overrides]]`, are its bucket. `source_diagnostics_config`
  matches the globs once per file, and the gate reads its result, so a
  check that is off by path doesn't run in that file.
- A check of a whole compilation runs when a bucket of its files has the
  code on. `checked_buckets` collects the distinct buckets of each
  compilation, so the gate reads those instead of every file
  (`SPC-0250`).
- Kotlin checks count executions only when enabled for `K01066`,
  `K03006`, `K09018`, `K11010`, `K12012`, `K19008`, `K20003`,
  `K29001`–`K29006`, `K32001`–`K32003`, `K46001` and `K50001`. The same
  rule applies to `UnusedImport`, `UnusedLocalVariable`, `DeadStore` and
  every configurable Java diagnostic.
- For `K12012` (`KNullableTypeMultiple`), the parser still produces the
  same CST regardless of configuration; gating applies when
  `syntax_diagnostics` decides whether to report it.
- `tests/crates/vlie-testsuite/tests/disabled_checks.rs` runs in its own
  test binary and verifies every `DiagnosticKind` where `configurable`
  is true:

1. Diagnostics off by default count `0` executions and `0` reports under
   default configuration.
2. Enabled on a targeted fixture, the check counts `> 0` executions.
3. Disabled via `[lint.rules]` (`Setting::RuleOff`) or filtered out via
   `--min-severity error` (for non-Error defaults), the check counts `0`
   executions and `0` reports.
4. Turned off by path, through `[lint].exclude` or through a
   `[[lint.overrides]]` entry for its code, the check counts `0`
   executions and `0` reports, a check of a whole compilation included.
5. The first Java and the first Kotlin code of every diagnostic group
   count the same zeros when an entry sets the group to `"off"`.
6. Settings that select one of two files keep the check at `0`
   executions in the file that has it off, and `> 0` in the other.
7. Any new configurable diagnostic without a fixture in
   `disabled_checks.rs` fails the test.

`folder_diagnostics.rs` runs separately and checks that folder-specific
disabled checks record zero executions, including after configuration
updates and database rebuild.

### Phase spans, timing lines, and memory reporting

#### `vlie check` default timing output

Before indexing, when `vlie_sync_dispatch::ensure_model_current` (called
from `project_cli::ensure_model_current` in
`crates/app/vlied-output/src/project_cli.rs`, `SPC-0160`) runs an
automatic sync in a trusted workspace, `vlie check` reports sync
progress on stderr as specified in `SPC-0750` (and as structured JSON
records under `--format agent`, `SPC-0760`): a start line, optional
build-tool progress lines when stderr is a terminal, and an end or
warning line (suppressed on success by `--quiet`). A cached failed sync
emits its warning line without starting a build tool.

After indexing (`Indexed <F> file(s) under <dir>`), `vlie check` always
prints three diagnostic timing lines to stderr (the `Commands::Check`
arm of `run_command` in `crates/app/vlied/src/command.rs`):

1. Source and classpath size
   (`Analyzed <N> file(s), <L> line(s), <X> MiB source; <J> classpath jar(s), <Y> MiB.`).
2. Startup and analysis split:
   `Cold run <total>s = workspace <t>s + classpath <t>s + shared warmup <t>s + prefetch <t>s + analysis <t>s, <prefetch_note>. <sync_note>`,
   or `Warm run` when the daemon reused a workspace, with its
   synchronous freshness pass charged to `workspace` and no classpath
   bootstrap or initial shared warm-up. `<prefetch_note>` is
   `prefetch joined before analysis` when the check waited for the
   classpath prefetch (`CheckTimings::classpath_prefetch_joined`,
   `REQ-8885`) and `prefetch left in the background` otherwise, in which
   case `prefetch` is `0.000s`, and `<sync_note>` (`sync_timing_note`,
   `crates/app/vlied-output/src/project_cli.rs`) is
   `No build-system invocation.` when no build sync ran during this
   invocation (`Skipped`, `NotSynced`, `UntrustedUnsynced`, `Current`,
   or `FailedSyncCached`), `Synced build model before check.` after a
   successful pre-answer sync (`FirstSynced` or `Synced`), or
   `Build-model sync attempted and failed before check.` when an
   automatic pre-answer sync ran and failed (`SyncFailed`).
3. Analysis split and worker source (`REQ-3910`):

- At `--jobs 1` (`Serial`):
  `analysis <t>s = stub decode <d>s (<p>%) + file analysis <t-d>s (<lps> lines/s analyzed).`
- Above one worker (`Pool`):
  `analysis <t>s wall on <N> workers; stub decode <d>s of thread time (effort, overlapping) + file analysis <t>s (<lps> lines/s analyzed).`
  Above one worker, stub decode sums overlapping per-thread effort
  across worker threads, so subtracting it from wall-clock `analysis`
  yields near-zero and fabricates throughput;
  `CheckTimings::file_analysis`
  (`crates/app/vlied-check/src/check/metrics.rs`, re-exported from
  `crates/app/vlied/src/lib.rs`) therefore returns `self.analysis`
  unchanged for `jobs > 1` and subtracts `stub_decode` with saturation
  at zero only at `jobs <= 1`, matching the two-clock printer in
  `crates/app/vlied/src/command.rs`.
- Followed by `analysis: <N> job(s) (<source>)` where `<source>` is
  `--jobs`, `VLIE_JOBS`, `[analysis] jobs`, or `auto-detected`. The
  value reported for a daemon call is its resolved jobs ceiling. The
  shared scheduler may admit fewer workers for a pass (`SPC-0755`).

#### `VLIE_PHASES=1`

Setting `VLIE_PHASES` enables `vlie_core::phase_spans` before the first
query runs (the `Check` and `Lsp` arms of `run_command` in
`crates/app/vlied/src/command.rs`). Each thread maintains a span stack
(`STACK`) that subtracts nested child span durations from parent frames
so interleaved Salsa queries never double-count time. When off, `enter`
executes a single relaxed atomic load.

Under `VLIE_PHASES=1`:

- `vlie check` prints `Phase totals (self time; counted work):` with one
  ` phase <name> <seconds>s <counter>=<value>...` line per
  `AnalysisPhase`, followed by `Check executions:` and one
  ` check <code> <count>` line per executed diagnostic (`REQ-3912`), and
  then `Forcing pass (wall time; counted work):` with
  ` forcing estimate <seconds>s bodies=<n>` and
  ` forcing force <seconds>s passes=<n> cycle_initials=<n>`. It ends
  with ` prefetch joined=<true|false>` (`REQ-8885`), which is not a
  ` phase` row. `check-corpus --no-cache` carries the inference row's
  `escaped_solver_state` count into each project report (SPC-0820).
- The forcing records come from `vlie_analysis::forcing_totals`, which
  returns the wall time and counted work every `Schedule::LongestFirst`
  batch's `force_bodies` added to process-wide relaxed atomics: the
  serial lowering and cost-estimate pass with the bodies it measured,
  and the forcing pass with the passes run and
  `vlie_inference_bodies::cycle_initials`. The driver records them on
  every batch and prints nothing; `crates/app/vlied/src/timings.rs`
  reads them after the check. Splitting `estimate` from `force` isolates
  the serial Amdahl term (for example ~0.38 s on `pmd`) from parallel
  inference contention and exposes `cycle_initials` for cross-thread
  cycle-recovery invariance. A record whose line begins ` forcing` is
  not a ` phase` line, so `bench check` reads only the `AnalysisPhase`
  rows.
- Self times sum across workers (thread time, including wait time when
  blocked on another worker's query), so phase times are comparable only
  at `--jobs 1` (`REQ-3917`).
- `vlie lsp` also enables `phase_spans` when `VLIE_PHASES` is set so
  `vlie/metrics` can report phase times.

#### `VLIE_TIMINGS`

- `VLIE_TIMINGS=1`: prints per-file analysis cost concentration (top 1,
  top 10, top 1%, top 10%) and the 10 slowest files (ms, lines, bodies,
  lines/s) to stderr. Empty or zero-total timings produce no summary;
  the zero-total check precedes collecting and ranking the files.
- `VLIE_TIMINGS=<path>`: writes one JSON object per file
  (`{"path", "lines", "bodies", "wall_ns"}`) to `<path>`. Path text is
  escaped by the JSON encoder. Failure to create, write or flush the
  timing file is reported on stderr.

#### Analysis tracing

Debug records on target `vlie_analysis::stage` carry `stage`, `query`,
`file`, and, for body queries, `function` (the interned body address).
Parse, item tree, resolution, lowering, inference, CFG construction,
dataflow, and diagnostic composition report `elapsed_ns` as a numeric
unsigned 64-bit field on successful completion, saturating at its
maximum. Timing is inclusive and independent of the self-time
`VLIE_PHASES` accumulator. Disabled tracing skips identity extraction,
span creation, and clock reads. Cancellation or panic closes the span
without emitting a successful completion.

#### `VLIE_MEMORY=1`, worker stacks, and LSP logging

- `VLIE_MEMORY=1` calls `vlie_salsa::memo_usage(&mut db)` after analysis
  and prints
  `Memos: <bytes> bytes in <n> memo(s), inline size and metadata only.`
  (`REQ-3914`). Because no Salsa query currently implements
  `heap_size_of_fields`, this figure is a lower bound on retained
  memory.
- Every analysis thread (CLI worker, Rayon analysis pool, LSP threads)
  reserves a virtual stack sized by `vlie_runtime::depth::stack_size`:
  `256 MiB` by default, configurable via `VLIE_STACK_SIZE` in the range
  `64`–`4096 MiB` (committed lazily by the OS). Out-of-range or
  non-numeric values record a warning retrievable through
  `vlie_diagnostics::depth::stack_size_warning`. Standalone engine
  commands emit it once via `tracing::warn!` after subscriber setup. The
  daemon reports it through the subscriber to each affected session
  regardless of the log filter, and `vlie-corpus` and `vlie-bench` print
  it once to stderr (`REQ-9954`).
- The engine initializes one subscriber before command execution,
  filtered by `VLIE_LOG` / `RUST_LOG` (default `warn`, raised to at
  least `info` under `--verbose`). The finite-command layer preserves
  driver errors and the plain `VLIE_PHASES` records independently of the
  filter. Phase spans and counters remain enabled by their own switches.
  The CLI and server log formats emit close records for stage spans with
  elapsed busy and idle times. Startup stage spans carry roots and file
  counts (SPC-0150 and SPC-0140). The phase and measurement reports
  retain their formats under `--log-format json`. LSP adds client trace
  forwarding (`crates/app/vlied-logging/src/logging.rs`,
  `crates/app/vlie-lsp-protocol/src/logging.rs`). Workspace benchmark
  children receive the parent's verbosity, log format, and validated
  startup settings, so a filter or stack configuration notice appears
  once for the benchmark invocation.

### Allocation statistics (`alloc-stats`)

`vlie` uses `mimalloc::MiMalloc` as its global allocator wrapped in
`CountingAlloc` (`crates/app/vlied/src/allocator.rs`). `mimalloc` is
chosen because parsing, HIR lowering, and inference are dominated by
small short-lived allocations where the system allocator suffers
cross-thread contention, whereas `mimalloc`'s per-thread heaps avoid
contention (~10–30% gain, growing with thread count). When the
`alloc-stats` Cargo feature is off (default), `record_alloc`,
`record_dealloc`, `record_realloc`, and `measure_allocs` compile to
empty `#[inline(always)]` no-ops.

When built with `--features alloc-stats` (~2.7% overhead):

- `CountingAlloc` updates process-wide relaxed atomics (`ALLOC_COUNT`,
  `ALLOC_BYTES`, `LIVE_BYTES`) and thread-local `Cell<u64>` counters
  (`LOCAL_ALLOCS`, `LOCAL_DEALLOCS`). Per-thread local counters prevent
  parallel workers' allocations from folding into one thread's span
  (global counters report `Inference` at up to 688% of process totals
  under 16 workers). Allocation and reallocation requests count toward
  process totals even when the allocator returns null. Only successful
  requests change live bytes or the thread-local counts. A successful
  reallocation counts as one allocation and one deallocation, because it
  releases the old block, and a failed one leaves the old block live.
- `vlie_core::alloc_stats::measure_allocs(Phase, f)` attributes gross
  allocations, entry count, and retained allocations (`gross - freed` on
  the calling thread, so cross-thread deallocations are not reflected in
  the allocating thread's span) from the calling thread's local counters
  so parallel runs never cross-charge spans (`REQ-3909`). The `Phase`
  variants are `Supertypes`, `Subtype`, `Parse`, `ItemTree`, `Lower`,
  `Inference`, `Diagnostics`, `TypeIntern`, `EvalOne`, `EvalPath`, and
  `ResolveNameInBody`.
- `VLIE_ALLOC_STATS=1` prints process allocation totals and non-empty
  spans on `vlie check` exit.
- `vlie_core::alloc_stats::live_bytes` exposes `Some(LIVE_BYTES)` for
  `vlie bench workspace`'s retained-memory mode (`REQ-9885`).

### Local benchmark suite (`vlie-bench` and `vlie bench workspace`)

Workspace edit measurement aborts if initial or post-edit analysis
fails.

The benchmark crates keep their unit-test inventories in their root
module documentation. The companion test crates `vlie-bench-tests`,
`vlie-bench-harness-tests`, `vlie-bench-interactive-tests`, and
`vlie-bench-servers-tests` exercise workload construction, record
calculations, budget judgments, and protocol responses through the
owning public interfaces.

`cargo xtask bench <subcommand>` (`crates/tools/vlie-xtask/src/main.rs`)
forwards to `crates/tools/vlie-bench`, while `mise.toml` invokes
`vlie-bench` directly in hot-loop tasks to avoid nested `cargo run`
overhead. The default probe set in
`crates/tools/vlie-bench/src/bench/probe.rs` has eight projects under
`tests/.cache/check-corpus/`. The record language comes from the shared
corpus catalog in `vlie_real_project_corpus::projects` (SPC-0820):

| Probe              | Role                                                     |
| ------------------ | -------------------------------------------------------- |
| `disruptor`        | Overhead floor (falsification probe)                     |
| `hikaricp`         | Classpath-heavy (falsification probe)                    |
| `vavr`             | Few files, large bodies                                  |
| `jackson-databind` | Reference project                                        |
| `pmd`              | Mixed: heavy tail / parallel scaling stress              |
| `hamkrest`         | Kotlin: small generic matcher and higher-order functions |
| `ktlint`           | Kotlin: large, lambda-heavy rule traversal               |
| `retrofit`         | Mixed: generic HTTP client, lambdas, and Java interop    |

The three Kotlin-bearing probes span project size, generic density, and
lambda density: `hamkrest` is a small pure-Kotlin library with dense
generic matchers and higher-order combinators, `ktlint` is a large
pure-Kotlin codebase with rule implementations and lambda-heavy AST
traversal, and `retrofit` is a mixed Java/Kotlin HTTP client exercising
generic call adapters, lambdas, and cross-language interop.

```mermaid
flowchart LR
 X["cargo xtask bench"] --> B["vlie-bench"]
 B --> C["check (vlie check + /usr/bin/time)"]
 B --> E["edit (vlie check --file + vlied_check::Session)"]
 B --> P["parse (vlie-parse-queries in-process)"]
 B --> K["keystroke (incremental_reparse in-process)"]
 B --> F["format (format_source in-process)"]
 B --> L["lsp (vlie lsp stdio client)"]
 B --> W["workspace (assemble tree -> vlie bench workspace)"]
 B --> S["servers (SPC-0831)"]
 C --> R["target/bench/rev-label.json"]
 E --> R
 P --> R
 K --> R
 F --> R
 L --> R
 R --> CMP["compare base change"]
```

#### Benchmark records

A record is `target/bench/<revision>-<label>.json`. Every subcommand of
the suite writes the same shape, except `bench servers` (`SPC-0831`) and
`bench workspace`, which saves none:

- `kind` names the subcommand, `label` is the saved name, and `gated`
  says whether the run fails when a figure misses its budget. In a
  record that isn't gated a budget is a goal the run only reports.
- `conditions` holds `revision`, `profile`, `machine` (operating system,
  architecture and core count), `runner_class`, `cpu_model`, `jobs`,
  `cache` and `load` (`REQ-3920`). `runner_class` is the value of
  `VLIE_BENCH_RUNNER_CLASS`, or null when that is unset or blank.
  `cpu_model` is null where the operating system reports none.
- `projects` lists each measured input with its `name`, its `language`
  when the corpus catalog knows it, and its `figures`. An input that
  could not be measured has an `invalid_reason` and no figures.
- A figure has a `name`, a `unit` (`seconds`, `bytes`, `count` or
  `percent`), `samples` with one value per run, and a `budget` when one
  judges it. The budget's `limit` is in the figure's unit, and
  `inclusive` says whether a figure equal to the limit meets it.

A budget judges the minimum of a figure's samples, or the maximum of a
count. A budgeted figure without samples is a missing measurement and
misses its budget. A figure with two limits, as hover has, carries the
tighter one.

A record loads when it lacks `gated`, `load`, `runner_class` or
`cpu_model`: `gated` reads as false and the others as unknown. A
`machine` that also names a processor or a runner class is kept as it
is, so such a record compares only with one that names the same machine.

#### Subcommands

- **`bench check`:** Selects the probe set (or `--project <name>`),
  prefers `target/dist/vlie` (warning on fallback to
  `target/release/vlie`), runs `--runs` iterations (default `5`), and
  reports the minimum and spread, warning if spread exceeds `5%`
  (`REQ-3908`, `REQ-7060`). `--cold` clears the stub disk cache before
  every run (`REQ-7061`). Check and edit abort if cache removal fails; a
  missing cache is already clear. After the cold runs, check measures
  the same project with the same binary and workers without clearing the
  cache. If the cold total minimum is at or below the warm maximum, it
  warns and records the project with an invalid reason and no figures
  (`REQ-8960`). `bench compare` rejects records containing invalid
  projects. Captures peak RSS via external `time`
  (`crates/tools/vlie-real-project-corpus/src/rusage.rs`), memo bytes
  via `VLIE_MEMORY=1`, stub cache disk bytes (`REQ-3914`), and
  `VLIE_PHASES=1` phase timings/work counts when `--jobs 1`. It requires
  the `Analyzed` line to state the source and classpath size with at
  least one file, and the `Cold run` line to state whether the classpath
  prefetch was joined and records it as the `prefetch_joined` figure
  (`1` joined, `0` not). It rejects a report whose `VLIE_PHASES=1`
  ` prefetch joined=` record is malformed or contradicts that line.
  Writes `target/bench/<revision>-<label>.json`.
- **`bench attach`:** Generates a committed 10,000-file Java repository
  with a `pom.xml` and a linked Git worktree with 10 modified files in a
  temporary directory. Starts an isolated daemon, warms the base
  worktree with a one-file `vlie check --no-sync --file`, records the
  daemon's baseline RSS via `vlie daemon status --format json`, and runs
  `--runs` (default 5) sibling attach trials (evicting the sibling
  between trials) measuring time to first diagnostics on a modified
  sibling file against the 200 ms budget alongside the daemon RSS delta,
  `shared_entries`, and `delta_files`, which the daemon must state for
  the sibling. The daemon stops with the measurement, also when it
  fails; one that doesn't stop within 10 s fails a measurement that
  succeeded. No daemon setting of the caller's environment reaches it.
  Writes `target/bench/<revision>-<label>.json` (default label
  `attach`).
- **`bench daemon`:** Runs `disruptor`, `hikaricp`, `vavr`,
  `jackson-databind`, and `pmd` (`REQ-0774`) with workspace persistence
  disabled (`VLIE_STORE=0`), using one isolated daemon that starts and
  stops as the one of `bench attach` does. It chooses the most
  referenced renamable declaration of a designated public member for
  each project, then primes and measures one-file check, references,
  rename preview, and broad workspace symbol search. Every operation
  compares at least five fresh `--no-daemon` processes with five calls
  to the retained workspace, checking answer equality and that each warm
  call reports reuse. The report names the profile and load, prints the
  minima and relative spreads, writes
  `target/bench/<revision>-daemon.json`, and reports failure if any warm
  minimum is no faster than its cold comparison (`REQ-0774`).
- **`bench edit`:** Measures editor open and edit paths (`REQ-3913`).
  Discovers workspace source files via
  `vlie_workspace::discover_workspace` (without loading the classpath or
  starting archive prefetch) and walks outward from the median-size
  `.java` or `.kt` file until it finds a method or function block body
  to edit. Runs `vlie check --file` in fresh processes (`--runs`,
  default `3`; `--cold` clears stub cache per run) for `open:total`,
  `open:fixed`, and `open:analysis`. Then loads the project once
  in-process via `vlied_check::Session`, warms all diagnostics, and
  measures a one-line body edit (`body:file`, `body:project`) and a
  method or function rename (`signature:file`, `signature:project`) plus
  per-phase rerun counters split between the single-file and
  whole-project refreshes (`<edit>:file:rerun:<phase>:<counter>` and
  `<edit>:project:rerun:<phase>:<counter>`). The report compares
  `body:file` with the 50 ms budget (`REQ-7112`); `--all-diagnostics`
  enables every configurable diagnostic, in generated files too, before
  the initial analysis (the report names the mode and the default label
  gains `-all-diagnostics`) and `--check` exits non-zero naming each
  project, file and figure that is over the budget or wasn't measured
  (see SPC-0840). Enforces single-profile consistency (`REQ-9463`) by
  running the `vlie` binary from `probe::own_profile`, refusing to run
  if that binary is absent. Writes
  `target/bench/<revision>-<label>.json` with the known corpus project
  language (`java`, `kotlin`, or `mixed`) and the budget beside
  `body:file`, gated under `--check`. `bench check`, `bench daemon`,
  `bench flow`, `bench infer`, and `bench lsp` also record the known
  corpus project language.
- **`bench parse`:** Loads `.kt`/`.kts` or `.java` files into memory
  from `<workspace>/tests/.cache/<lang>` (matching `corpus download`) or
  `--dir`, failing when the directory is absent, unreadable, or holds no
  matching source files (non-UTF-8 files are skipped with a warning).
  Runs `--warmup` (default `5`) + `--iterations` (default `20`, at least
  `1`) parses via `vlie_parse_queries`, printing the conditions, file
  and byte counts, best/median ms, `MB/s`, and `files/s` to stdout.
  `--mode full` (default) and `--mode diet` time one `ParseMode`;
  `--mode compare` times both on the same in-memory files in paired
  iterations that alternate which mode runs first, in warmup and
  measurement alike, and prints the full-over-diet median ratio (above
  `1.0` the diet parse is faster). Writes
  `target/bench/<revision>-<label>.json` with per-iteration durations
  (`Unit::Seconds`), counted workload metadata (`iterations`, `files`,
  and `bytes` as `Unit::Count`, never judged as memory regressions), and
  conditions.
- **`bench keystroke`:** Measures `TokenCache::edit` followed by
  `vlie_parse_queries::incremental_reparse`, as one keystroke runs them,
  for both `ParseMode::Full` and `ParseMode::Diet` over `--keystrokes`
  (default `200`, at least `1`) space-insert/delete edits on body lines
  selected by the shared midpoint-outward incremental-reparse selector
  (built on `vlie_parse_queries::parse_text` and
  `Language::from_extension` and shared with `bench lsp`), comparing
  minimum, p50 and p95 against whole parses and counting declined
  reparses. Defaults to generated 5,000-line Java and Kotlin files with
  method bodies. `--file` accepts `.java`, `.kt`, and `.kts` via
  `Language::from_extension` and `vlie_parse_queries::parse_text` and
  rejects other extensions; `--java` and `--kotlin` select custom corpus
  inputs. Inputs whose byte length plus one inserted byte exceeds
  `u32::MAX` are rejected before parsing. `--check` fails when any file
  and mode has a minimum reparse time above 5 ms, including whole-parse
  fallback in the timed samples, or any declined reparse: the selector
  saw every edited line reparse incrementally, and the minimum of the
  other samples would hide the fallback. The nightly run calls
  `mise run bench:keystroke`. Writes
  `target/bench/<revision>-<label>.json`, with both budgets beside their
  figures, even when the check fails.
- **`bench flow`:** Times the four flow passes on every function body
  flow analysis checks in each probe project, in process (a declaration
  with no body is not counted) (`REQ-2727`–`REQ-2730`). It opens the
  project as an editor does, prepares each body with
  `vlie_cfg_queries::FlowBody::prepare` outside the timed region, on a
  thread with the analysis stack, then times `graph`,
  `definite_assignment`, `liveness` and `reachability` per body, the
  last three over the graph the first built. `--runs` (default `5`)
  repeats the pass over every body; each pass reports the median, 95th
  and 99th percentile and maximum of its per-body latencies, the minimum
  of each over the runs, the spread, and the body count, against the 1
  ms, 0.5 ms, 0.5 ms and 0.1 ms budgets. The budgets gate nothing.
  Writes `target/bench/<revision>-<label>.json`.
- **`bench infer`:** Times `vlie_inference_bodies::inference_uncached`
  on every function body in each probe project, in process (a
  declaration with no body is not counted) (`REQ-3901`). It loads each
  project once via `vlied_check::Session::open` on a thread with the
  analysis stack and warms workspace item trees and shared queries
  untimed. Before timing each body in each run (`--runs`, default `3`),
  it runs `vlie_inference_bodies::inference`,
  `vlie_resolve::file_import_map` and `vlie_hir_queries::function_body`
  untimed so every prerequisite the body reads — including body-only
  library stubs, supertype hierarchies across incomplete edges, implicit
  return types of callees, and LRU-bounded queries — is warm, then times
  `vlie_inference_bodies::inference_uncached` cold without reading or
  storing that body's Salsa inference memo. It reports the median
  (`p50`, the typical function), 95th and 99th percentile and maximum of
  its per-body latencies, the minimum of each over the runs, the spread,
  and the body count, against the 1 ms target (`BUDGET = 0.001`). The
  target gates nothing. Writes `target/bench/<revision>-<label>.json`.
- **`bench format`:** Times `vlie_formatter::format_source`, the whole
  parse, lowering and print pass, in process (`REQ-3902`, `REQ-8200`).
  By default it formats a generated Java file and a generated Kotlin
  file of 1,159 lines each, where every method needs an edit. A unit
  test checks that the formatter rewrites every method of both files, so
  a pass that returned its input unchanged would not count as
  formatting. `--file` formats the `.java`, `.kt` or `.kts` files given
  instead, each parsed as the source file or script it is. Each file
  gets one untimed pass that initializes its frontend, then `--runs`
  timed passes (default `20`). Each file also reports a `range` figure:
  parse, whole-file print and trimming to the enclosing statement for a
  range request at the middle of the file (`REQ-1424`). The report gives
  the minimum and spread against the 100 ms budget and gates nothing.
  Writes `target/bench/<revision>-<label>.json`.
- **`bench workspace` and hidden `vlie bench workspace`:** Assembly
  (`cargo xtask bench workspace` in `vlie-bench`) is split from
  measurement (hidden `vlie bench workspace` in
  `crates/app/vlied/src/bench.rs`) because only the product binary links
  `CountingAlloc` behind `--features alloc-stats`. Assembly hard-links
  source files from synced corpus projects under
  `tests/.cache/workspace-bench` (or `--out`) up to `--files` (default
  `100,000`) `.java`/`.kt` files with a combined `.vlie/project.json`,
  giving copies prefixed module IDs while leaving package names
  unchanged so imports need no rewriting while the copied module
  dependencies give each copy its own explicit graph. Workspace
  discovery keeps byte-identical sources in unrelated copies. Corpus
  copying is chosen over synthetic generation (preserving real
  declaration-size and nesting distributions that govern `diet_cst` and
  `item_tree` cost) and over downloading a 100K-file public monorepo (no
  public monorepo of that size builds with a stable classpath and
  download dominates setup), with the caveat that copied projects make
  cross-module resolution less varied than a real monorepo. The binary
  spawns a fresh child process per timing run (`--child timings` for
  `--runs`, default `5`, and one `--child retained` over `--sample`,
  default `500` files) because `getrusage` `ru_maxrss` is a process-wide
  high-water mark that would contaminate later peak-RSS readings if
  reused. It reports peak RSS after indexing (`getrusage`), closed-file
  RSS (`proc_pid_rusage` on macOS, `/proc/self/statm` on Linux,
  `GetProcessMemoryInfo` working set on Windows), the peak RSS, RSS and
  private memory (`vlie_core::memory::private_rss`) once the run has
  written the content indexes to the store, single-body edit re-analysis
  latency (`REQ-9886`), the library symbol search over the classpath's
  archives (the cold first search, which builds and stores each
  archive's symbol index; the hot first and later searches; the warm
  start, which is time to `FullyParsed` plus the first search against
  `REQ-1320`'s 2 s; and the class and symbol indexes a hot run builds,
  which `REQ-7432` keeps at zero), and per-file retained bytes (`B/file`
  and `B per KiB of source`) for `diet_cst` and `item_tree` when built
  with `--features alloc-stats` (`REQ-9885`). The `diet_cst` figure
  includes the file's `lexed` memo, which that query fills. A sample
  with zero source bytes has no per-KiB normalization. The report
  displays `n/a` for that ratio and retains the per-file figure. Zero
  timing runs are refused before creating the cache.

For startup evaluation, use `cargo xtask bench workspace --files 50000`
with an output workspace of that size. The benchmark reuses the
assembled sources and model when the output already holds
`.vlie/project.json`, and refuses an output directory that holds files
and no model. Before the first timing child it clears the isolated XDG
cache base under `.vlie/cache/workspace-bench`, which contains both the
salted workspace store and the library cache. The parent holds a
workspace benchmark lock through all children, so another invocation
measuring the same workspace waits before clearing either cache. The
timing children share that isolated cache base, so the first starts with
both caches empty and the later children reuse the data it writes. Cache
reset and index write failures abort the measurement.

The report counts indexed physical source files once, even when several
compilations use one file. It gives the first child's time to
`FullyParsed` against the strict 10 s cold target (REQ-3903). It
compares the minimum of the later children's times with the strict 2 s
warm target (REQ-3904) and gives their spread. Each measured result
shows whether it meets the target. A single timing child leaves the warm
result unavailable. For a different actual file count, the report states
that the targets apply to 50,000 files. The xtask prints the checkout
revision, binary build profile, machine, startup worker count (one), and
cold-then-warm stub cache state (REQ-3920).

The timing child probes per-file masks and builds `workspace_type_index`
from archived type names on hits. Only misses require item trees. It
sweeps evictable query results and purges the allocator before sampling
closed-file RSS. After sampling, it writes missing content indexes in
groups of 2,048 files and sweeps transient syntax trees between groups.

- **`bench lsp`:** Drives `vlie lsp` over stdio
  (`crates/tools/vlie-bench-interactive/src/lsp.rs`) rather than calling
  the IDE owner crates in-process so measurements include protocol
  conversion and scheduling overhead. Runs on the probe set,
  `--project`, `--dir`, and optional `--workspace`, opens the largest
  `.java` and `.kt` files up to 5,000 lines, and times cold-start
  `textDocument/foldingRange` from `initialized` (1,000 ms budget),
  index time (cold run 1 vs. warm store on later runs), background
  usage-collection warm-up, p50/p95 across 23 requests over 22 LSP
  methods in six classes (`syntax` 20 ms, `one document's semantics` 50
  ms, `typing` 50 ms, `private references` 20 ms, `formatting` under 100
  ms on a file of up to 1,000 lines, `workspace` streamed with
  `budget == None`), two verdicts for `textDocument/hover` (within the
  warm target only under 50 ms, `REQ-1478`; within the hard limit up to
  and including 100 ms, `REQ-1365`), and 25 keystroke `didChange` +
  `foldingRange` round-trips (5 ms budget) measured before closing any
  secondary short formatting document so close-time sweeps and usage
  collection do not overlap keystroke 0. A percentile is the sample at
  rank `ceil(n * quantile)`, so the keystroke p95 is the 24th fastest of
  the 25 and one outlier doesn't decide it. A last untimed keystroke
  deletes the space the 25th typed, so the later requests find the
  original text. Before timing the keystrokes, `bench lsp` warms the
  measured document with one untimed `foldingRange` request and selects
  the line inside a method or function body nearest the middle of the
  file where inserting and deleting a leading space reparses
  incrementally in both full and diet modes (falling back to the
  midpoint only when the file has no reparseable body). Documented
  `prepareRename` refusals for non-renamable declarations count as valid
  timed responses. Unexpected error replies are excluded from latency
  measurements and counted per method. The first error per method is
  printed to standard error, and the report gives the count with no
  verdict when no request succeeded. The default invocation reports
  figures. Before sampling, the measured document and any separate short
  formatting document each wait for a successful diagnostic pull. A
  `-32802 ServerCancelled` response triggers another pull within the
  same 600-second readiness deadline per document. If the readiness
  deadline expires after a cancellation, the failure includes the last
  cancellation response. Other error responses fail the session and
  report the server's error. The nightly checks described below enforce
  successful answers and the memory budget. Manual runs measure the
  latency goals. Deterministic cold-start responsiveness
  (`tests/crates/vlie-lsp-tests/tests/it/session.rs::static_requests_degrade_before_the_workspace_is_indexed`,
  `REQ-9894`) and Salsa invalidation
  (`tests/crates/vlie-lsp-tests/tests/it/invalidation.rs`, `REQ-9880`)
  are enforced as integration tests. The `private references` request
  (`textDocument/references (private)`, `REQ-3900`) asks at up to
  `--positions` uses, in the opened Java file, of a private method or
  field or of a local variable or parameter. The position rule
  (`REQ-3951`) takes them from the facts `javac` derives for the project
  with the pinned JDK (`SPC-0831`), and the request is timed to its last
  byte, ahead of the workspace references request. It needs a synced
  `.vlie/project.json` and at most `--max-unresolved` (default `0`)
  unresolved symbols; otherwise, when the file has no such use, and for
  Kotlin files, the run says why and reports no private-references
  figure. An answer is valid when every location is in the opened file
  and one holds the asked position. An error, a `null` or empty answer,
  or any other list is a failed lookup: the report then marks that
  file's private references `INVALID`, and the saved record keeps the
  count of failed lookups and no private-references p50 or p95. The p95
  is over budget at 20 ms or more. For each language it also measures
  semantic tokens
  (`crates/tools/vlie-bench-interactive/src/lsp/tokens.rs`) on the
  source file nearest 1,000 lines, within 100 lines of it; a project
  with no such file gets no semantic-tokens rows. Each of `--positions`
  rounds sends full, `full/delta` and 100-line range requests cold and
  then warm, timed to the last byte: a cold request is the first after a
  one-space edit, sent once the document's diagnostics have arrived. A
  diagnostic pull that the server cancels for a newer revision is sent
  again. The p95 of cold full is judged against the 30 ms latency
  budget, bound included (`REQ-1380`), and that of the warm, unchanged
  delta against 5 ms (`REQ-1381`). Each cold full request also gets a
  `semanticTokens/full, computation` sample, the time the server logs
  for computing that answer (`SPC-0320`), matched by result id; the
  session runs with `VLIE_LOG=warn,vlie_lsp::semantic=debug`. Its p95 is
  judged against `REQ-8385`, within only under 20 ms. An error reply, an
  empty full answer, a delta without edits, a missing result id or a
  computation time that does not arrive within 10 s fails the session.
  Writes `target/bench/<revision>-<label>.json`.
- **`bench api-change`:** Makes one Java API change per project in
  copies of three mixed corpus checkouts (`REQ-1418`): `awaitility` (a
  renamed method with a further parameter, called from both languages),
  `logbook` (the same for a method that both languages override), and
  `jdbi` (a renamed method that both languages override and a method
  reference names). `--project` selects one. The copy lies under
  `target/bench/`, so its build runs with the tools `mise.toml` pins,
  and the checkout stays as downloaded. For each project it compiles
  main and test sources with `mvn clean test-compile`, syncs the model,
  commits the change with one `vlie eval --verify no_new_errors` process
  that starts with an empty cache, and compiles again. It then restores
  the sources, makes the change by its text, and compiles a third time.
  The text edits follow a fixed policy that stands for an agent with
  search and edit tools: one search for the method's name, then one read
  and one edit of each file with a whole-word match. A match with an
  argument list gains the parameter or the argument, and any other match
  only the new name. The policy repairs nothing after the compile, so
  its tool calls and bytes are a lower bound, and its edit time holds no
  time of a model. The figures are the distinct compiler errors, tool
  calls, bytes sent and received, files changed, files the text edits
  missed, unrelated files they changed, files that differ from the
  transaction's result, and edit time. A module whose dependency fails
  isn't compiled, so an error count above zero is a lower bound. The run
  fails when a project doesn't compile before the change, or when javac
  or kotlinc rejects the transaction. It needs the network, a JDK and
  Maven. Writes `target/bench/<revision>-<label>.json`.
- **`bench compare <base> <change>`:** Loads two JSON records of the
  same `kind`, prints every condition of each (`REQ-3920`), and warns
  when they don't compare. Two records compare when their `profile`,
  `machine`, `jobs` and `cache` are equal and they name the same
  `runner_class`, whatever processor each run was given, because a
  runner class hands out several. When neither names a runner class,
  their `cpu_model` must be equal too, and a record with a runner class
  never compares with one without. A changed CPU model is always
  reported by name. The load averages at the start of each run are shown
  and never compared. `percent` figures are left out, because the
  figures they relate are compared. Flags a timing or memory figure as a
  regression iff
  `change.min > base.min * (1.0 + max(base.spread, change.spread, 0.05))`
  (`REQ-3918`). A base of zero has no percentage, and its difference is
  `n/a`. Compares `phase:*` figures only when both records used
  `--jobs 1` (`REQ-3917`), prints a table of changed `Unit::Count`
  figures, each the highest of all runs (including non-zero counters
  present in `base` that are absent from `change`, reported with a
  change value of `0`), lists the timing and memory figures and projects
  only one record has, and prints the exact
  `cargo flamegraph --profile dist` command for each regressed project
  (`REQ-7413`). Records under `target/bench/` are never committed.

### Nightly LSP correctness and memory checks

`.github/workflows/lsp-budgets.yml` runs nightly and on manual dispatch.
Its jobs exercise the release build that the run's `binaries.yml` made,
and the workflow calls `binaries.yml` itself only when started by hand.
They name the runner class `github-hosted-ubuntu-24.04` in
`VLIE_BENCH_RUNNER_CLASS`. The nightly `keystroke` job runs
`mise run bench:keystroke --checks-only` to require zero declined
incremental reparses. Two jobs prepare the pinned Java `hikaricp` and
Kotlin `kittinunf-result` corpus projects and run
`mise run bench:lsp:gate --project <name> --runs 1 --checks-only`.
Requests must complete successfully, required samples must exist and
private-reference results must satisfy their exact oracle. Manual
dispatch can measure the elapsed-time goals in
`crates/tools/vlie-bench-harness/src/budgets.rs`, including cold full
and cached delta semantic-token latency, full-token computation,
full-document formatting, Java private references, cold start and
keystroke reparsing. Workspace requests have no fixed latency goal.
Source-file selection reads every UTF-8 source of the language outside
`build` directories, and a directory or file it can't read fails it.
Semantic-token rows are omitted only when a complete selection finds no
eligible file for that language. A failed selection fails the gate. When
an eligible file exists, missing semantic-token responses fail the
check. Missing required samples, request errors, and memory-budget
breaches fail nightly acceptance. Latency goals are measured only by
manual benchmark runs. Private references use the Java facts oracle
described above.

The same session chooses a Java member-select in an executable block
from javac facts or a Kotlin member-select from its parsed syntax tree.
It validates the expected completion label and runs 5,000 edits with the
shared soak schedule and memory budget in
`crates/tools/vlie-bench-harness/src/soak.rs` (SPC-0831). The benchmark
records process-tree peak and milestone RSS at each 500-edit window. A
window requires a reading within that window, so a stopped sampler or a
reading after its end cannot supply its RSS. The gate fails if in any
session the final RSS exceeds the first by more than 10%, a window is
missing, or a completion is incorrect. Manual benchmarks also record
completion p95 and evaluate the typing goal. If the soak fails, already
measured latency figures and completed soak windows are retained. A
failed completion reports the server error or the missing expected
completion label. The workflow uploads JSON records even on a budget
failure and the benchmark writes a Markdown budget verdict table to the
job summary. The record names the machine, its load averages when the
run began, and the release profile. The gate uses absolute thresholds
within its runner class, without reading historical measurements from
other runners. Gate records have kind `lsp-gate` and hold each threshold
beside its figure, the RSS growth as `soak RSS growth` in percent and an
allowance of zero errors for each method with a budget. A session that
fails leaves its budgeted latency and soak figures without samples and
records no semantic-token figure, which a record also lacks when no file
is eligible. Each session that finished its soak gives the growth one
sample, from its own first and last window. A session that stops early
gives none, and a completion window or a growth that no session measured
is recorded without samples. `bench compare` rejects gate records that
don't compare, instead of warning.

The nightly `references` job runs
`mise run bench:references --gate --checks-only` on 64-file Java and
Kotlin projects and a 2,000-file mixed project, each with an empty
store. Generated callers provide exact expected locations, and unrelated
declarations spell the same common name. The benchmark records indexing
wait, the first answer after indexing, time from open to the first
partial result and complete answer, repeated p50/p95 over 20 requests,
and a request after a leading newline moves one caller's locations. All
responses are checked against the exact locations, and interrupted
requests are counted. The automated check rejects incomplete, wrong or
interrupted answers and missing results. Manual benchmarks compare
package-private p95 with 50 ms, common public p95 with 200 ms, and the
first common public answer in the fixed mixed workspace with five
seconds (`REQ-1338`). The JSON record identifies the release profile,
machine, runner class, processor, and load averages, and holds each
budget beside its figure. A search that gave no valid answer is recorded
with the reason and no figures. The benchmark prints a Markdown table of
every search with its limits and verdict, and appends it to the file
`$GITHUB_STEP_SUMMARY` names when that is set, before a failed gate ends
the run. With `--profile-search`, the server also logs the per-request
candidate, archive, resolution and result-delivery phase times and
counts.

### Nightly Kotlin probe memory and work counters

`.github/workflows/kotlin-probes.yml` runs nightly (called from
`.github/workflows/nightly.yml`) and on manual dispatch, never on a pull
request or in the merge queue. A matrix job over `hamkrest` (Kotlin),
`ktlint` (Kotlin), and `retrofit` (mixed) downloads the release build
that the run's `binaries.yml` made, prepares the pinned corpus project,
and runs `mise run bench:check --project <name> --runs 1 --checks-only`
and `mise run bench:edit --project <name> --runs 1 --checks-only` under
the runner class `github-hosted-ubuntu-24.04`. The records retain memory
and work counters, and the edit check still analyzes each edited file
and project. Manual dispatch can select the three-run timing benchmark.
It uploads the resulting `target/bench/` JSON records, each naming the
project's language, and keeps them for 14 days. The workflow calls
`binaries.yml` itself only when it is started by hand.

### Pipeline reports and performance snapshots

`cargo xtask ci report`, `cargo xtask nightly report` and
`cargo xtask release report`
(`crates/tools/vlie-xtask-core/src/report/`) read the artifacts of a
run, one folder for each, and the results of its jobs. They write
`report.json`, `summary.md` and `perf-snapshot.json`, add `summary.md`
to the summary page of the run, and exit non-zero when the report has a
failure. The three files are written before that, whatever failed in the
run. `summary.md` is rendered from the report alone. Both JSON files
have `schema_version: 1`. The report renderer takes a read-only file
source and explicit run metadata and produces the three serialized files
and verdict before the command publishes them.

`report.json` names the pipeline (`ci`, `nightly`, `prepare` or
`release`), its `status` (`pass`, `warn` or `fail`), and the `run`
(commit, id, URL, event and time). The command treats empty run metadata
as absent, forms the run URL when the server URL, repository and run id
are all present, and stamps the current UTC time. It also names the
`findings` with their severity and section, the jobs in `failed` that
the failures come from, the `jobs` with their results, the `artifacts`
with whether each was read, missing, skipped or malformed, the sizes of
`vlie` and `vlied` per platform in `binaries` (the Markdown summary
rounds byte counts to tenths of a decimal megabyte without integer
overflow), `cache` with hits and misses per compiling subject (null when
unavailable), `sections`, and `performance`. When the run has the
artifact `coverage-report`, `coverage` holds its short Markdown, which
`summary.md` ends with (`SPC-0790`). `sections` holds what the parts of
the run found: `corpus`, `oracle`, `lsp-budgets`, `kotlin-probes`,
`memory`, `references`, `first-use`, `pgo-compare`, `build-info`,
`signing` and `attestation`. A part that gave nothing is absent. The
figures of `corpus` have only the projects that were measured, and
`without_result` names the others. The counts of `oracle` include
`failed_runs`, the tool runs without a verdict, and
`invalid_comparisons`. Invalid or overflowing artifact counts and
durations become malformed-artifact findings. Nonnegative measurements
of time, bytes and counts are required, and PGO comparisons require
positive times and run counts with a finite ratio. Oracle shard indices
must be positive, within their declared count, and agree on the count
for the suite. A suite cannot contain both an unsharded artifact and
sharded artifacts. The report represents a contiguous range of missing
shards as one finding, without enumerating the declared count. Each
benchmark record keeps the conditions it was measured under
(`REQ-3920`).

`performance.figures` has every figure with a budget, and the figures
whose change is watched without one: `total` and `peak_rss` of
`bench check`, and the p95 of `bench keystroke`. A figure carries its
value, unit, number of runs, spread, limit, headroom and status, and its
change against the previous snapshot. The value is the minimum of the
runs, or the maximum of a count. The headroom is the part of the limit
that is left; a limit of zero has none. `summary.md` shows a limit that
a value has to be under with a `<`.

| Severity | Condition                                                                                                                                       |
| -------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| Failure  | A gated record misses a budget, or any record exceeds a limit of zero                                                                           |
| Failure  | A budgeted figure has no value, whether its record is gated or not, an input is invalid, or a record measured nothing                           |
| Failure  | An artifact with figures or with verdicts, or `build-info.json`, is missing although the run needs its job                                      |
| Failure  | A file of an artifact doesn't parse, or a binary or an expected record isn't in its artifact                                                    |
| Failure  | The results of the jobs or the folder of the artifacts can't be read                                                                            |
| Failure  | A job failed or was cancelled, a corpus project crashed, left no result or reported an error outside its baseline, or a first use failed        |
| Warning  | A record that isn't gated misses a budget other than zero                                                                                       |
| Warning  | Less than 20 % of a budget is left                                                                                                              |
| Warning  | A time or an amount of memory rose by more than the noise and by more than 10 % (`REQ-3919`)                                                    |
| Warning  | A run of the oracle has tool runs without a verdict                                                                                             |
| Warning  | A budgeted figure of the previous snapshot is absent                                                                                            |
| Warning  | An artifact with binaries is missing, a release has an unsigned macOS or Windows binary, or the optimized build isn't faster than the plain one |

`failed` holds the job that a failure comes from: one that didn't
succeed, one whose figures or comparison failed, and one that didn't
succeed and left an artifact missing or malformed. Every other failure
is the report's own and stands there as `report`, because the report
then can't vouch for the run. `nightly report` also sets the names as
its output `failed`, from which the nightly run decides on the
publication (`SPC-0884`).

The noise is the largest of both spreads and 5 %. A rise past it is
marked as a regression (`REQ-3918`), and only a rise of more than 10 %
is a warning. Counts and percentages have no comparison. Two records
compare when their runner class, machine, build profile, worker count
and stub cache are equal, and without a runner class also their CPU
model. The report says why a record isn't compared, and it names a
change of the CPU model within a runner class. First-use timings don't
name their machine, so they are judged against their budget only, and
the report has no note about it. A first use that failed is one failure,
and its time isn't judged.

`perf-snapshot.json` holds the same figures by record, each with its
value, spread and limit, and the conditions of the record. Every run
writes it. It lacks the figures of a measurement that failed, was
cancelled or timed out, and `records` is empty when the run has no
figure. A figure or a record that only one of two snapshots has is no
failure by itself. A budgeted figure without a value fails the run that
lacks it, not the next one. A missing previous snapshot gives a report
without changes, one of another version is a warning, and one that
doesn't parse is a failure.

After every part, the `report` job of `nightly.yml` runs
`mise run nightly:report` and keeps its files for 14 days as the
artifact `nightly-report`. The previous snapshot is the one published
with the newest nightly build (`SPC-0884`), so a night compares with the
last one that was published. When no nightly build is published, it is
the one of the newest versioned release. In a nightly run every part is
needed, so a part that was skipped leaves its figures missing. When the
gate's output `run` is `false`, the last night passed on the same
commit: `idle` is true, no artifact is expected, there are no figures,
and only the jobs decide the result.

### Build profiles and release builds

| Profile     | `lto`  | `codegen-units` | Debug info                                     | Purpose                                                       |
| ----------- | ------ | --------------- | ---------------------------------------------- | ------------------------------------------------------------- |
| `dev`       | off    | default         | `line-tables-only` (workspace), `false` (deps) | Everyday development and tests                                |
| `debugging` | off    | default         | `true` (all crates)                            | Interactive debugger sessions (`nvim-dap`, `lldb`)            |
| `release`   | `thin` | default         | off                                            | Development benchmarks, `check-corpus`, fast release rebuilds |
| `dist`      | `fat`  | `1`             | off                                            | Published binaries and quoted benchmark results (`REQ-7032`)  |

`[profile.release]` (`lto = "thin"`) is split from `[profile.dist]`
(`lto = "fat"`, `codegen-units = 1`) because Vlie's compiler-shaped
workload (large match arms, deep call graphs, and hot paths crossing
`parser -> HIR -> infer` crate boundaries) gains ~10–20% runtime from
cross-crate inlining under fat LTO and a single codegen unit at a
build-time cost acceptable once in CI and quoted benchmarks (`dist`) but
too slow for the edit-compile-corpus loop (`release`). `release` and
`dist` measurements are not interchangeable, and every quoted benchmark
must state its profile.

All profiles keep `panic = "unwind"` because Salsa signals cancellation
via `salsa::Cancelled` unwinds. `target-cpu=native` may only be measured
for local or self-hosted CI binaries and must never be enabled on
distributed release builds (`REQ-7426`), so neither `Cargo.toml` nor
`.github/workflows/release-build.yml` sets it. Profile-guided
optimization and BOLT (`REQ-7427`, `REQ-8973`) belong exclusively in the
release pipeline, where both are off unless a manual run turns them on:
no `Cargo.toml` profile, `mise.toml` task, or developer build enables
either pass, so `release`, `dist`, and every local build stay plain.

`vlie check` schedules analysis from persisted measured per-body cost:
it records each body's and file's inference wall time, measured after
the shared queries are warm, in the workspace store and orders the next
run's bodies and files by it, falling back to HIR expression count and
file size for content no run measured (`REQ-7418`, `REQ-8973`,
`SPC-0130`, `SPC-0175`). A proposed-text check (`SPC-0750`) analyzes its
private snapshot using the unpersisted cost estimates and does not
record costs for proposed sources in the checkout store.

`.github/workflows/release-build.yml` builds `--profile dist` across
eight release targets (`linux-x64-glibc`, `linux-arm64-glibc`,
`linux-x64-musl`, `linux-arm64-musl`, `darwin-x64`, `darwin-arm64`,
`win32-x64`, `win32-arm64`), verifies `vlie version` / `vlie --version`,
signs macOS and Windows binaries when secrets are present, and hands the
checked pairs to `release-package.yml` for archives and SHA-256
checksums.

### Release-only optimization passes

A release from a tag is a plain `dist` build, with neither a recorded
profile nor a BOLT layout. `release-build.yml` has an input for each of
the two passes, `pgo` and `bolt`, both off by default, and only a manual
run of `release.yml`, which never publishes, can turn them on. Each
works alone, and with both the engine that has the profile gets the
layout. The thin client is always plain `dist`.

With a pass on, each leg that it covers runs `mise run pgo:*` tasks,
which are the commands of `cargo xtask pgo`, for `vlied` on its own
native runner, in this order. Step 1 belongs to both passes, steps 2 and
3 to PGO, and step 5 to BOLT. A leg that no pass covers installs and
prepares nothing for them.

1. **Training projects.** `cargo xtask pgo-train list` names ten Java,
   ten Kotlin, and ten mixed projects of the check corpus, from small
   libraries to `pmd` with its 78,148-line file, chosen for different
   loads: deep generics, annotation processors, multiplatform builds,
   DSLs, long expressions, and wide classpaths. `pgo:prepare` prepares
   them with `vlie-corpus check-corpus --prepare`, two at once, because
   a prepared model names absolute jar paths and cannot move between
   runners. A project that fails to prepare, as when a repository
   refuses a download, gets two more tries. Before each of them, the
   command ends the processes that the failed try left behind, such as a
   Gradle that holds a lock of the project. It records the descendants
   of each try while the try runs, so it ends no other process. A
   failure while waiting for the preparation process also triggers
   cleanup of its recorded family. The leg installs the JDKs that its
   folder of `tests/toolchains/release*` pins: the first one runs the
   builds, and the others are for builds that ask Gradle for one of
   them. The Intel Mac runner is over twice as slow as the others, so
   `darwin-x64` prepares and trains on every other project (`--half`).
   BOLT alone prepares only its own nine projects (`--bolt`).
2. **Instrumented build.** `--profile dist` with `-C profile-generate`
   and the `vlied` feature `pgo-train` into its own target directory. On
   Windows the feature ends the run through the C runtime, which writes
   the profile; `std::process::exit` skips it.
3. **Profile collection.** `pgo:train` uses each project in three
   scenarios with the instrumented binary:

   - the command line: `check --all`, a check after an edit, `fmt`,
     `outline`, `def`, `refs`, `hover`, and `symbols`;
   - an editor session (`lsp`): diagnostics, what an editor asks of a
     file it shows, navigation, references, rename, code actions, and
     typing with a completion at each key;
   - an agent's session (`mcp`): the Starlark scripts of
     `tools/pgo-scripts`, which read declarations, their relations, and
     fixes, and stage a rename and a signature change in `dry_run` mode.

   Each scenario runs from an empty cache and again from the cache it
   left. The driver picks files and positions from Git's NUL-delimited
   tracked source list, deduplicates entries, and rejects absolute or
   parent-relative source names. LSP ranges and typed edits use UTF-16
   offsets. Required LSP answers must carry a result without an error,
   and rename requests may return `RequestFailed`. The driver writes to
   no source. `pgo:train` clears the previous raw-profile directory
   before training and requires a nonempty regular `.profraw` file from
   each scenario. A crash, a refused session, a missing project, or a
   scenario without a profile fails the leg, because a profile from a
   smaller workload would optimize for something else. `pgo:merge`
   merges the raw profiles with the toolchain's `llvm-profdata`
   (`rustup component add llvm-tools`) and weighs the scenarios so that
   each counts the same: a check of whole projects runs many times more
   code than a session. Every scenario must have one unambiguous,
   positive total count in its profile summary. On `win32-arm64` the
   instrumented binary links with `rust-lld`, because the MSVC linker
   breaks the names in the profile (rust-lang/rust#150123).

4. **Optimized build.** `--profile dist`, with PGO also
   `-C profile-use=<merged profile>`. With BOLT its three legs link with
   `-C link-arg=-Wl,--emit-relocs`, which it needs.
5. **BOLT (ELF targets only).** Three Linux legs (`linux-x64-glibc`,
   `linux-arm64-glibc`, `linux-arm64-musl`) run `pgo:bolt`, which
   instruments the optimized binary with `llvm-bolt -instrument`, runs a
   smaller workload (three projects of each kind, one process for each
   scenario and start), merges the profile, and rewrites the binary in
   place with
   `-reorder-blocks=ext-tsp -reorder-functions=cdsort -split-functions -split-all-cold -split-eh`.
   Instrumentation replaces sampling because hosted runners expose no
   branch records. A static binary has no interpreter and, when it links
   non-PIE as `aarch64-unknown-linux-musl` does, no finalization hook,
   so a process forked from its instrumented copy writes the profile
   every second and once more after the copy exits
   (`-instrumentation-sleep-time=1 -instrumentation-no-counters-clear`).
   The driver waits after each run until that process has ended, which
   can take over a minute. After 30 minutes it fails with the time and
   the size of the profile. Then it validates the file with
   `merge-fdata`, moves it aside, and runs a scenario up to three times
   when the file is unusable. Before retrying, it discards profiles of
   any completed start from the failed attempt, so the final layout
   counts each successful cold and warm start once. Failure to start the
   validation program aborts the run. A dynamic binary writes one file
   per process (`-instrumentation-file-append-pid`). The merge accepts
   only nonempty regular profile files with the configured name or its
   numeric suffix and must produce a nonempty output. The rewritten
   binary must answer `vlied --build-id` before it replaces the
   original. The macOS and Windows legs skip BOLT, and so does
   `linux-x64-musl`: its engine is a static PIE, whose instrumented copy
   crashes when it starts.

Signing, version and build identity verification, static linkage checks
on musl, and packaging cover both final executables. The manual
`mise run pgo:compare` command compares a plain and optimized engine
using the best of five runs of BOLT's workload, with the names of the
passes that the engine has. Release builds run the selected training and
optimization passes without making a second build for timing.

### Semantic validator check gating (`J09010`)

In addition to syntax, flow, and inference gating,
`semantic_diagnostics` skips semantic checks (such as
`J09010 RawTypeUse`) whenever every diagnostic code the check emits is
disabled in `DiagnosticsConfig` (`disabled_checks` verifies zero
execution count when disabled).

## Failure paths

| Condition                                                                             | Current behavior                                                                                                                                                                                                                 |
| ------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A change alters work or check counts on `tests/counting/`                             | `counts` test fails until `tests/counting/counts.txt` is regenerated and reviewed                                                                                                                                                |
| A configurable diagnostic lacks a fixture in `disabled_checks.rs`                     | `disabled_checks` test panics and names the diagnostic code                                                                                                                                                                      |
| A probe project is absent under `tests/.cache/check-corpus/`                          | Default probe runs (`bench check`, `bench edit`, `bench flow`, `bench infer`, `bench lsp` without `--gate`) skip it with a warning and fail when no targets remain; explicit `--project` and `bench lsp --gate` fail immediately |
| `bench lsp` lacks a `--project`, `--dir` or `--workspace` it was given                | Without `--gate`, fails before measuring anything when one is absent, and fails when one has no Java or Kotlin file of up to 5,000 lines. With `--gate`, the record keeps the failure and the command fails                      |
| A local benchmark receives zero `--runs`, `--positions`, `--files`, or `--iterations` | Bails before running with an error naming the invalid flag                                                                                                                                                                       |
| A saved record's `--label` is empty or contains `/`, `\`, or `..`                     | `Record::save` bails before writing so output cannot escape `target/bench/`                                                                                                                                                      |
| `bench check --cold` or `bench edit --cold` fails to clear the stub cache             | Non-`NotFound` filesystem errors abort the run before timing and save no benchmark record                                                                                                                                        |
| `bench check` cannot size the stub cache                                              | The run fails instead of recording a smaller cache. An absent cache is zero bytes                                                                                                                                                |
| `bench workspace` encounters an absent or unreadable source root                      | An absent configured source root (as `SPC-0160` allows) contributes zero files; any other traversal error aborts assembly                                                                                                        |
| `bench workspace` output holds files and no `.vlie/project.json`                      | Refuses to assemble over the leftovers of an interrupted run, whose files are hard links to the corpus sources                                                                                                                   |
| `bench parse` receives a missing, unreadable, or empty corpus dir                     | Bails with an actionable error before timing                                                                                                                                                                                     |
| `bench keystroke` receives an unsupported extension or > 4 GiB file                   | Rejects extensions outside `.java`/`.kt`/`.kts` and oversized inputs before parsing                                                                                                                                              |
| External `time` is unavailable or rejects both reporter flags                         | Local benchmarks omit peak RSS. The reference memory check fails.                                                                                                                                                                |
| `vlie check` timing output cannot be parsed                                           | `bench check` / `bench edit` fails and prints stderr                                                                                                                                                                             |
| `vlie check` analyzes no file                                                         | `bench check` fails and prints stderr                                                                                                                                                                                            |
| `bench edit` cannot find `target/<own-profile>/vlie`                                  | Refuses to run and prints the matching `cargo build --profile ...` command (`REQ-9463`)                                                                                                                                          |
| `bench edit` cannot read a source it chooses the edited file from                     | The run fails instead of editing another file. A source that is not UTF-8 is never chosen                                                                                                                                        |
| `bench compare` receives different `kind` records                                     | Bails and refuses to compare                                                                                                                                                                                                     |
| `bench compare` receives records that share no timing or memory figure                | Refuses to compare and names what only one record measured                                                                                                                                                                       |
| `bench compare` receives records that don't compare                                   | Prints the comparison table with a warning, or refuses for `lsp-gate`                                                                                                                                                            |
| A report needs an artifact that is missing, or a file of one doesn't parse            | The report names the artifact, writes its files, and exits non-zero                                                                                                                                                              |
| The previous performance snapshot has another `schema_version`                        | The report warns and shows no changes                                                                                                                                                                                            |
| `vlie bench workspace` runs with `VLIE_STORE=0`                                       | Exits `2` before clearing caches or starting a child and reports that the persistent store is required                                                                                                                           |
| The timing child cannot open the workspace store                                      | The child reports the unavailable store and the benchmark exits `2` without startup figures                                                                                                                                      |
| `vlie bench workspace` cannot clear its isolated cache                                | Exits `2` before timing and reports the cache path and filesystem error                                                                                                                                                          |
| `bench compare` receives a record containing an invalid project                       | Refuses to compare and reports the invalid reason                                                                                                                                                                                |
| Initial or post-edit diagnostics fail in `vlie bench workspace`                       | The timing child fails and the benchmark exits without reporting startup figures                                                                                                                                                 |
| `vlie bench workspace` runs without `--features alloc-stats`                          | Prints all timing and RSS figures and notes that retained bytes require `--features alloc-stats`                                                                                                                                 |

## First-use benchmark

`cargo xtask release-first-use` runs the candidate installer with
verified local release assets against small Maven, Gradle, and mixed
Android fixtures (`REQ-2043`). The toolchains and Android SDK are
provisioned before measurement, and `tools/install-android-sdk.sh` takes
the platform and the build tools of the SDK from archives with a pinned
SHA-256. Each project first runs with empty build-tool caches and then
offline with the populated caches. Each trial has a fresh home, Vlie
daemon directory, project copy, trust store, and project model. The
benchmark installs the candidate, grants trust, opens the project and
its Java files over LSP, accepts the first sync prompt, and observes the
syntax diagnostic and successful sync notification. It requires the
exact error code, severity, and line for the complete semantic
diagnostic after sync. Sync acceptance, start and successful completion
have strictly increasing arrival ordinals. The report rejects duplicate
or unexpected trials, missing cold measurements and invalid timings. The
first successful sync for the trial project defines the event boundary,
even if a later sync notification arrives. Scores are cumulative seconds
from the start of installation, including installation completion, trust
completion, sync acceptance, start and completion, first syntax
diagnostic and first correct semantic diagnostic. The JSON report
records each run separately with the version, machine load and any
error. When a sync ends incomplete, the report and error message include
the reason from `.vlie/project.json` `failed_builds` or the server's
incomplete-model warning; when a sync fails, they include the server's
error message from `window/showMessageRequest`, `window/showMessage`, or
`window/logMessage`. Syntax must arrive before sync ends in each trial.
The cached trial has a manual benchmark goal of reaching the correct
semantic diagnostic within 60 seconds. Nightly and release verification
call `first-use.yml` with `checks-only: true` to run the same
installation, trust, sync and diagnostic scenario without timing. The
checks record arrival ordinals, require syntax before successful sync
and the correct semantic diagnostic after it, and upload
`first-use-checks` for 14 days in nightly runs or 90 days in releases.
Manual dispatch can produce the `first-use-timings` report. The
automated check fails on missing or incorrect required events.
