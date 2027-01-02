---
id: SPC-0130
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1075,
    REQ-1076,
    REQ-1077,
    REQ-1078,
    REQ-7370,
    REQ-7372,
    REQ-7385,
    REQ-7391,
    REQ-7392,
    REQ-7396,
    REQ-7397,
    REQ-7400,
    REQ-7401,
    REQ-7402,
    REQ-7418,
    REQ-8540,
    REQ-8541,
    REQ-8591,
    REQ-9887,
    REQ-9888,
    REQ-9889,
    REQ-9892,
  ]
---

# Multi-file analysis driver (`vlie_analysis::driver`)

## Status

| Dimension            | Current state                                                                                                                                                                                                                                                                                                                           |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented** — batch, streaming, and resuming entry points, standalone and shared Rayon pools, barrier-free body scheduling, panic isolation, and jobs invariance                                                                                                                                                                    |
| Owning crate         | `crates/analysis/vlie-analysis/src/driver.rs`, `crates/analysis/vlie-analysis/src/driver/{schedule,unit,costs,longest_first,pool}.rs` and `crates/analysis/vlie-analysis/src/driver/longest_first/plan.rs` (with `crates/tools/vlie-xtask-verify/src/check_jobs.rs` and `tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs`) |

## Scope

This specification owns the multi-file diagnostic driver in
`vlie-analysis`: scheduling policies, serial and parallel execution over
cloned Salsa database handles, cancellation and server-mode requeueing,
per-unit panic isolation, and jobs-invariance verification. Per-file
diagnostic aggregation (`all_diagnostics`) and stage composition live in
`SPC-0200` and `SPC-0240`.

## Boundary

```rust
pub fn diagnostics_for<D>(
 db: &D,
 units: &[SourceFile],
 schedule: &Schedule,
 jobs: Jobs,
) -> BatchResult
where
 D: Db + Clone + Send + 'static;

pub fn diagnostics_for_streaming<D>(
 db: &D,
 units: &[SourceFile],
 schedule: &Schedule,
 jobs: Jobs,
 on_report: impl FnMut(usize, &UnitReport),
) -> BatchResult
where
 D: Db + Clone + Send + 'static;

pub fn diagnostics_for_streaming_at<D>(
 db: &D,
 units: &[SourceFile],
 schedule: &Schedule,
 jobs: Jobs,
 level: AvailabilityLevel,
 on_report: impl FnMut(usize, &UnitReport),
) -> BatchResult
where
 D: Db + Clone + Send + 'static;

pub fn diagnostics_for_costed<D>(
 db: &D,
 units: &[SourceFile],
 jobs: Jobs,
 ledger: &dyn CostLedger,
) -> BatchResult
where
 D: Db + Clone + Send + 'static;

pub fn order_by_cost(db: &dyn Db, units: &[SourceFile], ledger: &dyn CostLedger) -> Vec<usize>;

pub fn warm_shared_queries(db: &dyn Db);

pub fn forcing_totals() -> ForcingTotals;

pub fn resolve_jobs(flag: Option<usize>, config: Option<usize>) -> (Jobs, JobsSource);

pub trait CostLedger: Sync {
 fn recall(&self, keys: &[CostKey]) -> Vec<Option<Duration>>;
 fn record(&self, measured: &[(CostKey, Duration)]);
}

pub fn diagnostics_resuming<D>(
 snapshot: impl FnMut() -> Option<D>,
 units: &[SourceFile],
 schedule: &Schedule,
 jobs: Jobs,
 level: AvailabilityLevel,
 events: impl FnMut(&D, DriverEvent<'_>),
) -> Result<Resumed<D>, DriverError>
where
 D: Db + Clone + Send + 'static;

pub enum DriverEvent<'a> {
 Finished(usize, &'a UnitReport),
 Cancelled(usize),
 Requeued { cancelled: usize },
}

pub struct Resumed<D> {
 pub db: D,
 pub reports: Vec<UnitReport>,
}
```

