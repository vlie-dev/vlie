---
id: SPC-0640
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-2900,
    REQ-2901,
    REQ-2902,
    REQ-2903,
    REQ-2904,
    REQ-2905,
    REQ-2906,
    REQ-2907,
    REQ-2908,
    REQ-2909,
    REQ-2910,
    REQ-2911,
    REQ-2912,
    REQ-2913,
  ]
---

# Analysis framework: models, builders, tiers, and checks

## Status

| Aspect                                                                                                      | State                                                                                                             | Owning crates / modules                                                                                                                                                                                                                                                    |
| ----------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Syntax analysis (`SyntaxCheck` / `SyntaxContext`)                                                           | Implemented                                                                                                       | `crates/syntax/vlie-syntax/src/analysis/`                                                                                                                                                                                                                                  |
| Semantic analysis (`SemanticCheck` / `SemanticVisitor` / `SemanticContext`)                                 | Implemented                                                                                                       | `crates/analysis/vlie-analysis/src/semantic.rs`, `semantic/{java,kotlin}/`                                                                                                                                                                                                 |
| HIR analysis infrastructure (`HirCheck` / `HirVisitor` / `HirContext` / `HirFileCheck` / `hir_diagnostics`) | Implemented (`builtin_hir_checks` holds the Java division check, `builtin_hir_file_checks` the file-level checks) | `crates/analysis/vlie-analysis-hir-context/src/lib.rs`, `crates/analysis/vlie-analysis/src/hir.rs`, `crates/frontend/vlie-hir-model/src/walk.rs`                                                                                                                           |
| Diagnostic aggregation (`all_diagnostics`), suppressions, and parallel batch `driver`                       | Implemented                                                                                                       | `crates/analysis/vlie-analysis/src/{composition,driver}.rs`, `crates/analysis/vlie-analysis/src/driver/schedule.rs`, `crates/analysis/vlie-analysis-suppression/src/suppression.rs`, `crates/analysis/vlie-analysis-compilation/src/{compilation,class_files,external}.rs` |

## Scope

The analysis framework separates building immutable compiler models
(Layer 1) from running diagnostic analyses over them (Layer 2). Layer 1
builders remain cohesive, bidirectional, order-sensitive algorithms
outside the extension surface so untrusted checks cannot corrupt
inference, name resolution, or control flow; Layer 2 analyses are
order-free read-only consumers over finished immutable models
(`REQ-2900`). Because of this split, Vlie carries two diagnostic
emission paths (model by-products and Layer 2 analyses), and user or
Starlark diagnostic analyses read finished models without altering model
construction (model-altering compiler and processor plugins use narrow
structured data hooks rather than visitor callbacks inside builders).
Reconsider this separation only if a profile shows the separate Layer 2
HIR walk over the finished model costing a large share of `vlie check`
time that folding checks into builders would remove, or if a required
user customization must alter model building beyond structured plugin
hooks.

The built-in Kotlin DataFrame compiler-plugin model uses an inference
hook after call selection. The configured plugin and the resolved
operation's declared refinement contract determine the hook's
applicability. Its typed inputs produce an owned schema declaration and
an applied result type; the ordinary inference and receiver algorithms
consume those types. Incremental comparisons identify the producing file
by its path across databases and retain the body, call index and column
order (`SPC-0700`). The declaration-stage hooks take raw declarations as
specified in `SPC-0330`.

The framework defines the platform vocabulary, the three analysis tiers
(syntax, semantic, and HIR), the non-recursive HIR traversal primitive,
diagnostic aggregation (`all_diagnostics`), and the shared
parallel/serial batch driver (`driver.rs`). It spans
`vlie-parse-queries` (syntax analysis and parse queries),
`vlie-declaration-index`, `vlie-hir-queries`, `vlie-name-resolution`,
`vlie-inference-bodies`, `vlie-cfg-queries`, and `vlie-analysis`
(semantic analysis, HIR analysis, module graph, suppressions,
aggregation, and batch execution). Flow analysis over `Cfg` is specified
separately in `SPC-0620`; Starlark annotation-processor extensions are
specified in `SPC-0330`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Vocabulary

- **Model**: An immutable artifact produced by a compiler stage
  (`TokenStream`, `ParseResult`/`Cst`, `ItemTree`, `FileImportMap`,
  `BodyWithSourceMap`, `InferenceResult`, `Cfg`, `ModuleGraph`).
