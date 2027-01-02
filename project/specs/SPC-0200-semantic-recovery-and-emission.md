---
id: SPC-0200
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-1200,
    REQ-1202,
    REQ-1203,
    REQ-1204,
    REQ-1205,
    REQ-1206,
    REQ-1207,
    REQ-1208,
    REQ-1209,
    REQ-7506,
    REQ-7507,
    REQ-7508,
    REQ-7509,
    REQ-7510,
    REQ-7512,
    REQ-7513,
    REQ-7514,
    REQ-7800,
    REQ-8399,
    REQ-8400,
    REQ-8409,
    REQ-8526,
    REQ-9206,
    REQ-9207,
    REQ-9210,
    REQ-9889,
  ]
---

# Semantic analysis: error recovery and diagnostic emission

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented** — core recovery, emission stages, recursion guard, and `all_diagnostics` aggregation are live                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Owning crates / modules | `vlie-runtime` (`depth.rs`), `vlie-hir-model` (`lower/ctx.rs`, `expr.rs`), `vlie-name-resolution` (`import_map.rs`, `resolve/`, `types.rs`, `constant.rs`), `vlie-type-model` (`kind.rs`), `vlie-inference-bodies` (`lib.rs`, `expr.rs`), `vlie-type-views` (`table.rs`), `vlie-inference-context` (`context.rs`), `vlie-type-hierarchy` (`supertypes.rs`), `vlie-type-relations` (`subtype_checker/`), `vlie-cfg-model` (`builder.rs`, `dataflow.rs`), `vlie-cfg-queries` (`flow_diagnostics.rs`), `vlie-analysis` (`composition.rs`, `semantic.rs`, `hir.rs`), `vlie-analysis-modules` (`module_graph/diagnostics.rs`, `external.rs`), `vlie-analysis-symbols` (`suppression.rs`) |

## Scope

This specification defines the cross-layer contract across Vlie's
semantic pipeline (HIR lowering, name resolution, type inference,
control-flow/dataflow analysis, and semantic validation): how each stage
recovers from malformed or incomplete code, how diagnostics are emitted
without duplicating work, how recursion depth is bounded, and how
per-stage findings are aggregated for a file. Per-phase semantic rules
belong to their respective specifications (`SPC-0190`,
`SPC-0500`–`SPC-0640`), the diagnostic descriptor schema to `SPC-0230`,
detailed composition, deduplication, and suppression policies to
`SPC-0240` and `SPC-0250`, and LSP delivery to `SPC-0262`.

## Boundary

```mermaid
flowchart LR
 DietCST["diet_cst / ItemTree"] --> DeclProvider["DeclProvider / ScopedTypeIndex"]
 FullCST["full_cst"] --> Body["HIR body (function_body)"]
 DeclProvider --> Resolve["Name resolution (vlie-name-resolution)"]
 Body --> Resolve
 Resolve --> Infer["Type inference (vlie-inference-bodies)"]
 Infer --> Flow["CFG and dataflow (vlie-cfg-queries)"]
 Infer --> HirCheck["HIR analysis (vlie-analysis::hir)"]
 FullCST --> SemCheck["Semantic checks (vlie-analysis::semantic)"]
 DeclProvider --> SemCheck
 Resolve --> SemCheck
 Infer --> SemCheck
 Syntax["syntax_diagnostics"] --> All["vlie_analysis::all_diagnostics"]
 Resolve --> All
 Infer --> All
 Flow --> All
 SemCheck --> All
 HirCheck --> All
 Modules["module_diagnostics"] --> All
 External["external::file_diagnostics"] --> All
```

`vlie_analysis::compute_file_diagnostics` composes every available
per-file diagnostic stream outside Salsa (`REQ-9210`). The stage queries
retain their own memos. The driver uses this entry point for
`vlie check` and `vlie-lsp`. `vlie_analysis::all_diagnostics(db, file)`
returns the full-stage diagnostic list for clients that only need the
findings (`SPC-0240`).