- `BatchResult` is `Result<Vec<UnitReport>, DriverError>`, where
  `UnitReport` carries
  `{ unit: SourceFile, diagnostics: Arc<[Diagnostic]>, partial: bool, capped: bool, elapsed: Duration }`.
  The `partial` flag records a recovered panic that interrupted
  diagnostic work. The `capped` flag records a per-file availability
  reduction. `DriverError` has one variant, `Cancelled`. `Resumed`
  carries the last round's reports in caller order together with the
  snapshot that round ran on. `DriverEvent` names a unit by its index in
  the batch.
- The batch, streaming, costed and resuming entry points are generic
  over `D: Db + Clone + Send + 'static` — never `&dyn Db` (a trait
  object cannot be cloned per worker) and never `+ Sync` (`REQ-1042`,
  `REQ-7391`) — keeping the concrete `VlieDatabase` out of
  `vlie-analysis` and honoring Salsa's thread-local `ZalsaLocal` model
  (`SPC-0110`). Parameterizing over `<D>` monomorphizes the scheduling
  code once per concrete database type, requires `vlie-analysis` to keep
  `D: Db + Clone + Send + 'static` satisfiable by every caller's
  database, and requires callers to hold a concrete clonable handle
  (preventing invocation from inside a tracked query holding only
  `&dyn Db`); this constraint would only reverse if Salsa made `dyn Db`
  clonable per worker or made its storage `Sync` so workers could share
  one `&dyn Db` safely.
- `vlie check` calls `diagnostics_for_costed` when the workspace store
  is available and `diagnostics_for` otherwise; `Session::diagnostics`
  calls `diagnostics_for`. The script semantic gate calls
  `diagnostics_for` on the baseline and trial revisions of the workspace
  whose write turn it holds (SPC-0350). The LSP runs push publish,
  closed-file ticks and the streamed workspace pull on
  `diagnostics_resuming` with `Schedule::PriorityFirst` (the active
  document first, then the other open documents), with snapshots its
  executor grants (`SPC-0260`), and analyzes one document's views for a
  document pull or warm-up through `diagnostics_for_streaming_at`
  (`REQ-1076`, `SPC-0262`). No LSP code outside its tests calls
  `all_diagnostics` directly. The driver owns scheduling, worker count,
  cancellation detection, requeueing and per-unit panic isolation.
  Clients own snapshots, rendering and delivery.

## Behaviour

### Scheduling and ordering

The driver applies the per-file diagnostic availability cap defined in
`SPC-0240`. Longest-first planning checks full-parse observations before
enumerating bodies and omits body forcing for capped files. The
content-keyed observation retains a slow cap through collection and
subsequent requests. CLI and watch class-file collection omit capped
reports, forgetting previous entries for them; body timing counts also
omit capped files.

`Schedule` controls computation order without ever altering output order
(`REQ-1075`, `REQ-1077`):

| `Schedule` variant        | Computation order                                                                                                                                                                                                       | Output order |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------ |
| `Schedule::Given`         | Caller order (`0..units.len`)                                                                                                                                                                                           | Caller order |
| `Schedule::PriorityFirst` | Listed units first (deduplicated, unknown units ignored), remaining units in caller order                                                                                                                               | Caller order |
| `Schedule::LongestFirst`  | Forces `vlie_inference_bodies::inference` for every body in descending cost (a recalled measured time when a ledger knows the body, else HIR expression count), collecting each file as soon as its last body is forced | Caller order |

The returned vector always follows caller order. `diagnostics_for` calls
`diagnostics_for_streaming` with an empty callback. Streaming delivers
each original input index and its report on the calling thread. Under
`Schedule::Given` and `Schedule::PriorityFirst`, the delivery order is
schedule order: serial execution computes and delivers one step at a
time, and pool workers claim steps from an atomic cursor and send
completions through a channel bounded by the worker count, which the
caller buffers and delivers as each contiguous prefix of the schedule
becomes available, independent of worker count (`REQ-1078`). Under
`Schedule::LongestFirst`, workers claim tasks in work-list order. A file
with bodies is collected by the worker that finishes its last body. A
body-less file is collected when its task is claimed. Collection can
finish in any order. The caller delivers reports in caller order on both
paths.