- **Model builder**: The Salsa query (or pure function) that produces a
  model and records facts without mutating prior models. Intrinsic
  diagnostics raised while building a model are model by-products
  (`REQ-2905`).
- **Analysis**: A read-only pass that consumes one or more immutable
  models and emits diagnostics or derived facts (`REQ-2900`). The
  framework uses "analysis" rather than "validator" or "analytics pass"
  as the concept name (`REQ-2908`).
- **Check**: One registrable rule inside an analysis (`SyntaxCheck`,
  `SemanticCheck`, `HirCheck`, `HirFileCheck`), declaring the
  language(s) and (for CST tiers) diagnostic codes and interested node
  kinds.
- **Visitor**: A per-run stateful instance minted by a check
  (`SemanticVisitor`, `HirVisitor`; stateless `SyntaxCheck` serves as
  its own visitor) receiving traversal callbacks (`visit` or
  `enter`/`exit`, plus `finish`).
- **Context**: The read-only facade handed to each visitor
  (`SyntaxContext`, `SemanticContext`, `HirContext`).
- **Analysis pass**: The driver query (`syntax_check_diagnostics` /
  `syntax_diagnostics`, `semantic_diagnostics`, `hir_diagnostics`,
  `file_flow_diagnostics`, `module_diagnostics`) that multiplexes
  registered checks over one traversal; individual checks are never
  separate Salsa queries (`REQ-2904`).

Where implementation names diverge from this vocabulary, the code aligns
to match (`REQ-2907`).

### Models and builders

Builders are named after the model they produce, with variants expressed
as qualifiers (`REQ-2901`):

| Model                 | Builder                              | Crate                    | Intrinsic diagnostics query                                   |
| --------------------- | ------------------------------------ | ------------------------ | ------------------------------------------------------------- |
| `TokenStream`         | `lexer::{java,kotlin}::token_stream` | `vlie-parse-queries`     | `lexer_diagnostics`                                           |
| `ParseResult` (`Cst`) | `diet_cst`, `full_cst`               | `vlie-parse-queries`     | `parser_diagnostics`                                          |
| `ItemTree`            | `item_tree`                          | `vlie-declaration-index` | —                                                             |
| `FileImportMap`       | `file_import_map`                    | `vlie-name-resolution`   | `resolution_diagnostics`                                      |
| `BodyWithSourceMap`   | `function_body`                      | `vlie-hir-queries`       | `BodySourceMap::diagnostics` (forwarded by `hir_diagnostics`) |
| `InferenceResult`     | `inference`                          | `vlie-inference-bodies`  | `type_diagnostics`                                            |
| `Cfg`                 | `cfg`                                | `vlie-cfg-queries`       | `flow_diagnostics` / `file_flow_diagnostics`                  |
| `ModuleGraph`         | `module_graph`                       | `vlie-analysis`          | `module_diagnostics`                                          |

The workspace module graph reads structural descriptor and package
projections. Descriptor trivia and source body edits preserve its
memoized declaration facts, while compilation diagnostics consume the
package-independent descriptor catalog (see `SPC-0630`).

### Three analysis tiers

| Tier              | Walks                                                            | Check trait                | Visitor                                  | Context                                               | Crate / Query                                                                         |
| ----------------- | ---------------------------------------------------------------- | -------------------------- | ---------------------------------------- | ----------------------------------------------------- | ------------------------------------------------------------------------------------- |
| Syntax analysis   | CST (`walk_iterative` explicit `WalkEvent::{Enter, Exit}` stack) | `SyntaxCheck`              | `SyntaxCheck` (self)                     | `SyntaxContext` + `ParentMap`                         | `vlie-parse-queries` (`syntax_check_diagnostics` / `syntax_diagnostics`, `lru = 128`) |
| Semantic analysis | CST (`descendants`)                                              | `SemanticCheck`            | `SemanticVisitor`                        | `SemanticContext`                                     | `vlie-analysis` (`semantic_diagnostics`, `lru = 128`)                                 |
| HIR analysis      | HIR (`walk_body` explicit `WalkStep::{Enter, Exit}` stack)       | `HirCheck`, `HirFileCheck` | `HirVisitor` (per body), none (per file) | `HirContext` (per body), `SemanticContext` (per file) | `vlie-analysis` (`hir_diagnostics`, `lru = 128`)                                      |