| File-level query             | Owning crate / module                | Emission backend                                                                                                     |
| ---------------------------- | ------------------------------------ | -------------------------------------------------------------------------------------------------------------------- |
| `syntax_diagnostics`         | `vlie-parse-queries::queries`        | Model by-product (lexer + parser) and CST analysis (`SyntaxCheck`)                                                   |
| `resolution_diagnostics`     | `vlie-name-resolution::import_map`   | Model by-product (`FileImportMap::diagnostics`)                                                                      |
| `type_diagnostics`           | `vlie-inference-bodies`              | Model by-product (`inference`, implicit return types, field initializers, Kotlin member delegates)                   |
| `file_flow_diagnostics`      | `vlie-cfg-queries::flow_diagnostics` | Analysis (per-body `flow_diagnostics`, field initializers, Java `field_init` and `initializers`)                     |
| `semantic_diagnostics`       | `vlie-analysis::semantic`            | Analysis (single-pass CST walk over `builtin_semantic_checks`)                                                       |
| `hir_diagnostics`            | `vlie-analysis::hir`                 | Analysis (lowering diagnostics from `BodySourceMap::diagnostics` + `builtin_hir_checks` + `builtin_hir_file_checks`) |
| `module_diagnostics`         | `vlie-analysis::module_graph`        | Analysis (Java JPMS module-graph checks)                                                                             |
| `external::file_diagnostics` | `vlie-analysis::external`            | Captured build-tool (`javac`) diagnostics                                                                            |

Position-less compilation-level diagnostics (`compilation_diagnostics`,
`class_file_diagnostics`, and `werror_diagnostic` in `vlie-analysis`)
live alongside `all_diagnostics` and are reported per build module
rather than per source file.

## Behaviour

### Analysis past a syntax error

The per-file availability caps in `SPC-0240` select syntax-only
composition for saturated parse errors or a slow parse. The following
rules apply to the stages that remain available.

- **Regions with syntax errors**: Unparsed expression regions lower to
  `Expr::Missing`, whose `TypeKind::Error` absorbs downstream type
  checks (`REQ-8409`). A Java call or constructor with a missing
  argument draws no overload diagnostic, and a missing lambda body is
  not judged. In `vlie-cfg-queries` flow analysis, a body containing
  `Expr::Missing` (`!clean_parse`) skips reachability, completion and
  liveness diagnostics and the Kotlin `K19009` checks of a `return` in a
  lambda or an inline parameter captured or forwarded across a
  non-inline boundary (`REQ-2723`) while running definite assignment and
  finality checks (`REQ-2722`).
- **Java and Kotlin files**: No pipeline stage hides another stage's
  findings, and `process_diagnostics` has no parse-failure filter
  (`REQ-1209`). A syntax error in one body leaves the diagnostics of
  every other body and declaration in the file in place, and the
  per-binding flow diagnostics of `REQ-2722` survive through
  `all_diagnostics` even in the body that holds the error. This matches
  `javac --should-stop=ifError=FLOW` and kotlinc, which analyzes the
  recovered tree.
- **Java syntax errors**: Cascading syntax errors are pruned by
  `drop_syntax_errors_javac_drops` (`REQ-9787`), and `finish` keeps at
  most one `Error` per `Diagnostic::reported_at` offset, the earliest
  stage winning, after a parse error the check `javac` makes before it
  attributes the tree there (`REQ-1272`, `SPC-0240`).
- **Kotlin recovery**: A diagnostic that recovery could cause is absent
  at its cause, and no later stage filters it. The parser puts what it
  skips in `ERROR` nodes, which lower to `TypeRef::Error` or
  `Expr::Missing` and which no name resolution reads, and it ends an
  unclosed list before the next declaration (`SPC-0440`). The receiver
  checks skip a `super.` with no member (`SPC-1580`). The flow checks
  that depend on every path or every read skip a body with an
  `Expr::Missing` (`REQ-2723`).

### Diagnostic emission and stage responsibilities

- **Hybrid by-product vs. analysis rule**: Diagnostics that cannot be
  discovered without constructing a semantic model (`file_import_map`,
  `inference`) are recorded directly inside that query's result struct
  (without Salsa accumulators) so genuine by-product errors are not
  deferred and models are not re-walked. Rules that inspect
  already-built models live in analytics passes (`syntax_diagnostics`
  CST checks, `semantic_diagnostics`, `hir_diagnostics`,
  `file_flow_diagnostics`, `module_diagnostics`). Re-evaluate storing
  by-product diagnostics inside model query results if diagnostic
  changes measurably defeat Salsa backdating and invalidate IDE caches,
  or if the same diagnostic repeatedly double-emits across a by-product
  query and an analytics pass.