`Schedule::LongestFirst`
(`crates/analysis/vlie-analysis/src/driver/longest_first.rs`) forces
bodies and collects files on one work list and one analysis pool, with
no barrier between forcing and collection:

- **Body granularity and LPT ordering**: Heavy-tailed file costs (where
  the top 10% of files hold 54–72% of analysis cost) make naive chunking
  poor for makespan, and a single pathological file (such as `pmd`'s
  78,148-line generated parser) serializes the whole run under
  file-granular scheduling. Because `vlie_inference_bodies::inference`
  is keyed on `FunctionLoc`, per-body longest-processing-time (LPT)
  forcing is the granularity that parallelizes a single dominant file.
- **Cost-estimate plan and determinism**: A serial estimate pass builds
  the plan before any work runs. It maps each distinct `SourceFile` of
  the batch to one slot holding every caller index that names it, so a
  file named twice is costed and collected once and its report is
  returned at each of its indices. For each slot it enumerates
  `vlie_hir_queries::file_functions` and sizes each body by its lowered
  expression count (`function_body(...).body.exprs.len`). It prices
  every body (see _Measured cost_ below) and stably sorts all bodies in
  descending price, keeping enumeration order on ties. The work list is
  that sorted body list followed by every slot with no body, so the
  order work is claimed in is a pure function of the input. The plan
  owns each body address, resolved into a `FunctionLoc` on the worker's
  database handle.
- **Per-file outstanding-body counters**: Each slot holds an
  `AtomicUsize` seeded with its body count. A task either forces one
  body or collects one body-less slot. After forcing a body, the worker
  decrements its slot's counter with `fetch_sub(1, Ordering::AcqRel)`;
  the worker that takes the counter from `1` to `0` runs that file's
  `run_unit` at once, before it claims further work. Collection can
  reuse recent body memos and overlap forcing in other files. The cache
  bounds in `SPC-0120` allow earlier bodies to be evicted before
  collection.
- **Serial and pool paths**: `Jobs::Serial` walks the same work list on
  the calling thread with no pool. `Jobs::Pool(n)` admits up to
  `min(n, tasks)` workers from the active shared scheduler or builds an
  owned pool, where `tasks` is the number of bodies plus body-less
  files. A one-file batch with many bodies can use every admitted
  worker. Workers claim tasks from one atomic cursor and send each
  finished file's report through a channel bounded by the worker count.
  In a scheduled session the coordinator claims tasks too, while the
  standalone coordinator receives results from its private pool. On
  either path the coordinator buffers each report collected ahead of an
  earlier caller index and delivers each contiguous caller-order prefix.
- **Implicit-return cycles**: Forcing makes `inference` the first query
  to enter most Kotlin implicit-return cycles, and on a pool the members
  of one cycle can be forced on different workers at once. `K10001` is
  decided by a fixpoint that doesn't depend on which query enters a
  cycle first (`SPC-1610`), so it is reported on every member of the
  cycle at every job count.
- **Single-body serial bound and reversal**: Body-level parallelism
  divides a file only by its body count; a single large method body
  stays serial, and its cost grows with its size as its per-body passes
  do: linearly, up to the logarithmic factor of a lookup in the body's
  scope index or a step down a dataflow state's tree (`REQ-8530`,
  `SPC-0830`). Body-level scheduling would reverse if the serial
  cost-estimate pass or per-body Salsa pool overhead outweighed
  load-balance gains on benchmark corpora, or if body-level forcing
  caused `--jobs N` vs `--jobs 1` divergence requiring file-level
  ordering.