- **Syntax analysis (`crates/syntax/vlie-syntax/src/analysis/`)**:
  `walk_iterative` (`crates/syntax/vlie-syntax/src/analysis/mod.rs`)
  walks the CST with an explicit
  `WalkEvent::{Enter(SyntaxNode), Exit(TraversalFrame)}` stack (matching
  `SPC-0480`), dispatching by `interested_kinds` to `SyntaxCheck::visit`
  / `visit_with_context` and skipping configurable checks disabled via
  their declared `codes`. `REQ-2913` is enforced at compile time:
  `crates/syntax/vlie-parse-queries/Cargo.toml` depends only on
  `crates/base/` and `crates/syntax/` crates (no resolution,
  declaration, HIR, or inference crates) and
  `SyntaxCheck::visit`/`visit_with_context` receive no `&dyn Db`.
- **Semantic analysis
  (`crates/analysis/vlie-analysis/src/semantic.rs`)**: Instantiates
  per-language `builtin_semantic_checks(language)` visitors
  (`java::checks` / `kotlin::checks`). Every registered Kotlin semantic
  diagnostic code has one check owner, verified by
  `kotlin_semantic_codes_have_unique_owners`. The driver builds a
  kind-indexed `Dispatch` table (`universal` + `by_kind`), walks
  `cx.cst_root.descendants` once calling `visit`, then calls `finish` on
  every visitor. `SemanticContext` exposes `db`, `file`, `language`,
  `view` (`ClassViewKey`), `check_enabled`, `type_decl`, `functions`
  (for the checks that read lowered bodies without inference, such as
  constant folding), `cst_root`, `import_map`, `resolve_type_ref_at`
  (with enclosing class/type-parameter scoping),
  `lexical_type_declaration` (source identity for members of local and
  anonymous classes), and `member_type_is_ambiguous`. Java checks that
  inspect the declaration denoted by a visited class node use
  `semantic::common::declared_class`. Top-level and member classes have
  the identity of their file and class path even when an inherited
  member type has the same name. Body-local classes use the identity of
  the declaration recorded by HIR. On the first lookup of a local class
  or statement scope, `SemanticContext` indexes both by syntax kind and
  file range across the file's functions and field initializers. Later
  lookups reuse the index for that context. Anonymous declarations have
  a lazy index in body order with a lookup by reporting range. The
  anonymous type links each declaration to its creating expression in
  that body, including enum constants whose expression and declaration
  have different ranges. Only HIR checks read the selected constructor
  from inference. Checks read a local class's members and modifiers
  through HIR. A class item for a source path comes from the current
  view's declaration tree. Under `REQ-2912`, semantic checks read
  declarations, resolution, and declaration-level type helpers
  (`SubtypeChecker`, `parameterized_supertypes`, `direct_supertypes`,
  `MemberParameters`, `ReturnSubstitution`, `TypePrinter`,
  `potentially_ambiguous`, `parameterized_collisions`,
  `inherited_interface_conflicts`, `erased_parameter_names`) rather than
  body `inference`, because calling `vlie_inference_bodies::inference`
  inside file-level `semantic_diagnostics` ties every semantic check to
  every body edit (defeating the `ItemTree` invalidation firewall in
  `SPC-0120`) and exposes declaration checks to inference error
  cascades. `SemanticContext` has no accessor for inference results, and
  no file under `crates/analysis/vlie-analysis/src/semantic.rs` or
  `crates/analysis/vlie-analysis-declarations-java/src/` calls
  `inference` or `infer_body`; the static test
  `tests/crates/vlie-testsuite/tests/it/semantic_tier_reads_no_inference.rs`
  fails when one does. A rule that needs an inferred type or a body's
  call and name resolutions is a HIR-tier check.