- **Unfused resolution and inference**: Name resolution
  (`file_import_map`, `resolution_diagnostics`,
  `visible_names_in_scope`) and type inference (`inference`,
  `type_diagnostics`) are independent cached Salsa queries rather than
  one monolithic HIR stage (`REQ-1207`). Keeping them separate lets the
  IDE query and rendering crates features (hover, completion,
  go-to-definition) reuse `file_import_map` and scope resolution without
  running inference diagnostics, trading extra Salsa query edges and
  separate walks; reverse only if profiling shows that boundary
  dominates `vlie check` and no IDE feature queries resolution without
  inference.
- **Extension recomputation**: Java declaration augmentation reads
  per-extension output memos. Updating an extension’s content
  invalidates its own output queries, while equal per-file outputs
  preserve the augmented declaration memo (`SPC-0330`). Kotlin files
  bypass declaration augmentation.
- **Shared memoized reads**: `SemanticContext`
  (`crates/analysis/vlie-analysis/src/semantic.rs`) exposes memoized
  `import_map`, `type_decl`, `functions`, and `db` queries so semantic
  checks read cached results instead of recomputing them (`REQ-7800`).
  `reference_index` reads the shared per-file semantic reference query
  (`SPC-0290`) for any file without requesting that file’s diagnostics.
- **Filed where detected**: Purely structural rules run in the CST
  validator (`vlie-parse-queries`) even when `javac` or `kotlinc`
  reports them in a later compiler phase (`REQ-1208`), keeping each rule
  next to the model that decides it so structural checks do not depend
  on CFG or type-inference stages. Unresolved use-site symbols belong to
  type inference (`vlie-inference-bodies`, matching `javac`'s `Attr`
  phase), while declaration-level resolved checks belong to
  `vlie-analysis::semantic`. As a theme-cohesion exception, single-unit
  CST checks belonging to a cohesive semantic theme (such as `J24005` in
  `semantic/java/construction.rs`, and `J25013` and single-unit JPMS
  checks in `semantic/java/modules.rs`) may live in
  `vlie-analysis::semantic` provided `vlie-parse-queries` does not
  duplicate them (`REQ-1252`). Move a structural check out of
  `vlie-parse-queries` into a semantic or typed stage if corpus projects
  or gold fixtures show it needs resolved names or types to avoid false
  positives, and revisit catalog navigation if users searching by
  compiler phase cannot locate rules. Each diagnostic's theme
  specification records its emission stage.
- **Cross-check deferral (`REQ-3408`)**: When two checks can fire on one
  root cause, the less precise check defers to the more precise
  diagnostic (for example, `SuperIsNotAnExpression` accepts `super?.`
  for `K12003`; `K16001` precedes the supertype-kind and final-class
  branches of `KSupertypeInitializedInInterface`, `KNullableSupertype`,
  `KSingletonInSupertype`, `KSupertypeNotAClassOrInterface`,
  `KFinalSupertype`, `KManyClassesInSupertypeList` and
  `KSupertypeAppearsTwice`; `K04003` defers unreadable properties to
  `K04002`). Because deferral couples the less precise check to the
  precise check's coverage, regression fixtures pin each deferred pair
  to single-reporting. An abstract super call omitting a default
  argument reports both `K07005` and `K13012`. Stop deferring if the
  reference compiler (`javac` or `kotlinc`) itself reports both
  diagnostics for that root cause.
- **Check registries**:
- `vlie_analysis::semantic::builtin_semantic_checks` dispatches per
  language over one shared pre-order CST walk (`Dispatch` indexed by
  `SyntaxKind`):
- **Java** (`crates/analysis/vlie-analysis-hir-java/src/java/mod.rs`):
  32 modules covering generics, compatibility, string limits,
  redeclaration/binary names, unresolved declaration types, version
  gates, synthetic names, processor extensions, preview features, lambda
  parameters, `this`/receiver/static context, inheritance/overrides/name
  clashes, varargs, ambiguous overloads, annotations/values, class kinds
  (records, sealed, enums, local/implicit classes), class-file access,
  initializers, exceptions, construction/forward references, modules,
  checked `throws`/catch, serialization, deprecation, auxiliary classes,
  raw types, identity (`@RequiresIdentity`), redundant constructs,
  `this`-escape, unused imports, and doc comments.