- **Measured cost (`crates/analysis/vlie-analysis/src/driver/costs.rs`,
  `REQ-7418`, `REQ-8973`)**: A `CostLedger` recalls what an earlier run
  measured and takes what this one measures; the driver depends on the
  trait only, so the LSP and MCP schedule without a ledger and
  `vlie check` supplies `StoreCosts`, which keeps costs in the workspace
  store's `body_cost` table (`SPC-0175`). `diagnostics_for_costed` runs
  `Schedule::LongestFirst` with a ledger. A body is named by the content
  hash of its body expression's source text and a file by its content
  hash, so an edit leaves every other cost where it was; a body with no
  source text has no name and is priced by expression count. A body the
  ledger recalls is priced at its measured nanoseconds. A body it does
  not is priced at its expression count times the rate (ceiling of
  recalled nanoseconds over recalled expressions, at least one) the
  recalled bodies imply, so measured and unmeasured bodies sort on one
  scale; with nothing recalled the price is the expression count itself.
  Each body's `vlie_inference_bodies::inference` wall time is measured
  around its forcing on the worker that ran it, and each file's cost is
  its bodies' forcing time plus its collection (`UnitReport::elapsed`).
  Costs are recorded after the batch ends without cancellation. A file
  whose costing, forcing or collection panicked records no file cost,
  because what it took is the time to the panic; the bodies of it that
  were forced still record theirs. `diagnostics_for_costed` first forces
  the shared queries (`warm_shared_queries`: `module_graph`,
  `workspace_type_index`, `classpath_module_names`; a memo hit when
  already warm), so the three warmed queries are never charged to the
  body that happened to force one first. A write during that warm-up
  ends the batch as `DriverError::Cancelled`; a panic in it is logged,
  and the unit that needs the query reports it. A body whose inference
  an earlier body already forced on demand (a Kotlin expression body
  with no declared return type is inferred by its first caller) is
  recorded at its memo-hit time, so a recorded cost can understate it;
  the next run's order tolerates that because the cost only ranks
  bodies.
- **Cost-ordered waves**: `vlie check` orders its files across waves
  with `order_by_cost` (recalled file cost, else byte length at the
  recalled rate, ties in caller order) and runs the waves in that order,
  so the files that dominate the run are in the first waves rather than
  behind the last wave's barrier. Diagnostics and timings are
  reassembled in caller order, so the report does not depend on the cost
  order.
- **Shared warm-up and wave batching
  (`crates/app/vlied-check/src/waves.rs`)**. During startup,
  `vlie check` loads item trees in groups of 512 files and sweeps
  transient syntax after each full group. The shared queries
  (`module_graph`, `workspace_type_index`, `classpath_module_names`)
  reuse those declarations and finish indexing the final partial group
  before the driver runs. Because Salsa charges a shared query to
  whichever unit forces it first (`module-info.java` with zero bodies
  measured as the most expensive file in two corpus projects), warming
  shared queries up front prevents order- and worker-dependent
  attribution artifacts and worker contention. Each wave contains up to
  512 files (`Waves::CHECK_SIZE`) and runs its own
  `Schedule::LongestFirst` pass (`diagnostics_for_costed` when the
  workspace store is available). The driver records
  `UnitReport::elapsed` within that wave. After every wave the check
  sweeps the database and purges free allocator pages. A database
  rebuild between waves reuses the indexed declarations and repeats
  shared warm-up outside file timings (SPC-0120). Each wave obtains its
  input handles from the active database and releases them before the
  callback that can replace it. A check sharing an editor's revision
  drops each wave snapshot before requesting a sweep from the workspace
  actor. While other snapshots remain active it waits off the writer. An
  intervening input change restarts the check on the new revision. A
  check with temporary disk or severity inputs uses its independently
  writable revision and the ordinary rebuild ceiling.

### Concurrency, worker pool, and stack sizing