- **HIR analysis (`crates/analysis/vlie-analysis/src/hir.rs`)**:
  Enumerates `vlie_hir_queries::file_functions(db, file)` and
  `file_field_initializers`, forwards `bwsm.source_map.diagnostics`, and
  runs two kinds of check, each gated by the codes it reports. A
  per-body `HirCheck` (`builtin_hir_checks(language)`: Java
  `DivisionByZero`, and the Kotlin `DivisionByZero`, `EmptyRange` and
  `TrimMarginBlankPrefix` checks of `SPC-1932`, and
  `KotlinOptInUsageCheck` of `SPC-1660`) gets a `HirContext` over
  `Body`, `BodySourceMap`, `BodyScopes`, and `InferenceResult`, and
  every applicable `HirVisitor` is driven in one non-recursive walk via
  `vlie_hir_queries::walk_body`. `HirContext` is the built-in Layer 2
  facade over a finished body model (no separate `SemanticModel` type
  exists) and exposes `db`, `func`, `file`, `language`, `check_enabled`
  (delegating to `vlie_salsa::check_enabled`), `body`, `scopes`
  (`&BodyScopes`), `cfg` (reads its graph provider lazily once per body
  walk; ordinary body walks select `vlie_cfg_queries::body_flow_graph`,
  while explicit model inputs can select `vlie_cfg_queries::body_cfg` at
  construction. A check that never reads `cfg` creates no flow-query
  dependency), `expr`, `stmt`, `type_of` (applying
  `capture_upper_bound`), `call_resolution`, `path_resolution`,
  `field_resolution`, `inference`, `source_map`, `implicit_receivers`
  (the Kotlin receivers in scope at an expression, from the supplied
  body's scope map and inference result, with enclosing receivers read
  once per body), and
  `expr_diagnostic_range`/`expr_range`/`stmt_range`/`node_range`. A
  file-level `HirFileCheck` (`builtin_hir_file_checks(language)`, in
  `crates/analysis/vlie-analysis-hir-java/src/java/` and
  `crates/analysis/vlie-analysis-hir-kotlin/src/hir/`) runs once per
  file with the `SemanticContext` for the declarations it reads and
  calls `vlie_inference_bodies::inference` itself; it carries the rules
  that read body inference (which the semantic tier never reads),
  aggregate across bodies, or report a file's first use of a feature:
  the type-dependent Java version gates and preview use (`J27006`,
  `J27011`, `J27013`, `J27014`, `J27022`), annotation element values
  that read local variables or inferred lambda parameters (`J15028`),
  pattern-variable redeclaration across body scopes (`J05005`,
  `J05014`), synthetic-name conflicts (`J05016`), non-denotable captured
  enclosing types of anonymous classes (`J07018`), possible `this`
  escape (`J24011`), varargs of an anonymous class's constructor
  (`J09015`), deprecation of the constructor an anonymous class calls
  (`J30001`, `J30002`), the limits of the constant strings a class
  writes (`J08040`, `J08041`), and the construction and initializer
  checks: field forward, self, and qualified-self references (`J24001`,
  `J24012`, `J24015`), illegal enum static field references (`J24013`),
  early construction-context instance member uses and initialized-field
  assignments (`J24002`, `J24003`), and recursive constructor
  invocations (`J24004`). Purely declaration- and CST-scoped Java rules
  stay in the semantic tier (`vlie-analysis-*-java`), while rules that
  require inferred expression or binding types or body call/name
  resolutions live in `vlie-analysis-hir-java`. Kotlin's file checks are
  the unused-import rule (`K50001`, `SPC-1950`), which reads what every
  body of the file calls by convention, and the outer-class receiver
  rule (`K07004`, `SPC-1580`), which reads the receivers inference found
  for lambdas.

**Multiplexed pass-query invariant (`REQ-2904`)**: Each built-in tier
driver (`syntax_check_diagnostics`, `semantic_diagnostics`,
`hir_diagnostics`) is a single `#[salsa::tracked(lru = 128)]` query
multiplexing plain trait-object checks over one non-recursive walk,
avoiding separate per-check IR walks while keeping the pass query as the
Salsa dependency and cache boundary; no individual `SyntaxCheck`,
`SemanticCheck`, or `HirCheck` is a tracked query. Check dispatch order
within a multiplexed walk is not a contract; output ordering comes from
sorting by source range. Caching is per pass rather than per check, so
editing any model part read by one check — or toggling configuration for
one check — invalidates and reruns the entire pass for that file. Split
a check into its own query only if an editing-session profile shows
whole-registry reruns cost more than the shared walk saves, or if an
expensive check (such as user, WASM, or Starlark rules separated into
per-rule queries) dominates the pass.