- **Kotlin** declarations are registered from
  `vlie-analysis-declarations-kotlin` for redeclaration and overloads,
  resolution and labels, generics and bounds, delegation, visibility,
  receivers, infix operators, and redundant declarations.
  `vlie-analysis-inheritance-kotlin` owns cyclic constructor delegation,
  expansive inheritance, supertype rules, class kinds, override rules,
  and declaration-site delegation restrictions.
- `vlie_analysis::hir::builtin_hir_checks`
  (`crates/analysis/vlie-analysis/src/hir.rs`) provides the Layer 2
  non-recursive body-walk registry (`HirCheck` / `HirVisitor` over
  `HirContext`). `builtin_hir_checks` holds the Java division check and
  the Kotlin literal checks of `SPC-1932`, `builtin_hir_file_checks`
  holds the file-level `HirFileCheck`s that read inference results
  (type-dependent version gates, synthetic names, `this` escape,
  anonymous-class constructors, early construction-context uses,
  constant string limits, local annotation values, Kotlin unused
  imports, outer-class receivers, tested types, operator modifiers, and
  package names used as values). The inheritance crate's Kotlin
  file-level registry also owns instance access before the super call
  and super calls that omit arguments. The Kotlin body registry includes
  opt-in usage. `hir_diagnostics` also forwards lowering diagnostics
  from `BodySourceMap::diagnostics` (such as `JInternalLimit` /
  `KInternalLimit`). Structural HIR validation
  (`vlie_hir_queries::validate_body`) runs in
  `vlie-source-conformance-corpus` and in CLI checks with `--strict`
  (`SPC-0750`).
- **Post-processing in `all_diagnostics`**:

1. Returns empty immediately for source-path-only files.
2. Concatenates all eight file-level streams and trims primary and
   same-file related ranges to significant tokens.
3. For Java: adjusts `JNotAStatement` `reported_at`, runs
   `drop_syntax_errors_javac_drops`, deduplicates first-use-per-file
   version-gate diagnostics, and deduplicates `J06010` source-path
   misses across earlier files of the compilation eligible for full
   semantic analysis (`SPC-0240`).
4. When `ClasspathCompleteness` marks a file or compilation view
   incomplete, suppresses unresolved-symbol and missing-import-target
   diagnostics on that view while keeping complete sibling compilation
   views of the same file active. This applies to catch-all files,
   convention-detected Maven or Gradle sources in workspaces with no
   loadable synced model, and synced compilation views whose model is
   incomplete (`SPC-0150`). Compilation-level configuration advisories
   explain classpath incompleteness and absent platform libraries
   (SPC-1833, REQ-7514).
5. When `DefaultBuild` marks a file outside the default build, retains
   warnings and drops `Error` diagnostics (`REQ-9760`).
6. In `finish`: filters by `vlie_salsa::check_enabled`, applies
   file-local source suppressions via `suppression::suppressions`, and
   enforces Java's one-`Error`-per-`reported_at` rule (`REQ-1272`),
   which leaves doclint errors out.
7. `StageFailures::finish` appends internal errors for recovered panics
   and stably sorts the combined findings by `(range.start, range.end)`
   (`REQ-9893`). There is no per-file count cap (`REQ-1273`).
8. Consumers apply `FileDiagnosticsConfig::resolve` with the file’s
   source origin (`SPC-0250`) to the reports from the analysis driver.
   The driver calls `compute_file_diagnostics` at the current
   availability level (`SPC-0240`).

- **Soundness gating**: Soundness comes first (under-report rather than
  risk false positives): neither waiting for a full analysis layer
  (blocking already-decidable structural or declaration facets) nor
  shipping heuristic approximations without the prerequisite layer
  (flagging valid code, such as a structural `BuilderInferenceError`) is
  acceptable. Diagnostics ship only when decidable with built analysis
  layers; checks requiring unbuilt layers stay reserved with a blocker
  note (`REQ-9206`), and shipped checks emit nothing for cases they
  cannot decide soundly (`REQ-9207`) — for example, `SPC-1630`'s
  local-receiver gate (`receiver_is_local`) on `K12005`, and
  `K12008`–`K12011`. Every shipped sound-subset diagnostic carries
  clean-negative gold fixtures proving skipped or unmodeled forms stay
  silent (such as
  `tests/diagnostics/kotlin/12-nullability/UnsafeCall_member-val-guarded.kt`),
  and regenerating the full gold suite after adding a check produces
  zero collateral changes. When a blocking layer lands, reserved cards
  are re-audited; users receive no signal listing which cases a
  sound-subset check skips. Revisit this policy if users report that
  silent false-negative gaps in shipped sound-subset diagnostics cost
  more than occasional false positives.