- **Worker resolution (`resolve_jobs`)**: Precedence is `--jobs` flag >
  `VLIE_JOBS` env var > `[analysis] jobs` in `.vlie.toml` >
  `Jobs::auto`. `VLIE_JOBS` serves CI images that cannot alter a command
  line, and `[analysis] jobs` lets a repository pin a default for
  everyone. `0` means auto-detect rather than zero threads so a
  higher-precedence surface can override a fixed lower-precedence value
  with auto-detection; when `0` is supplied on a surface, `resolve_jobs`
  returns `Jobs::auto` paired with that winning `JobsSource` (not
  `JobsSource::Auto`). Non-numeric `VLIE_JOBS` values are ignored and
  fall through. `Jobs::auto` calls `std::thread::available_parallelism`
  so auto-detection honors both cgroup CPU quotas and thread affinity
  (avoiding oversubscribing a constrained container on a many-core
  host), falling back to `Jobs::Serial` if the platform call fails.
- **No in-process memory-derived job cap**: `Jobs::auto` reads only
  `available_parallelism` and does not apply a `--max-memory` worker cap
  to `vlie check`, because Salsa memos are shared across workers (adding
  2.3–5.3 MB per worker) and a hard mid-analysis in-process memory cap
  is not realistically enforceable; memory-aware concurrency scheduling
  runs across projects in `check-corpus` (`SPC-0820`). A per-worker
  memory cap would only be reconsidered if per-worker transient
  allocation grew to a significant share of peak RSS (tens or hundreds
  of MB per worker) or Salsa memo tables stopped being shared across
  worker handles, in which case it must act strictly as a monotonic
  upper bound applied after CLI/env/config/auto resolution using a
  maintained RSS-per-job curve.
- **Serial and pool execution**. Empty batches return immediately.
  `Jobs::Serial` and passes with at most one item run directly on the
  caller's thread (`REQ-3207`). Under `Schedule::LongestFirst` an item
  is a task (a body, or a body-less file), so a single file can still
  use multiple workers to force its bodies. Larger parallel passes build
  an owned Rayon pool for standalone commands of
  `min(jobs.threads(), items.len())` workers named `vlie-analysis-{i}`
  with the analysis stack size and the caller's context
  (`vlie_core::context`), which decides whose log their events go to
  (`REQ-7385`, `REQ-7396`, `REQ-3208`). If pool construction fails the
  driver logs a warning and runs serially. Work in a shared scheduler
  (`SPC-0755`, `SPC-0260`) uses its fixed workers. A batch coordinator
  acquires available batch worker permits without waiting, up to its
  configured jobs less one coordinator. LSP diagnostic batches supply
  workers already admitted by the background budget. The coordinator
  also analyzes tasks, so a two-job pass can use two workers. Shared
  workers own their tasks and database handles and carry the caller's
  context and cancellation scope. The coordinator joins those workers
  without running other sessions' queued work.
- **Handle cloning**: The parent thread clones one database handle per
  additional worker and moves the owned handle into that worker,
  avoiding any `&D: Send` (`D: Sync`) requirement (`REQ-1043`). Rayon's
  `map_init(|| db.clone, ...)` cannot compile because its closure
  captures `&D` across threads (requiring `D: Sync`), and cloning per
  work item is forbidden because it allocates a `ZalsaLocal`
  (`RefCell<QueryStack>` and page cache) per item instead of per worker;
  `StorageHandle<Db>` with `into_storage` is the supported counterpart
  when spawning workers without an existing database to clone. Because
  each per-worker clone allocates its own `ZalsaLocal` query stack and
  page cache, baseline worker memory scales with worker count. This
  cloning design would only reverse if Salsa made `salsa::Storage`
  `Sync` (allowing one shared `&D`) or if profiling showed per-worker
  `ZalsaLocal` overhead dominating short batches, favoring
  `StorageHandle`.
- **Subtype instrumentation in worker threads**. Subtype checks record
  an aggregate count with one relaxed atomic increment per entry, using
  constant space across all workers (`SPC-0830`).