**Iterative traversal coverage (`REQ-2902`, `REQ-2903`)**:
`syntax_check_diagnostics` / `syntax_diagnostics` (explicit `WalkEvent`
stack), `semantic_diagnostics` (Rowan `descendants` cursor), and
`hir_diagnostics` (`walk_body` explicit `WalkStep` stack) are
non-recursive, as are expression typing
(`crates/infer/vlie-inference-bodies/src/worklist_walk.rs`) and
import-map construction
(`crates/frontend/vlie-declaration-resolution/src/import_map.rs`). The
Java checked-exception diagnostic walk inside inference uses a task
stack for HIR traversal and for handler, catch, and lambda scopes, and
its collection of each `try` body's thrown set uses another
(`SPC-0650`). The jump-diagnostics walker inside
`vlie-cfg-queries::kotlin_jumps` uses a task worklist with
`vlie_hir_queries::each_child` for ordinary HIR children and explicit
frame entry, frame exit, and jump-check tasks (SPC-0620). CFG
construction in `builder.rs` drives Java and Kotlin HIR lowering with
one task worklist for expressions, statements, and their continuations
(SPC-0620). It uses explicit pattern worklists in `collect_pat_bindings`
and `pat_is_irrefutable`. The binding walk visits patterns in source
order and takes the bindings of the first `Or` alternative. The Java
capture collector uses a task worklist for HIR visits and lambda and
guard frames, with a separate operand worklist for guard bindings. JPMS
exported API signature traversal in
`module_graph/exports_leaks/type_syntax.rs` uses explicit worklists for
nested class qualifiers, generic arguments, wildcard bounds, and array
element types, visiting nested type arguments before the enclosing name.
Definite-assignment reads, effective finality, and declaration
collection use worklists over nested CFGs (SPC-0620).

A `HirCheck` and a `HirFileCheck` name the diagnostics they report, at
least one, and the pass runs it on a file only where the configuration
enables one of them, so a pass with no check enabled reads no inference
result (`REQ-3915`). The language registry it sits in,
`builtin_hir_checks` or `builtin_hir_file_checks`, decides which
language it runs on. A check reads only the finished `InferenceResult`:
a check that needs the inference walk's own tables stays in the
inference builder, because copying those tables into the result would
grow every body's result for `vlie check`.

A `SyntaxCheck`, a `SemanticCheck`, a `HirCheck` and a `HirFileCheck`
are gated by the codes they report, at least one, under one rule: the
driver makes no visitor for a check whose every code is configurable and
turned off on the file, so the check walks no node (REQ-3915), and runs
a check that reports any code configuration can't turn off.

### Non-recursive HIR traversal

`vlie_hir_queries::walk_body`
(`crates/frontend/vlie-hir-model/src/walk.rs`) drives an explicit stack
of `WalkStep::Enter(HirNode)` and `WalkStep::Exit(HirNode)` over
`HirNode::{Expr, Stmt}`:

1. Popping `Enter(node)` delivers `Enter(node)` to every visitor
   (`HirVisitor::enter`), pushes `Exit(node)`, and pushes `Enter(child)`
   for each child from `each_child` in reverse so children execute in
   source order, each completely before its next sibling (`REQ-2909`).
2. Popping `Exit(node)` delivers `Exit(node)` after all children have
   completed (`HirVisitor::exit`, `REQ-2910`).
3. After the walk finishes, `HirVisitor::finish` flushes whole-body
   diagnostics.

### Aggregation, suppressions, and batch driver (`vlie-analysis`)

```mermaid
flowchart LR
 SYN["syntax_diagnostics (vlie-parse-queries)"] --> ALL["all_diagnostics (vlie-analysis)"]
 RES["resolution_diagnostics (vlie-name-resolution)"] --> ALL
 TYP["type_diagnostics (vlie-inference-bodies)"] --> ALL
 FLW["file_flow_diagnostics (vlie-cfg-queries)"] --> ALL
 SEM["semantic_diagnostics (vlie-analysis)"] --> ALL
 HIR["hir_diagnostics (vlie-analysis)"] --> ALL
 MOD["module_diagnostics (vlie-analysis)"] --> ALL
 EXT["external::file_diagnostics"] --> ALL
 SUP["suppression::suppressions"] --> ALL
 ALL --> DRV["driver: diagnostics_for / diagnostics_for_streaming / diagnostics_resuming (Serial / Pool)"]
```

- **`all_diagnostics(db, file)`
  (`crates/analysis/vlie-analysis/src/composition.rs`)**: Composes the
  independently memoized stage queries outside Salsa. It combines all
  seven stage diagnostic streams plus `external::file_diagnostics`,
  skips source-path-only files, trims ranges, applies javac parser-error
  parity filtering for Java (`drop_syntax_errors_javac_drops`,
  `keep_first_use_of_each_feature`, `keep_first_source_path_miss`),
  drops unresolved-symbol and missing-import-target diagnostics for
  files and compilation views with incomplete classpaths (catch-all
  files, convention-detected Maven or Gradle sources in workspaces with
  no loadable synced model, and synced compilation views whose model is
  incomplete, while preserving full diagnostics on complete sibling
  compilation views of the same file, `SPC-0150`), applies file-local
  source suppressions (`suppression::suppressions`: `@SuppressWarnings`,
  `@Suppress`, `@file:Suppress`, `@SuppressLint`,
  `@Deprecated`/`@deprecated`, `// noinspection`, same-line markers,
  Checkstyle ranges, and XML `tools:ignore`), and sorts results by
  source range.