### Recursion depth and stack limits

`vlie_runtime::depth` (`crates/base/vlie-runtime/src/depth.rs`) provides
one thread-local recursion counter (`MAX_DEPTH = 2_000`) with an RAII
`DepthGuard` (`REQ-9889`):

- **Parser** (`vlie-parse-queries` Java and Kotlin expression,
  statement, type, and Java pattern drivers): execute on explicit
  heap-backed task stacks and hold one `DepthGuard` per nesting level
  via `depth::enter`; on exhaustion `Parser::depth_exceeded` reports
  `JInternalLimit` or `KInternalLimit` and stops descending.
  Declarations and annotations are plain functions that enter a driver,
  and that a driver calls. A declaration, a Java annotation value, and
  each entry into the expression and statement drivers and the Kotlin
  type driver hold a `NativeDepthGuard` from `depth::enter_native`
  (`MAX_NATIVE_DEPTH = 256`) through `Parser::enter_native`, which
  recovers in the same way when the budget is used up. `TreeSink` opens
  at most `MAX_TREE_HEIGHT = 12_000` nodes inside each other
  (`SPC-0450`), which bounds the recursion of dropping a
  `rowan::GreenNode`. With the three bounds, deeply nested input parses,
  and its tree is dropped, on a default 2 MiB thread.
- **Iterative walks**: Java and Kotlin HIR lowering
  (`vlie-hir-queries/src/lower/lower_java/driver/`,
  `vlie-hir-queries/src/lower/lower_kotlin/driver/`), expression typing
  (`vlie-inference-bodies/src/walk/drive.rs`), the Java
  checked-exception diagnostic walk and thrown-set collection
  (`SPC-0650`), Java constant evaluation
  (`vlie-name-resolution/src/constant/java.rs`), CFG construction
  (`vlie-cfg-queries/src/builder.rs`, SPC-0620), HIR analysis
  (`vlie-hir-queries::walk_body`), Java capture collection, and
  definite-assignment traversal of nested CFGs (`SPC-0620`) use explicit
  heap worklists without imposing their own expression-nesting limits.
- **Worker stack size**: Analysis worker threads reserve
  `DEFAULT_STACK_MIB = 256` MiB (overridable via `VLIE_STACK_SIZE`
  within `64..=4096` MiB) for headroom across deeply nested query call
  stacks.
- **Default-size stacks**: The full analysis pipeline—parsing
  (`vlie-parse-queries`), HIR lowering (`vlie-hir-queries`),
  `syntax_diagnostics`, `semantic_diagnostics`, `hir_diagnostics`, and
  `file_flow_diagnostics`—handles deeply nested Java and Kotlin input up
  to `MAX_DEPTH` on a 2 MiB thread, the Rust runtime's default. The
  `deep_nesting_default_stack` tests in
  `tests/crates/vlie-parser-tests/tests/it/deep_nesting_default_stack.rs`
  and
  `tests/crates/vlie-hir-tests/tests/it/deep_nesting_default_stack.rs`
  and the `deep_analysis` tests in
  `tests/crates/vlie-analysis-tests/tests/deep_analysis_default_stack.rs`
  cover Java and Kotlin.

## Failure paths

Every semantic stage produces recoverable values rather than aborting
(`REQ-1200`).

1. **Poison, don't fail**: Resolution exposes `ResolvedName::Error`
   (`crates/frontend/vlie-declaration-resolution/src/types.rs`) and
   `ImportTarget::Unresolved`; typing interns `TypeKind::Error`
   (`crates/frontend/vlie-type-model/src/kind.rs`, canonically
   `NotNull`) as a single interned unit placeholder so Salsa `PartialEq`
   backdating stays intact. `TypeKind::Error` is absorbing across
   subtyping, assignability, operations, casts, and calls (`REQ-8399`),
   so incomplete code never panics subtyping and one root cause emits
   one diagnostic (`REQ-3408`). Every type operation handles
   `TypeKind::Error` explicitly and every diagnostic check skips
   error-typed operands; if an unrelated failure turns a checkable
   expression into `TypeKind::Error` and masks a real diagnostic, narrow
   the error-producing site rather than disabling absorption.