- **LRU memo-capacity scaling**: Salsa LRU memo capacities scale with
  pool worker count
  (`vlie_analysis::set_memo_capacity(&mut db, jobs.threads, memo_scale)`
  in `crates/app/vlied-check/src/load.rs`, `SPC-0120`) so concurrent
  workers do not evict each other's hot entries and turn memo hits into
  re-parses.
- **Bounded prefetch and worker ceiling (`REQ-7385`, `REQ-3121`)**:
  Classpath archive prefetch (`vlie_stubs::prefetch_archives` in
  `crates/app/vlied-check/src/load.rs` for `vlie check`, and
  `Prefetch::replace` in
  `crates/app/vlie-lsp-session/src/server/indexing.rs` for the language
  server) runs on the shared scheduler's background lane when one is
  active. Each worker requires a background permit, up to
  `min(4, jobs)`. A standalone CLI check uses a private bounded I/O pool
  (`vlie-prefetch-{i}`) and at most `jobs` CPU-bound analysis workers. A
  new archive list is handed to the workers already alive, so reloads
  never add threads beyond the cap (`SPC-0740`).
- **Worker stack size and depth budget**: `vlie_runtime::depth::enter`
  maintains one shared thread-local `DepthGuard` counter
  (`MAX_DEPTH = 2_000`) for parser nesting on explicit heap-backed task
  stacks (`SPC-0430`). HIR lowering and downstream semantic passes run
  iteratively without a per-pass recursion cap; `DepthGuard::drop`
  restores depth on both normal return and unwind so caught panics never
  shrink the thread's budget. Every thread running analysis
  (`crates/app/vlied/src/main.rs`, `vlie-analysis/src/driver.rs`,
  `vlie-lsp/src/executor.rs::analysis_runtime`, `vlie-corpus`) reserves
  `vlie_runtime::depth::stack_size` (default `256 MiB` lazily committed
  virtual address space — for example, 4 GiB reserved across 16 workers
  — configurable via `VLIE_STACK_SIZE` in `64..=4096 MiB`) as generous
  headroom for deeply nested Salsa query stacks, independent of parser
  and lowering depth (`REQ-7397`, `REQ-9889`).

### Analysis tracing

When debug stage tracing is enabled, each worker in an owned pool or
shared scheduler enters the caller's tracing dispatcher and current span
while processing its work. The worker releases that context at scope
exit, including on unwind. The serial path and shared pass coordinator
inherit their caller's context directly.

### Cancellation and server-mode requeueing

The driver supports cancellation of in-flight batches in two modes
(`REQ-7372`):

- **Batch and streaming modes**. A revision, stale lazy-load
  (`Db::has_stale_load`), or local cancellation stops workers from
  claiming further work and returns `Err(DriverError::Cancelled)`
  (`REQ-7392`). On `salsa::Cancelled::PropagatedPanic`, unit panic
  boundaries check `Db::has_stale_load` alongside revision cancellation
  so a sibling unwinding on a hash-mismatched lazy load cancels cleanly
  rather than turning into a partial `J90001`/`K90001` report. For a
  finite daemon call or a script run, workers check the call’s stop flag
  at each unit boundary, and their cloned Salsa handles register tokens
  with that call (`SPC-0110`, `SPC-0755`). A streaming caller can
  already have received a prefix of that revision. The LSP propagates
  cancellation to its snapshot executor, which handles retries and
  protocol errors (`SPC-0260`). A finite call attached to an editor
  takes a read-only snapshot on the editor main loop and registers its
  own cancellation on the command handle and its workers. The editor's
  owner handle retains its own cancellation state.