- **Batch driver (`crates/analysis/vlie-analysis/src/driver.rs`,
  `driver/schedule.rs`, `driver/longest_first.rs`)**: Provides three
  kinds of entry point: `diagnostics_for` (used by `vlie check` and
  `Session::diagnostics`), `diagnostics_for_streaming` and
  `diagnostics_for_streaming_at` (schedule-order, caller-thread delivery
  returning caller-ordered results, used by `vlie-lsp` document pulls
  and save warm-ups), and `diagnostics_resuming` (server-mode round
  requeueing on cancellation, used by `vlie-lsp` push publishes,
  closed-file ticks and `workspace/diagnostic` pulls). Supports
  `Jobs::{Serial, Pool(n)}` (`resolve_jobs`: CLI > `VLIE_JOBS` >
  `.vlie.toml` > auto), `Schedule::{Given, PriorityFirst, LongestFirst}`
  (preserving caller order in returned batches; `LongestFirst` forces
  bodies and collects each file on one barrier-free work list), and
  Salsa cancellation (`DriverError::Cancelled`) while isolating
  non-cancellation panics per unit. See `SPC-0130` for the streaming,
  scheduling, and cancellation contract.

### Diagnostic placement rules

Each diagnostic's emitting stage is independent of its `MM` theme number
(`REQ-2911`):

- **Tree structure only**: `SyntaxCheck` (`vlie-parse-queries`).
- **Resolved declarations**: `SemanticCheck` (`vlie-analysis`).
- **Intrinsic to building the typed model**: `vlie-inference-bodies`
  (`type_diagnostics`), `vlie-name-resolution`
  (`resolution_diagnostics`), or `vlie-parse-queries`
  (`lexer_diagnostics`/`parser_diagnostics`).
- **Separable rules over the finished typed HIR**: `HirCheck` and
  `HirFileCheck` (`vlie-analysis`).
- **Control-flow / dataflow facts**: `vlie-cfg-queries`
  (`file_flow_diagnostics`).
- **Cross-module JPMS rules**: `vlie-analysis` (`module_diagnostics`).

**Non-relocation rule for model by-products (`REQ-2905`)**: Diagnostics
a model builder must compute to build its model — inference's
`J08001`/`J08005`/`J08007`, resolution's unresolved names and imports,
and parser syntax errors — stay inline in the builder as model
by-products and are never relocated to a Layer 2 analysis, because the
builder owns the algorithm and relocating duplicates facts already
computed. Layer 2 (`HirCheck`, `SemanticCheck`) is strictly additive for
separable, order-free rules over finished models. Because
builder-emitted diagnostics sit outside the Layer 2 check registry,
configurable builder warnings gate explicitly on `check_enabled`.
Relocate a builder diagnostic to Layer 2 only if users need
check-registry reconfiguration that output filtering or `check_enabled`
cannot serve, or if diagnostic logic slows or complicates the core
builder while every needed fact is already stored in the finished model.

## Failure paths

- Checks receive read-only contexts over immutable models and cannot
  mutate model state (`REQ-2900`).
- The three tier drivers (`syntax_check_diagnostics`,
  `semantic_diagnostics`, `hir_diagnostics`) traverse CST or HIR without
  growing the native stack with tree depth. Expression typing, the
  checked-exception diagnostic walk, import-map construction, CFG
  construction, the jump- and capture-diagnostics walks, and the
  nested-graph definite-assignment helpers also drive their traversal
  with worklists (`REQ-2902`, `REQ-2903`, `REQ-9889`).
- In `driver::diagnostics_for` and `driver::diagnostics_for_streaming`,
  a `salsa::Cancelled` unwind cancels the whole batch
  (`DriverError::Cancelled`, after any schedule-order prefix already
  delivered to a streaming callback), while
  `driver::diagnostics_resuming` requeues cancelled rounds on the next
  snapshot; each panicking diagnostic stage contributes an internal
  error and a partial flag alongside successful stages (`SPC-0130`).