2. **Per-sibling isolation**: A failure pins the failing expression,
   binding, or member to a poison value while lowering, resolution, and
   inference continue for sibling statements, arguments, members, and
   functions (`REQ-1202`).
3. **Best-effort solving and overloads**: Overload resolution retains
   the closest candidate when no candidate is fully applicable
   (`REQ-1203`). Unification (`InferenceTable::unify`) and subtyping
   (`SubtypeChecker::is_subtype`, `is_assignable`) return `bool` without
   panicking; unsolved inference variables are replaced with
   `TypeKind::Error` in `InferenceContext::fixup` so no
   `TypeKind::InferVar` escapes into `InferenceResult`.
4. **Resolve then flag**: Visibility, static-context, wrong-kind, and
   `final`/`val`-assignment errors resolve to the intended declaration
   (for example via `resolve_name_in_body_any`) and report the misuse
   (`REQ-1204`).
5. **Conservative dataflow**: The worklist solver
   (`crates/analysis/vlie-cfg-model/src/dataflow.rs`) iterates in RPO/PO
   order up to a hard cap (`MAX_ITERATIONS = 10_000`) and returns its
   best-effort snapshot if the cap is reached (`REQ-1205`). `CfgBuilder`
   retains unreachable blocks, which the solver analyzes from the
   vacuous state or the facts at a preceding Kotlin jump so findings
   after dead code still surface (`SPC-0620`), and lowers
   `Expr::Missing` as an inert `CfgOp::Expr` leaf so malformed
   sub-expressions do not corrupt sibling bindings' definite-assignment
   state.
6. **Capped and cycle-safe graph walks**: Supertype walks
   (`vlie-inference-bodies/src/supertypes.rs`), subtyping
   (`SubtypeChecker::visited`), inheritance/permits/module walks, and
   constructor-delegation checks maintain visited sets so cycles
   terminate and report once (`REQ-1206`). Mutually recursive Salsa
   queries (`inference`, `fn_inferred_return_type`,
   `source_field_constant`, `supertypes_in_view`, `view_matters`) use
   `cycle_initial` (and `cycle_fn` where needed) to converge
   deterministically without eviction panics.
7. **Root error reporting and nullability recovery**: When inference
   produces a root `TypeKind::Error` for an unresolved name, field, type
   reference, or unsolved type variable, it emits a diagnostic for that
   root (`REQ-7506`). When a nullable value is assigned to a non-null
   type in Kotlin, the violation is reported once and analysis continues
   with the non-null target type (`REQ-8400`).
8. **Fault-isolated declarations, annotations, imports, and
   ambiguities**:

- Declarations that fail override, record-constructor, sealed-clause, or
  modifier checks are entered in `ItemTree` with their best-effort
  signatures so callers resolve (`REQ-7508`).
- Annotation errors never hide the annotated declaration from resolution
  or body analysis (`REQ-7509`).
- Unresolved or invalid imports record `ImportTarget::Unresolved` plus a
  diagnostic in `FileImportMap` and never stop processing of later
  imports or bodies (`REQ-7510`). A recovered Kotlin named import with
  no path segments is skipped by the import map.
- When multiple candidates survive resolution, Vlie reports the
  ambiguity and retains a deterministic candidate (`REQ-7512`). For
  named imports, Java omits an import-site ambiguity diagnostic
  (`resolve_import_path` binds the first match silently) because
  duplicate top-level Java declarations are flagged once by
  `J05001 DuplicateClass` (`REQ-3408`) and ambiguous uses are flagged at
  use sites (`J06003`); in Kotlin, `K05002` (`SPC-1560`) flags colliding
  top-level classifiers across files of one package at their
  declarations, and `resolve_kotlin_named_import` also emits `K03007`
  once per ambiguous named import for duplicate source types
  (source-vs-classpath collisions and star-import ambiguity follow
  separate rules) and binds the first `ScopedTypeIndex` match so
  downstream resolution continues.