- **Server mode (`diagnostics_resuming`)**: Each round takes a snapshot
  from `snapshot` (returning `Err(DriverError::Cancelled)` if `None`)
  and runs every unit at `level`, without aborting siblings on a
  mid-round cancellation. `events` sees each unit's outcome on the
  calling thread, in schedule order, as soon as every unit scheduled
  before it is done, as `DriverEvent::Finished` with its report or
  `DriverEvent::Cancelled`, together with the round's snapshot, so a
  caller renders a report on the revision that produced it. A round with
  a cancelled unit ends with `DriverEvent::Requeued`, drops its snapshot
  and every worker handle, and only then asks `snapshot` for the next
  one, so a write waiting on the old revision is never held up by the
  run that waits for the new one. Every supplied snapshot shares the
  storage that created the units' input handles. On storage replacement
  the caller's `snapshot` returns `None` so fresh work can be prepared.
  The next round runs the whole batch again (`REQ-9887`). A round with
  no cancelled unit returns its reports in caller order with its
  snapshot (`Resumed`); an empty batch takes one snapshot and runs no
  round. `diagnostics_resuming` caches no unit results outside Salsa — a
  driver-side cache beside Salsa would go stale on input edits,
  violating `REQ-1039` — composing reports again from stage memos that
  remain valid when the requeued round starts. A durability decrease
  invalidates dependent memos even when the declaration values are equal
  (SPC-0110). Reuse across body edits is verified when the editor text
  is already at `LOW` durability.

### Determinism, invariance, and fuzz testing

- **Source-of-order determinism invariants (`REQ-8540`)**: Sorting at
  output alone is insufficient because FQN collision winners change
  which diagnostics exist. Determinism is preserved at three boundaries:

1. `Workspace.files` preserves discovery order
   (`crates/workspace/vlie-workspace/src/bootstrap/apply.rs`) and
   `workspace_type_index` resolves FQN collisions deterministically
   (`crates/frontend/vlie-declaration-index/src/decl_queries/source_index.rs`).
2. `all_diagnostics` stably sorts per-file diagnostics by
   `(range.start, range.end)` after fixed-order stage concatenation
   (`crates/analysis/vlie-analysis/src/composition.rs`).
3. CLI formatters sort by file and position
   (`crates/app/vlied-output/src/output.rs`).

- **Hash containers (`REQ-8541`)**: Analysis code uses `FxHashMap` and
  `FxHashSet`, and `BTreeMap` or a `Vec` wherever iteration order
  selects a winner (classpath or module-path precedence). `clippy.toml`
  lists `std::collections::HashMap` and `HashSet` in `disallowed-types`,
  and `clippy::disallowed_types` is denied workspace-wide, so either
  type fails Clippy unless an
  `#[expect(clippy::disallowed_types, reason = "...")]` justifies it.
  The two `DashMap`s in `vlie-salsa` are only read, written, and removed
  by key and are never iterated.
- **Jobs invariance (`REQ-1078`, `REQ-7370`, `REQ-7401`, `REQ-7402`,
  `REQ-8540`)**:
- `tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs`
  analyzes every file of the diagnostics gold suite's recursion fixtures
  (`tests/diagnostics/{java,kotlin}/10-type-inference/`: self-recursion
  including explicit type arguments, overload probes in both declaration
  orders, and direct two-member and indirect `a -> b -> c -> a` cycles
  within one file and across files), mutually recursive Java control
  bodies and a mixed batch through `Schedule::LongestFirst` at 1, 2 and
  8 workers, 5 runs each, on a fresh database for every run and for the
  serial baseline. It asserts that every run reports the same complete
  diagnostics, context included, in the same order, and that each
  fixture reports the diagnostics it states at the fixture positions it
  states: `K10001` on every member of each Kotlin cycle and at each call
  that reaches one, and the one `J08001` each Java fixture states in its
  last cycle member.
- `cargo xtask check-jobs`
  (`crates/tools/vlie-xtask-verify/src/check_jobs.rs`) runs `vlie check`
  on a real corpus project at `--jobs 1` twice (determinism control,
  `REQ-8540`), `--jobs 2`, and `--jobs 0` (all cores), alongside
  `cargo xtask check-corpus --verify-determinism`
  (`crates/tools/vlie-real-project-corpus/src/check_corpus/check.rs`).
  It compares both the exit status and the diagnostics on stdout, and
  fails when a run exits with a status other than `0` or `1`, because
  such a run analyzed nothing, or when the diagnostic output is not
  valid UTF-8. An incomplete run takes precedence over a diagnostic
  difference in another run. The project list is discovered once for the
  batch. The difference identifies the first differing line, including a
  missing line or different line endings.
- On merge groups, manual verification, and eligible nightly runs,
  `.github/workflows/build-and-test.yml` runs `jobs-invariance` with the
  downloaded `xtask` and `vlie` binaries. It invokes
  `xtask check-jobs --project hikaricp --binary "$RUNNER_TEMP/debug-binaries/vlie"`
  (`REQ-7402`). When no cached copy of the prepared project matches, the
  job first runs `cargo xtask ci prepare-hikaricp`, which prepares it
  with `vlie-corpus`, up to three times, because Maven downloads the
  project's plugins and dependencies there. The first attempt uses Maven
  Central directly. The remaining attempts use the Google-hosted Central
  mirror so a failure of the primary endpoint does not prevent
  dependency resolution. The job fails if all three attempts fail.
- **Full-pipeline fuzzing (`REQ-9892`)**:
  `fuzz/fuzz_targets/full_pipeline.rs` (`fuzz/Cargo.toml`) exercises the
  complete pipeline from parse to semantic diagnostics under
  `cargo fuzz` on mutated source files. The nightly fuzzing workflow
  runs it for an hour, seeded with the Java, Kotlin and script gold test
  sources (`SPC-0790`). It uses the schedule and the stack size of
  `vlie check`.

## Failure paths

- **Stage and unit panic boundaries**. Each available diagnostic stage
  and aggregate post-processing run inside `catch_unit` in the untracked
  composer (`SPC-0240`). Unit collection, each file’s cost estimate, and
  each body’s forcing use the same boundary. All Cargo profiles keep
  `panic = "unwind"` (`REQ-1045`, `SPC-0110`).
- A revision or explicit `salsa::Cancelled` (`PendingWrite`, `Local`,
  etc.) maps to `DriverError::Cancelled`.
- `catch_unit` asks `Db::call_cancelled` before each unit of work, so a
  cancellation of the caller's call (`vlie_salsa::CallCancellation`,
  `SPC-0110`) that arrives between two queries of a worker isn't lost.
  The workers' handles are clones of that handle, so it cancels them all
  (`REQ-0788`).
- On `salsa::Cancelled::PropagatedPanic`, the worker asks
  `Db::call_cancelled`, checks `Db::has_stale_load`, and probes
  `unwind_if_revision_cancelled` while it holds its snapshot. A
  cancelled caller, a stale lazy source load, or a pending write cancels
  the batch. Otherwise a propagated or ordinary panic yields an internal
  error on the affected file’s first line (`K90001` for Kotlin and
  `J90001` for Java). The diagnostic uses a stable stage name and fixed
  summary. The driver logs the available panic message with the file and
  stage through `tracing::error!`. Reads while forming the log and the
  diagnostic honor cancellation. `vlie check` sends driver errors to
  stderr on every run.
- A body whose forcing panics still decrements its file’s outstanding
  count. A file whose cost estimate panics is planned with no bodies.
  Collection runs in either case. If collection itself recovers a panic,
  its stage or unit internal errors mark the partial report. If
  collection completes without a panic, the driver adds a unit internal
  error for the preparatory failure and marks the report partial.
  Partial units contribute no file cost to the ledger. Other file
  reports are preserved.
- Under `Schedule::LongestFirst`, a cancellation while estimating,
  forcing, or collecting abandons the batch with
  `Err(DriverError::Cancelled)`: the worker raises a shared stop flag so
  no worker claims further work, and the coordinator also raises it when
  it leaves for any reason.
- **Flow isolation by construction**: Within `vlie-cfg-queries`,
  failures in one function's, variable's, or pass's flow analysis return
  partial/poisoned results without stopping flow diagnostics for other
  functions or variables (`REQ-8591`, `SPC-0620`).
