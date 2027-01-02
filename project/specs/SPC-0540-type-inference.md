---
id: SPC-0540
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-2200,
    REQ-2201,
    REQ-2202,
    REQ-2203,
    REQ-2204,
    REQ-2205,
    REQ-2206,
    REQ-2207,
    REQ-2208,
    REQ-2209,
    REQ-2210,
    REQ-2211,
    REQ-2212,
    REQ-8381,
    REQ-8382,
    REQ-8384,
    REQ-6889,
    REQ-8468,
    REQ-8480,
    REQ-8556,
    REQ-9102,
    REQ-9753,
    REQ-6912,
    REQ-6939,
  ]
---

# Type inference of function bodies

## Status

| Field                     | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State                     | Partially implemented                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| Owning crates and modules | `vlie-inference-bodies` (`lib.rs`, `entry.rs`, `worklist_walk.rs`, `call_entry.rs`, `expr/eval.rs`, `expr/post.rs`, `java_argument.rs`, `detached_java.rs`); `vlie-inference-context` (`context/mod.rs`, `context/env.rs`, `context/fixup.rs`, `context/detached.rs`, `resolution_facts.rs`, `table.rs`, `state.rs`, `when_case.rs`, `pcla.rs`, `refinements/`); `vlie-inference-lowering-facts` (`lowering_facts.rs`, `type_records.rs`); `vlie-inference-dataframe-kotlin` (`lib.rs`, `schema_properties.rs`); `vlie-inference-member-attribution` (`class_ref.rs`, `member_access_and_type_resolution.rs`); `vlie-inference-operand-attribution` (`numeric_and_condition_attribution.rs`, `operator_argument_shapes.rs`, `switch_check_case_label.rs`); `vlie-hir-queries` (`inference.rs`, `inference/flow.rs`, `flow.rs`); `vlie-inference-expressions` (expression and statement attribution); `vlie-inference-flow-facts` (flow graph and facts); `vlie-inference-flow-attribution` (condition, contract, and smart-cast attribution); `vlie-inference-branch-coverage` (match exhaustiveness); `vlie-inference-expression-disambiguation` (candidate and reference matching); `vlie-inference-call-completion` (call and callback completion) |
| Child specifications      | `SPC-0550` (call inference and overloads), `SPC-0560` (Kotlin inference and smart casts), `SPC-0570` (constraint inference engine), `SPC-0580` (applicability, capture, and target typing), `SPC-0590` (constraint inference re-derivation inventory)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| Related specifications    | `SPC-0500` (type representation), `SPC-0510` (subtype checker and assignability), `SPC-0610` (HIR and lowering), `SPC-0620` (control flow and dataflow), `SPC-0650` (checked exceptions)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |

Per-function bidirectional type inference, the non-recursive heap
worklist driver, deferred lambda resolution, eleven body-level
post-passes, fixup into compact `InferenceResult` side tables, opt-in
single-pass `body_lowering_facts`, `fn_inferred_return_type` cycle-safe
implicit return inference, `type_diagnostics`, and service-layer
navigation consumption are implemented.

## Scope

This specification defines per-function body type inference in
`vlie-inference-bodies`: assigning a resolved `Type` to every expression
in a function or field-initializer body, resolving calls, paths, field
accesses, constructors, and method references to `DefId` targets, and
emitting body-level semantic diagnostics (REQ-2200, REQ-2201).

It is the parent specification for inference. Call and overload
resolution live in `SPC-0550`, Kotlin-specific inference and smart casts
in `SPC-0560`, and generic constraint solving in `SPC-0570`–`SPC-0590`.

## Boundary

- `InferenceResult` and its compact side-table types (`ExprTypeMap`,
  `SparseMap`, `SparseSet`, `InferenceExtras`) live in
  `vlie-hir-queries` (`inference.rs`), `vlie-hir-model` (`sparse.rs`);
  the `inference` dispatcher and Salsa queries `inference_acyclic`,
  `inference_cyclic`, `inference_complete`, `body_inference_with_facts`
  (behind `body_lowering_facts`), `implicit_return` (the tracked
  fixpoint query behind the untracked public wrapper
  `fn_inferred_return_type`), and `type_diagnostics` live in
  `vlie-inference-bodies`, which depends on `vlie-hir-queries` and
  `vlie-name-resolution` with no cycle.
- Inputs per function body are `BodyWithSourceMap` (HIR `Body`,
  `BodyScopes`, `BodySourceMap`) and `FileImportMap`. Declared implicit
  receivers, DSL markers, and coroutine receivers are resolved in
  `vlie-name-resolution` before inference reads them. Inference supplies
  the implicit receiver types of enclosing lambdas to extension property
  resolution.
- `vlie-cfg-queries` (definite assignment, liveness, reachability, SSA,
  flow diagnostics) sits above `vlie-inference-bodies` and does not feed
  back into inference.
- Every generic call is solved by the constraint engine in
  `crates/infer/vlie-inference-constraints/src/` through overload
  applicability and call completion (`SPC-0570`).
- Body-level Java name, receiver, value-position, `var`-initializer,
  abstract-instantiation, and return-value diagnostics stay as model
  by-products in `vlie-inference-bodies` rather than separate
  `vlie-analysis` semantic visitors because the inference walk already
  holds the scope chain, expression types, and enclosing return
  expectation, avoiding recomputing types outside the walk.
- the IDE owner crates (`navigation.rs`, hover, completion, inlay hints)
  consumes `InferenceResult`'s expression types and resolution maps
  directly.

## Behaviour

### Pipeline overview

```mermaid
flowchart TD
 Body["HIR Body + BodyScopes + FileImportMap"] --> Ctx["InferenceContext (view, table, refinements, in_progress)"]
 Ctx --> Walk["Phase 1: Non-recursive body walk (worklist_walk.rs)"]
 Walk --> Defer["Phase 2: Deferred lambdas + Java functional checks"]
 Defer --> Post["Phase 3: 11 body-level post-passes"]
 Post --> Fixup["Phase 4: Fixup (InferTy to Type, DefIds, compact packing)"]
 Fixup --> Result["Arc of InferenceResult (vlie-hir-queries)"]
```

### Salsa queries (`crates/infer/vlie-inference-bodies/src/lib.rs`)

- **`inference(db, func: FunctionLoc) -> Arc<InferenceResult>`**:
- The untracked dispatcher selects `inference_cyclic` for bodies
  declaring anonymous or local classes, Kotlin member bodies of such
  classes, and bodies supplying omitted Kotlin declaration types. Other
  bodies use `inference_acyclic` (`lru = 128`) for first-stage
  inference. Dependencies inside the first-stage graph use
  `inference_cyclic`.
- For a Kotlin body with candidate capturing writes, or a member of a
  class declared inside such a body, `inference_complete` loads
  first-stage assignment values and revalidates member inference with
  supplied lexical environments. Revalidation walks do not call the
  enclosing completing query. If the enclosing walk changes the lexical
  environment, its member values are validated again against that
  environment. The capture relation settles in resolution order. A
  repeated cyclic validation state supplies no type proof for the
  varying member writes. The cycle-safe `completed_capture_relation`
  query shares the resolved relation across completed members. A member
  keeps its own write updates in its inference context.
- A source-member body address is available only for a method or a
  constructor at the member index in the viewed class declaration.
  Properties and missing member indices have no callable body address.
- The body-inference port shares declared member and omitted property
  addresses with receiver lookup, and inferred type view adaptation with
  platform type reading. Scripted substitutes use the same address and
  view functions, with a fresh test database for each memoized script.
  Lower inference companions explicitly register the shared SAM shape
  substitute when the production descriptor provider is absent. Paired
  port contract tests verify declaration addressing, view adaptation,
  descriptor shape, and the absence of a descriptor.
- Internal reads of omitted Kotlin types and completed lexical ancestors
  use the cycle-safe entry point `completed_lexical_ancestor`. All four
  body inference queries (`inference_acyclic`, `inference_cyclic_inner`,
  `inference_complete_inner`, `body_inference_with_facts`) use
  `returns(clone)` and `unsafe(non_salsa_values)` for foreign
  `la_arena::Idx<T>` indices. Both `inference_cyclic_inner` and
  `inference_complete_inner` use
  `cycle_initial = infer_body_maybe_facts_cycle_initial` and have no LRU
  (REQ-1065). Capture-completion and member-write revalidation loops are
  capped at `MAX_CAPTURE_ITERATIONS = 32` iterations. Every inference
  walk is measured, and diagnostic check executions are counted only by
  the publishing walk.
- `infer_body_maybe_facts_cycle_initial` increments
  `counters::CYCLE_SEEDS` (`vlie_inference_bodies::cycle_initials`) and
  returns an empty `InferenceResult` so mutually recursive bodies
  converge without panicking (REQ-2210). Because `Error` types compare
  equal under structural `PartialEq`, cycle recovery terminates without
  repeated iterations (REQ-7921).
- Returns an owned `Arc<InferenceResult>`, never arena-borrowed data
  from the walk (REQ-8556).
- **`fn_inferred_return_type(db, func: FunctionLoc) -> Option<Type>`**:
- The private uncapped `implicit_return` fixpoint reads the completed
  body's result and stores the implicit type, how the body supplies it,
  and an acyclicity proof. Functions use the implicit types their bodies
  read. A property forwards the implicit type read by its value
  expression when the value is such a read. For a computed value such as
  `"p" + label`, the expression supplies its own result type. A property
  whose value's type has an unknown type nested in it, such as the
  function type of `{ label }`, depends on every implicit type its body
  reads, so `val label = { label }` has no type rather than one that
  gains a layer in each iteration. The seed
  (`implicit_return_cycle_initial`) increments `counters::CYCLE_SEEDS`
  and has neither a type nor a proof. A typed tail with proven acyclic
  callees establishes the flag. Otherwise a local visited set tracks a
  search through direct `InferenceResult::implicit_returns_read` edges,
  skipping proven acyclic branches. A path back to the starting
  function, which the views of one shared file name alike
  (`FunctionLoc::declared`), gives `None` and
  `K10001 KRecursionInImplicitTypes`. A function that only calls into a
  cycle is not itself recursive; `K10001` reports at its call instead
  (`SPC-1610`). No return memo stores the transitive closure. A read
  counts only for a chosen candidate. A property that call resolution
  reads and rejects, because its value does not take the call, adds no
  edge, so `val f = f()` beside `fun f() = 42.f()` calls the extension
  and reports nothing. While a cycle is still being solved, a property
  whose inferred type reads as an error on a path that may cycle counts
  as depending on itself, so no call means it: `val m = make()` beside
  `fun make() = this.m { 1 }` calls an extension `m`.
- A Kotlin function that writes no return type and has no expression
  body returns `Unit`, a top-level function and a member alike.
- For non-local Kotlin functions and properties with an inferred type,
  public, protected, internal, and private inline declarations expose an
  anonymous object's single declared supertype, with its type arguments
  resolved in the object's lexical header scope. An object without a
  written supertype exposes `Any`. The variance-aware approximation also
  applies inside compound result types, including covariant containers.
  Ordinary private or local declarations retain the anonymous object
  type. The expression in the body retains its own type; approximation
  applies to the inferred declaration type.
- The same fixpoint gives an implicitly typed Kotlin property the type
  of its initializer, delegate value, or getter.
  `property_type_from_body` exposes the result to the editor. A
  recursive property has no inferred type.
- Wrapped by `inferred_member_return_type`, which converts Kotlin
  inferred return types to JVM types via
  `java_view::kotlin_type_for_java` when read from a `SourceView::Jvm`
  view.
- **`body_lowering_facts(db, func: FunctionLoc) -> Arc<BodyLoweringFacts>`**:
  - Backed by the LRU-bounded non-cyclic tracked query
    `body_inference_with_facts(db, func)` (`lru = 128`), retaining the
    grounded tables `fixup_with_lowering_facts` otherwise discards
    (`invocations`, `method_type_args`, `assignment_targets`,
    `argument_targets`, `functional_targets`, `lambda_targets`,
    `reference_sites`, `intrinsic_signatures`, `lambda_receiver_scopes`,
    `captured_mutable_locals`, and validated Java/Kotlin `coercions`),
    extracted in
    `crates/infer/vlie-inference-lowering-facts/src/lowering_facts.rs`.
    Every published lowering table type, including fallback callable
    reference qualifiers, is grounded before leaving the body, and
    recorded coercions (including unchecked-argument erasures and smart
    casts) omit identity, error, and solver-state entries.
  - Never enters a Salsa cycle. Default batch checking leaves
    `collect_lowering_facts = false`, never executes
    `body_inference_with_facts`, and stores `None` for lowering facts in
    cycle-safe memos at zero collection cost.
  - When a `SourceFile` opts in via `collect_lowering_facts = true`,
    acyclic bodies share `body_inference_with_facts` between `inference`
    and `body_lowering_facts`, while bodies that may cycle (omitted
    Kotlin return types, local/anonymous classes, inner members) retain
    `Some(BodyLoweringFacts)` inside their cycle-safe
    `inference_cyclic_inner` and `inference_complete_inner` memos so
    `implicit_return`, `type_diagnostics`, `inference`, and
    `body_lowering_facts` share one pass without duplicate walks.
- **`type_diagnostics(db, file: SourceFile) -> Arc<[Diagnostic]>`**:
- Tracked with `lru = 128` and `returns(clone)`.
- Runs `implicit_return_type_diagnostics`, then
  `type_parameter_misuse_diagnostics` (`K09016`), then `inference` for
  every `file_functions` and `file_field_initializers` body, and finally
  `java_body_class_signature::java_body_class_signature_diagnostics`
  (`J06007` for Java local and anonymous class signatures). It projects
  each body's diagnostic ranges and primary positional context through
  `InferenceResult::diagnostics_at(body_base_offset(db, func))`. Related
  locations retain their own file anchors.

Bodies participating in a cycle run at least twice (seed plus recovered
pass) and cycle-dependent types collapse to `Error`. Cross-thread cycle
recovery is monitored through `vlie_inference_bodies::cycle_initials`
(`counters::CYCLE_SEEDS`, baseline 3 on `pmd` across all job counts) and
`tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs`.

### `InferenceContext` and `InferenceTable`

`InferenceContext<'db>`
(`crates/infer/vlie-inference-context/src/lib.rs`) holds per-body
mutable state created at the start of `inference_inner` and consumed by
`fixup`:

- Compilation identity: `db`, `file: FileId`, `view: ClassViewKey`,
  `func: FunctionLoc`, `bwsm: Arc<BodyWithSourceMap>`, and
  `file_import_map`. Name resolution and local lookups during the walk
  pass `resolution_facts()` (`WalkFacts`) and `resolve_local`, which
  judge JLS 6.3.2 pattern introductions on demand from selector types
  already recorded in `in_progress.expr_tys` (via
  `InferenceTable::peek_resolved`) for `func` and via `inference_cyclic`
  for enclosing creating bodies.
- Inference state: `table: InferenceTable`,
  `in_progress: InProgressResult`, `refinements: InferenceFlow`,
  `binding_types`, `return_ty`, `fn_return: ReturnExpectation`,
  `lambda_depth`, and three context stacks: `expected_stack`,
  `return_targets`, and `yield_targets`. A frame of `expected_stack` is
  an `Expected`: a type, nothing, the variable of a Kotlin result with
  no written type, the shared callback inputs of extension overloads, or
  a type inference couldn't tell (`SPC-0560`). `InferenceFlow` supplies
  the value-fact transfer policy for its `RefinementGraph`. The graph
  owns its arena of states, pending branch, loop and exception edges,
  and safe-call outcome nodes. Each state's `FlowFacts` holds persistent
  narrowing, implication and alias maps. Structural jump targets and
  evaluation points come from `vlie_hir_queries::flow::flow_skeleton`.
  Inference publishes dead normal exits, lambda invocation kinds and
  outcomes, and typed match coverage in `InferenceResult` (`SPC-0620`).
- Deferred and post-pass tracking: `deferred_lambdas`, `lambda_targets`,
  `lambda_inference_sites`, `functional_targets`,
  `serializable_functions`, `final_bindings`, `hidden_members`,
  `lone_candidate_lambdas`, `keep_target_captures`,
  `record_component_types`, plus precomputed body sets
  (`safe_call_inner`, `call_receivers`, `assigned_variables`).

Inference intentionally avoids a per-body bump or scratch arena because
`InferenceResult` outlives the body walk (REQ-8556); allocation work
attributes hot paths via `vlie_core::alloc_stats::measure_allocs` and
fixes concentrated allocation sources first.

`InferenceTable<'db>`
(`crates/infer/vlie-inference-context/src/table.rs`) is a hand-rolled
union-find table (`nodes: Vec<Node>` with union-by-rank and path
splitting, parallel `var_data: Vec<VarData>` holding `equal_to`) used
for body-local `InferTy::Var` bindings, iterative `shallow_resolve`, and
`resolve_completely`. `unify` verifies matching numeric families when
pairing numeric literals with resolved types. Overload candidate
checking runs in isolated constraint-engine `Problem` instances per
`SPC-0570`. Speculative attribution of a postponed Kotlin call also
mutates per-body state. The transaction in
`vlie-inference-call-snapshots` (`call_snapshot.rs`) snapshots the call
subtree, restores a rejected attempt, and retains accepted facts while
discarding provisional diagnostics.

`InferenceTable::unify` returns a plain `bool` and never panics rather
than returning a `UnificationResult` enum carrying remaining constraints
or failure reasons, because existing diagnostics and constraint
completion satisfy recovery needs without retaining failure-path traces.

### Phase 1: Non-recursive bidirectional body walk

Per-function tracked queries bound edit invalidation to one body, and a
single bidirectional pass avoids duplicating traversal for lambdas and
generic calls. The body walk is completely non-recursive (REQ-2202),
driven by an explicit LIFO heap worklist in
`crates/infer/vlie-inference-bodies/src/worklist_walk.rs`. Using a heap
worklist avoids native stack overflow without a depth cap that would
corrupt deeply nested valid expressions, at the cost of
continuation-passing complexity in the body worklist (where mismatched
`PushExpected`/`PopExpected` steps fail silently).

- `Step` schedules expression and statement evaluation, pushes and pops
  expected types and return and yield targets, and dispatches
  continuations through `Post(PostStep)`.
- `SaveRefinements` defers a graph continuation before a conditional
  child runs. `fork_condition` attributes both structural outcomes for a
  condition. For a chain of safe calls, `SkipSafeCallLink` folds in the
  paths that skip its next link, and `PostStep::JoinSafeCall` keeps the
  graph facts shared with every skipped path. `FinishCatch` joins a
  handler's exit and follows the common entry for the next handler.
  `ExceptionalExit` clears facts for targets that an interrupted body
  could have written.
- `run_worklist` skips `Step::Eval(id)` when `expr_tys` already has an
  entry for `id`, preventing duplicate evaluation and duplicate
  diagnostics when HIR desugaring shares a child expression (for example
  `for`-loop iterators or destructuring receivers).
- Expected types flow top-down from assignment targets, call parameter
  positions, field initializers, `return`, and `yield` (REQ-2203). A
  Java field initializer takes its target type from the source
  declaration view with classified nullability, before processor plugins
  augment the declaration (SPC-0500, SPC-0720). In Java, non-poly
  contexts (`Expr::Block` statements, casts other than lambda/method-ref
  operands, conditions, switch scrutinees, operators, `instanceof`
  operands) isolate their children with `PushExpected(None)`
  (`SPC-0580`).
- For a Kotlin function, `walk_body` resolves the declared return type
  in the body's scope. A resolved type other than `Unit` supplies the
  expected type of the expression body and of values returned to the
  function, including when the type is nullable. The walk still unifies
  the inferred values with its return inference variable. An expression
  body without a declared return type supplies the function's inferred
  return type. The tail of a block-bodied Kotlin function, including a
  local or anonymous function, inherits no expected result type. Its
  value is discarded, while explicit returns keep their callable's
  target.
- Key expression behaviors:
- **Literals**: Produce `IntLiteral`, `LongLiteral`, `FloatLiteral`, or
  `DoubleLiteral` per suffix, resolved via unification or at fixup.
- **Java operators and conditionals**: A single static Java operator
  table in `vlie_type_model::constant` (`REQ-9734`) applies JLS 5.6
  unary and binary numeric promotion and JLS 15.25 conditional typing,
  including `byte` with `char` promoting to `int`, constant narrowing
  via `vlie_resolve::constant`, a conditional of two operands of one
  wrapper class typed as that wrapper (compared by class, not by
  interned type identity, which also carries nullability), as are the
  results of a standalone switch expression, wrapper unboxing (with `==`
  treating wrappers as references when paired with references per JLS
  15.21), and HIR retention of unary `+` so `+b` promotes. Opt-in
  lowering facts retain the boolean conversion target of a written
  condition, including its parenthesized expression range. A synthetic
  condition or one with missing source delimiters has no independent
  written conversion site.
- **Java raw-type field access**: In `field_type_through_receiver`
  (`vlie-inference-member-attribution::member_access_and_type_resolution`),
  non-static instance fields reached through a raw receiver or raw
  supertype take their erased declared type (`member_of_raw_type` and
  `erasure`, JLS 4.8, `REQ-2347`), while static fields (including
  interface and annotation fields) keep their declared type.
- **Class literals**: Java `Foo.class` types as `java.lang.Class<Foo>`
  (`REQ-8468`). Kotlin `Foo::class` types as
  `kotlin.reflect.KClass<Foo>` for a bare, nested, qualified or generic
  type name, and `x::class` as `KClass<out X>` for a value of type `X`
  (`vlie-inference-member-attribution`, `class_ref.rs`). The
  `kotlin.jvm` properties `java` and `javaObjectType` on a `KClass<T>`
  type as `Class<T>`, and `javaPrimitiveType` as `Class<T>?`. No type
  argument of these is nullable or a platform type (`REQ-6889`).
- **Calls and method references**: Collect candidates, run overload
  resolution and constraint solving (`SPC-0550`, `SPC-0570`), resolve
  method references against SAM targets (REQ-8381), and apply required
  boxing/widening conversions (REQ-8384).
- **Kotlin extension candidates** (`takes_receiver` in call completion):
  A call `x.f(...)` that no member answers searches the scopes for the
  nearest `f` that takes `x`. An extension takes a receiver of its own
  receiver type. One on its own type parameter takes a receiver that
  meets each of the parameter's bounds. Source extensions, from the
  caller's file or any other file its compilation sees, and library
  extensions are filtered alike, before the argument checks read the
  candidates. A bare call `f(...)` keeps, of one scope's candidates, the
  functions without a receiver and the extensions the innermost implicit
  receiver fits (`choose_receiver` in candidate preparation). When no
  extension in scope takes `x`, the call binds one that takes `x` but
  that its visibility hides and reports `K04002`; otherwise it reports
  `K06011` when one candidate of the name takes another receiver,
  `K11003` when several do, and `K06004` when there is none or only
  default imports have one. The candidates are the extensions in the
  scopes the file declares or writes, and, counted as one however many
  there are, the values of a function type with a receiver: an implicit
  receiver's accessible property or a value in scope (`SPC-1570`). A
  property read or write that no member or extension answers reports by
  the same rule over the extension properties and functions of the name.
- **Kotlin members out of reach** (`kotlin_member_hidden`,
  `kotlin_property_hidden` in member attribution): An extension in scope
  comes before a member that the body can't access and before a private
  member reached through a subclass of the class that declares it. This
  holds for calls, property reads and property writes. A bare property
  read searches the implicit receiver tower for accessible properties,
  including Java synthetic getter properties, before recovering an
  inaccessible property. An inaccessible member on a nearer receiver
  therefore leaves the outer receivers and lexical scopes open. The
  lexical value lookup applies class-private and protected access at
  each scope level, through `resolve_matching_kotlin_variable_in_body`
  when the coarse resolver answer supplies an inaccessible value. Bare
  writes preserve the setter use site in this lookup and in the declared
  assignment-target type lookup, so an unavailable setter cannot be
  replaced by its readable property while typing the right operand. This
  covers declared extension receivers, enclosing classes and their
  inherited members, and receivers of function literals. A private
  property of an enclosing class is reached through that class, with its
  own type arguments, even inside a subclass. Local and anonymous class
  properties use their HIR member declarations for both visibility and
  value typing. Only when no accessible property is found does recovery
  read the hidden property's type and diagnose its visibility, including
  hidden lexical properties reached by the unfiltered resolver. The type
  of a hidden property can depend on the body and is read only if
  recovery selects it.
- **Kotlin calls of a value** (`vlie-inference-call-completion`,
  `function_value_dispatch.rs`): A property or local is called through
  its function type or an `invoke` operator, a member's or an
  extension's. Only a function type with a receiver is called as
  `x.f(...)`, and also as `f(x, ...)`. For an explicit receiver its own
  members come first, followed by applicable local extension functions
  and extension-function values, including captured bindings and an
  implicit lambda parameter `it` of extension-function type, in `x.it()`
  and `x?.it()`. The same applicability check admits named and implicit
  values, and rejects nullable values until recovery, which reports
  `K12006` for a null value or receiver, or the argument's own mismatch.
  Such a value applies after the receiver's members, those of its
  type-parameter bounds included. The written receiver must fit the
  function type's receiver, and its remaining parameters receive the
  written arguments. An inapplicable declared or implicit parameter
  leaves enclosing parameters eligible, including captured parameters in
  class members. Infix calls require a function declaration. Where none
  takes an infix call, recovery selects the value as a dotted call does,
  records it as the callee, gives the call its result type, and reports
  the value's own mismatch or else `K06004`. An implicit receiver's
  accessible property of a function type with a receiver that takes the
  explicit one competes at that receiver's level, after its member
  extensions and before every farther declaration (`SPC-0550`). Member
  extension properties compete at their implicit dispatch-receiver
  levels when the value has its own applicable `invoke` or function
  type. A top-level extension property precedes a same-level top-level
  extension-function value on its receiver. A value that needs an
  extension `invoke` follows applicable functions. Both explicit and
  implicit extension receivers can supply the property value. Class
  arguments from the dispatch receiver, including inherited arguments,
  substitute the property's extension receiver and result types. A
  property of an implicit receiver, an extension's too, is called at its
  type there, under the smart casts of the call site. A value whose own
  `invoke` operators don't take the arguments, or can't be accessed,
  hides no function of its name.
- **Kotlin extension properties**
  (`vlie-inference-expression-disambiguation` and candidate
  preparation): The nearest level of the implicit-receiver tower and
  then of the lexical scopes with a property that takes the receiver
  supplies it. Among the properties of one name at that level, the most
  specific extension receiver wins by the rule that selects among
  overloaded functions, and an ambiguous level takes the first one. A
  receiver of a Java platform type `T!` takes a property of `T` or of
  `T?`, and it takes an extension function, operator or callable
  reference declared on `T` the same way, whether the value comes from a
  Java method, a field, a synthetic property or a collection element. A
  nullable receiver is matched as written, so `T?` and a nullable type
  parameter take it, and then `K12004` isn't reported. When no property
  takes it, the access resolves as if it were non-null and reports
  `K12004`. The built-in Kotlin DataFrame compiler-plugin model in
  `vlie-inference-dataframe-kotlin` supplies expression-derived schema
  types when the plugin is configured for the compilation. During a
  resolved call, a schema-producing operation refines its nominal
  result's type arguments using the supported operation's typed inputs.
  Column names belong to a synthetic schema declaration (`SPC-0700`),
  and column element types are its applied type arguments. The inference
  result records column provenance as body-relative expression handles
  or originating schema members. The model reads `@Refine` and the
  interpreter name on the selected DataFrame API declaration, including
  binary annotations. `DataFrameOfPairs` and `DataFrameOf3` derive
  ordered value columns from constant string keys paired by the resolved
  Kotlin `to` with typed columns or lists. `DataFrameGroupBy` derives a
  key schema from a direct generated-column selector or constant column
  names, and retains the full source schema as its other argument. Each
  schema supports at most 65,536 columns, one per representable type
  parameter index. An unsupported constructor shape retains its declared
  result. An unknown grouping key leaves the key schema unknown. The
  receiver's parameterized supertypes carry that schema through generic
  calls and into receiver lambdas. A `ColumnsScope<S>` provides a
  generated `DataColumn<T>` property for each column of `S`, and a
  `DataRow<S>` provides its scalar `T` property. The selected property's
  member identity and instantiated type are recorded by property lookup.
  Lexical values and accessible ordinary members retain precedence;
  generated schema properties precede ordinary extensions on that
  receiver.
- **Kotlin class references** (`vlie-inference-member-attribution`,
  `class_ref.rs`): A class literal operand naming a lexical type
  parameter uses its type-namespace binding, including a reified
  parameter in `T::class`. The result carries that parameter as the
  argument of `KClass`, so reflective extensions and subsequent receiver
  lambdas retain their signature types. A nearer value binding keeps
  value-reference semantics.
- **Kotlin constructor calls** (`vlie-inference-expressions`,
  `invocation_attribution.rs`): A class's constructors are candidates
  beside the functions of its name, so `f(x)` creates the class `f` when
  no function `f` takes `x`. `Outer.Nested(x)` creates a nested class
  before it calls a function of `Outer`'s companion, and calls the
  `invoke` of a nested object after it. `outer.Inner(x)` creates an
  inner class (REQ-6912). The constructor's parameters give the
  arguments of a call, of a supertype call and of an object expression
  their expected types, except a parameter that names one of the class's
  type parameters (REQ-6939). A uniquely selected constructor of an
  ordinary call is recorded in `constructor_resolutions` by its owning
  type and member index (SPC-0550). A call of an implicit default
  constructor records a class target in `path_resolutions`.
- **Java getters and member properties by bare name** (expression
  disambiguation, receiver lookup, and extension property attribution):
  In Kotlin, member-property selection (`select_field`,
  `select_field_on_receiver`, `kotlin_property_hidden`,
  `member_property`) prefers the first accessible member across the
  receiver's member classes and supertypes and falls back to an
  inaccessible member only when no accessible member exists across any
  site. An inaccessible Java field (source or bytecode) never hides an
  accessible inherited Kotlin property (`REQ-9716`), while a declared
  Java instance field still hides an inherited Java field of its name.
  In Kotlin a bare `name` reads an accessible member property on an
  implicit receiver (including mapped Kotlin properties when name
  resolution yields only a non-value member, without widening bare
  function-call receiver lookup) or the getter `getName()` of an
  implicit receiver of a Java class, before any declaration outside that
  receiver and before an extension property on it (`REQ-9917`). Kotlin
  bare-path resolution (`path_candidates`) uses Kotlin variable lookup
  for local bindings and matching Kotlin value lookup with a use-site
  visibility predicate for other candidates. Ordinary functions,
  including local and captured functions, leave later value candidates
  and implicit receivers open. Java record component accessors, Java
  annotation element methods, and Java methods exposed as properties by
  a mapped Kotlin class count as value candidates, including the
  concrete overrides of mapped accessors (`SPC-0530`). A receiver can
  supply a synthetic property or an applicable extension property beside
  a same-named method. A function candidate remains available for
  recovery after value and classifier lookup, or package lookup for a
  dotted qualifier (`REQ-9716`). An explicit call uses the call tower.
  When an inner implicit receiver offers only an inaccessible member or
  Java getter for `name` and no accessible getter or extension answers
  on that receiver, `extension_property::before` defers the nearest
  inaccessible candidate as a fallback and continues searching outer
  receivers and lexical bindings, returning the fallback only when no
  accessible value answers anywhere in scope (`REQ-9716`). An accessible
  record or mapped-property accessor prevents recovery to an
  inaccessible member, such as a record backing field. `infer_path`
  checks member visibility on `ImplicitProperty::Declared` so a fallback
  to an inaccessible source member reports `K04002` (class-file members
  get no Kotlin access check). An assignment to the bare `name` writes
  the same property (`REQ-9971`). Kotlin instance receivers (explicit,
  implicit extension, implicit lambda, smart-cast, and
  callable-property) exclude Java `static` fields, Java and Kotlin enum
  constants, and Kotlin class-level static properties
  (`FieldScope::InstanceOnly`) before candidate selection. An object or
  companion property with a static JVM backing field remains an instance
  property. Static-only members cannot shadow a synthetic or extension
  property or an outer declaration, and an enum constant read through an
  instance value is unresolved. Class-name qualifiers select the static
  scope (`FieldScope::StaticOnly`) before considering the companion,
  even when a same-named instance property exists; a bare entry name
  resolves in its enum's own scopes, and a bare name inside a Kotlin
  subclass of a Java class falls back to an inherited static field only
  after synthetic and extension properties. Both source and binary enum
  constants have the non-null type of their enum. On compiled Kotlin
  classes with decoded `@Metadata`, `TypeDecl::members_named_in`
  excludes JVM `Field` entries for Kotlin readers, so both class-name
  lookups (`declared_value_member`) and bare inherited reads in
  subclasses reach the companion object's metadata-typed property
  (preserving value class types such as `Duration.ZERO` and
  `UInt.MAX_VALUE`, nullability, and visibility) rather than the outer
  class's erased JVM backing field (`REQ-9716`).
- **Members of classes declared in a Kotlin body**
  (`vlie-inference-receiver-lookup`): A member of an object expression
  or a local class has its class as receiver, then the receivers of the
  function literals and of the extension its declaration stands in. An
  extension declared as such a member has its own receiver first.
- **Kotlin `throw`**: The operand is expected to be a `Throwable`.
- **Lambdas**: Type immediately when expected parameter types are known;
  otherwise defer to Phase 2 (REQ-8382).
- **Branch and loop inference** uses the forward smart-cast walk in
  `SPC-0560`. It intersects facts at joins, propagates facts from a sole
  continuing branch and treats only non-null `Never` as divergence.
  Kotlin loops join facts on reachable exits, including the conditional
  break that lowering supplies and jumps through inline-transparent
  lambda arguments. Java `if (x instanceof String s)` binds `s: String`
  in the true branch without narrowing `x` (REQ-8480). Java type-test
  and record patterns record their explicit types in
  `type_ref_resolutions`, resolved in the body's scope. Record patterns
  populate `record_component_types` with the substituted component types
  for their nested patterns, projecting the matched supertype onto a raw
  generic record pattern when the supertype supplies type arguments or
  is non-generic. Parameters with no argument constraint take their
  wildcard upper bound. Java pattern applicability reads the casting
  relation and inherited selector type's argument constraints to exclude
  subtypes that cannot match, including repeated parameters with
  disjoint constraints.
- **Safe calls and elvis**: Propagate nullability and type a safe
  selector's receiver without its null (REQ-6939). Both method calls and
  field accesses use `InferenceContext::access_receiver_ty` for this
  receiver view. Suppress `K12004` on `safe_call_inner` expressions.
- **Let bindings**: On an initializer unification/assignability failure,
  emit a type-mismatch or lossy-conversion diagnostic and retain the
  declared type (REQ-2208).
- **Error recovery**: Unresolved names (REQ-2206), ambiguous overloads
  (REQ-2207), and type mismatches record `TypeKind::Error` after
  emitting a diagnostic so later operations absorb without cascading.

Kotlin call-specific postponed atoms are attributed during candidate
completion in the body walk, using the joined nested invocation system
(`SPC-0550`). Unresolved standalone lambda targets use the
deferred-lambda pass.

### Phase 2: Deferred lambdas and Java functional checks

`walk_body` drains `ctx.deferred_lambdas`, running
`infer_lambda_deferred` up to two passes per lambda (REQ-8382), then
emits `K10006 KCannotInferParameterType` and types any remaining wholly
unconstrained Kotlin deferred lambda parameter as `Error` rather than
falling back to `Object` or `Any`, avoiding spurious member and type
cascades inside the lambda body. For Java, call completion verifies the
lambda's written arity against the functional descriptor before
recording its functional and result targets, including in recovery. The
deferred pass then runs `check_java_lambda_congruence` and
`check_java_functional_exprs`.

### Phase 3: Body-level post-passes

After `walk_body` finishes and before `fixup`, `inference_inner` runs
eleven post-passes over the completed `InferenceContext`:

1. `check_exceptions`: Checked-exception flow (`J23001`, `J23003`,
   `J23005`–`J23008`, `J23010`, `UnreachableCatch`, `SPC-0650`),
   `anonymous_creation_throws` collection, and `callback_thrown` for
   constraint completion.
2. `check_unexpected_type`: Type-name-as-value misuse (`J08006`, and
   `J01105` in switch case-constant position).
3. `check_deprecated_uses`: Deprecated member and type references
   (`J30001`, `J30002`), restricted-method uses, preview-API gates,
   auxiliary/internal/profile API checks, and unreadable class-file
   reports.
4. `check_serializable_access`: Inaccessible members in serializable
   lambdas, method references, and classes (`J31015`, `J31016`).
5. `check_requires_identity`: Value-based classes where identity is
   required (`J32006`).
6. `check_lints`: Javac lint warnings (`J07007`, `J07016`, `J08012`,
   `J09010`, `J09011`–`J09021`, `J29002`–`J29006`) and always-on error
   `J07017` (`StaticInterfaceMethodThroughInstance`).
7. `check_switch_labels`: Combined Java switch-label checks (`J08001`
   for `case null` on primitives, `J22003`, `J22004`, `J22006`–`J22008`,
   `J22012`–`J22015`, `J22017`–`J22019`), including JEP 507 preview
   primitive selectors (`boolean`, `long`, `float`, `double`), canonical
   `NaN` and signed-zero duplicate detection, constant-label
   compatibility, and unconditionally-exact pattern dominance and
   unconditionality (`REQ-9753`).
8. `check_final_field_assignments`: Invalid assignments to `final`
   fields (`J21006`) and try-with-resources variables (`J21009`).
9. `check_guard_assignments`: Assignments to outer variables inside
   switch guards (`J21008`).
10. `check_dsl_scopes`: Kotlin names, operators, and member extension
    properties read through an implicit receiver that a DSL marker hides
    (`K06004`, `SPC-0560`).
11. `record_implicit_return_calls`: Records the Kotlin expressions that
    read an omitted function or property type for `K10001` (SPC-1610).
    These include calls, operators, callable references, property reads,
    and local reads that forward an implicit type. It uses completed
    resolution and records the referenced function bodies in
    `implicit_returns_read`.

Annotation-processor plugin facts (`vlie-inference-expressions`,
`processor_facts.rs`) hook into body inference for inferred locals
(`REQ-1471`), sneaky-throws clauses (`REQ-1472`), extension-method calls
(`REQ-1473`, `REQ-1499`), delegated calls (`REQ-1474`, `REQ-1495`), and
helper calls (`REQ-1494`).

### Phase 4: Fixup and compact `InferenceResult`

`InferenceContext::fixup_with_lowering_facts`
(`crates/infer/vlie-inference-context/src/lib.rs`) converts every
transient `InferTy` into a ground `Type<'db>` and packs the output into
`vlie_hir_queries::InferenceResult`:

| `InferTy`           | Resolution in `InferenceTable::resolve_completely`                                                          |
| ------------------- | ----------------------------------------------------------------------------------------------------------- |
| `Resolved(Type)`    | Kept as-is                                                                                                  |
| `Var(_)` (unsolved) | Collapses to `Error` (`REQ-2204`)                                                                           |
| `IntLiteral`        | Expected type if integral (`byte`, `short`, `int`, `long`, `char`), else `Int` (defaults to `Int` at fixup) |
| `LongLiteral`       | Always `Long`                                                                                               |
| `FloatLiteral`      | Always `Float`                                                                                              |
| `DoubleLiteral`     | Expected type if floating (`float`, `double`), else `Double` (defaults to `Double` at fixup)                |

For an untyped Kotlin integer constant in a concrete integer context,
`InferenceResult::contextual_integer_type` records the context's
compatible non-null type when it differs from the constant's standalone
type. This sparse side table lets range refactorings preserve numeric
conversions when moving a constant to an initializer. The walk's untyped
constants and the ordinary expression-type table retain their inference
semantics.

During fixup:

- `substitute_solved_infer_vars` traverses every compound type position
  and resolves each remaining `TypeKind::InferVar` to its solved binding
  or `Error` (REQ-2204, SPC-0500). The `ground` boundary check uses
  `Type::has_solver_state` to ensure no solver state reaches an
  `InferenceResult` (REQ-2401).
- Expression-level Java capture (`captured_value`) applies to recorded
  expression types.
- `J01107` (`JIllegalParenthesizedExpression`) is emitted for
  parenthesized type names.
- Resolution maps convert `(TypeId, member_index)` and `ResolvedName`
  entries into `DefId`s using `member_def_id` (REQ-2211). A bare name
  that resolves as `Member` or `Extension` and reads or writes a field
  or property is a `path_resolutions` entry naming that member of the
  class that declares it, whether the implicit receiver is a class
  around the body or an extension receiver. A resolved call of an
  ordinary function, including an extension function, is a
  `call_resolutions` entry. The result holds:
- **Inline fields on `InferenceResult`**: `expr_types: ExprTypeMap`,
  `call_resolutions: SparseMap`, `path_resolutions: SparseMap`,
  `field_resolutions: SparseMap`, `binding_types: SparseMap`,
  `diagnostics: Box<[Diagnostic]>`, in declaration-relative coordinates.
  A length-changing edit to an earlier body can backdate the shifted
  body's HIR and sites, preserving all three inference memos.
- **Boxed rare tables (`extras: Option<Box<InferenceExtras>>`)**:
  `method_type_args` (the type arguments solved for each generic call
  with the owner of the type parameters they instantiate, the callee or
  an anonymous diamond's class, and the error type where inference
  decided none; `solved_method_type_args` returns a list only for the
  callee that owns it), `call_candidates`, `method_ref_resolutions`,
  `constructor_resolutions`, `delegated_constructors`,
  `type_ref_resolutions` (including resolved Java type-test and record
  patterns and Kotlin `when` type-test patterns keyed by their `PatId`,
  and Java qualified `super` and constructor reference type qualifiers),
  `type_names`, `self_recursive_calls`, `final_bindings`,
  `record_component_types`, `anonymous_creation_throws`,
  `anonymous_supertypes`, `serializable_functions`,
  `implicit_returns_read`, `implicit_return_calls`,
  `compound_assign_operators`, `assignment_value_types` (the value types
  stored by candidate capturing writes and writes in Kotlin member
  bodies), `capture_value_types` (grounded values keyed by performing
  body and expression), `capture_in_place_closures`,
  `has_capture_candidates`, `operator_resolutions`, `update_setters`,
  `java_property_calls`, `ruled_out`, `when_coverage`,
  `java_exhaustive_switches`, `dead_normal_exits`, `lambda_invocations`,
  `lambda_outcomes`, `nonlocal_loop_jumps`, `lambda_receivers`,
  `discarded_lambda_values`, `converted_lambda_params` (the type of the
  implicit parameter `it` of each Kotlin lambda converted to a
  functional interface), `class_facts` (sorted deterministically by
  class and target key), `class_aliases` (value identities at class
  declarations), `initializer_flow` (the captured-place normal-exit
  facts, aliases and invalidations of a directly executed anonymous
  class initializer), `class_implicit_params` (the name-read result and
  ordered dotted-call candidates of `it` where the body declares each
  local or anonymous class, `SPC-0560`), `smart_casts`, `value_callees`,
  `schema_sources`, `contextual_integer_types`,
  `dispatch_receiver_types`, `captured_subjects`, and
  `null_only_elvis_operands`.
- **Typed flow facts**: `flow_match.rs` computes `when_coverage` (Kotlin
  subject coverage) and `java_exhaustive_switches` (Java switches
  requiring exhaustiveness). `dead_normal_exits` marks expressions whose
  types end their normal path. `lambda_invocations` maps in-place lambda
  expressions to their resolved invocation bounds. A present entry with
  no known bound represents unknown invocation count. `lambda_outcomes`
  records whether an attributed lambda completes normally, including a
  reachable local return. The typed stage in
  `vlie-hir-queries/src/inference/flow.rs` specializes the structural
  graph's edges through `InferenceResult::typed_successors`.
  `TypedFlow::new` takes the structural skeleton and inference result.
  Its `successors`, `value_exception`, `nonlocal_loop_jumps` and
  `skeleton` methods expose the attributed graph and its routes to the
  diagnostic materializer. `structural_edge` finds the typed counterpart
  of an edge's original kind, preserving the port identity even when
  attribution closes that edge. A literal's creation is independent of
  its invocation. A required invocation kills the bypass at its call's
  invocation point, after all arguments have evaluated. A repeated or
  unknown invocation adds the back edge to the body entry when normal
  completion is possible. A non-completing lambda kills its invocation's
  normal continuation. Escaping callable bodies do not supply flow facts
  to their creation sites. `capture_in_place_closures` records the
  classification used by capture analysis (`SPC-0610`, `SPC-0620`). The
  diagnostic `body_flow_graph` query in `vlie-cfg-queries` caches
  materialization of the completed structural and typed flow.
- **`update_setters` contract (`SparseMap<ExprId, DefId>`)**: For a
  Kotlin `++`, `--` or compound assignment that writes back to the
  property of a Java getter, `vlie-inference-candidate-mapping`
  (`setter_access.rs`) records the setter it calls, keyed by the target.
  `call_resolutions` keeps the getter the write reads first. A plain `=`
  records the setter in `call_resolutions`.
- **`java_property_calls` contract (`SparseSet<ExprId>`)**: The Kotlin
  calls of the value of a Java getter's property, `r.callback(1)`
  (`vlie-inference-call-completion`, `function_value_dispatch.rs`).
  `call_resolutions` holds the getter, so this set tells the call from a
  call of the getter itself, which an `is` getter spells alike.
- **`discarded_lambda_values` contract (`SparseSet<ExprId>`)**: the
  Kotlin lambdas whose value nothing uses, because their function type
  or the method of their functional interface returns `Unit` or `void`.
  A lambda that is the only argument, annotated or not, of a call
  resolved to construct such an interface (`Runnable { }`) is one; a
  factory function with the interface's name is an ordinary call.
  `InferenceResult::discards_lambda_value(expr)` reads it.
- **`operator_resolutions` contract (`Box<[(ExprId, DefId)]>`, sorted by
  expression)**: The functions a Kotlin expression calls by convention
  whose results are not the expression's type: `compareTo`, `inc`,
  `dec`, `set` and the function of a compound assignment, the
  `provideDelegate`, `getValue` and `setValue` of a delegated property
  at its delegate expression, and the `invoke` of a call that names a
  value (`SPC-0560`). It stays apart from `call_resolutions`, whose
  readers take the function's return type for the expression's.
  `InferenceResult::operator_resolutions_of(expr)` reads it, and
  navigation joins the two (`SPC-0290`).
- **`compound_assign_operators` contract
  (`SparseMap<ExprId, CompoundAssignOperator>`)**: For a Kotlin compound
  assignment `x op= e`, `vlie-inference-expressions`
  (`assign_operator.rs`) records, for a Kotlin built-in target type, the
  operator the language gives it: `Value` for numbers, `Char`, `String`
  and read-only collections, and `Assign` for mutable collections,
  `java.util` ones and their subtypes included, since JVM signatures
  erase the read-only and mutable split. For any other type it looks up
  the assignment operator (`plusAssign`, …) and the value operator
  (`plus`, …) among the target type's members and the extension
  functions in scope, and records `Assign` when the assignment operator
  applies to `e` and the value operator doesn't, its result isn't
  assignable to `x`, or `x` can't be reassigned; `Value` when the value
  operator alone applies and its result is assignable. An ambiguous or
  unresolved assignment, or one with an operand of an unknown type,
  records nothing (`SPC-0560`).
  `InferenceResult::compound_assign_operator(expr)` reads it, and flow
  lowers the write it implies (`SPC-0620`).
- **`type_names` contract (`SparseMap<ExprId, TypeName>`)**:
  `vlie-inference-bodies` records `TypeName::Type(TypeId)` for bare type
  paths (`infer_path`) and nested-type or package-qualified type
  segments (`infer_field_access`), and `TypeName::ClassLiteral(TypeId)`
  for class literals (`Expr::ClassLiteral`, peeling array dimensions to
  the element class). `InferenceResult::type_name(expr)` returns both
  variants so `vlie_analysis::spelling::resolutions` maps them to
  `DefKind::Type` (filtering out bare type paths already present in
  `path_resolutions`), whereas `InferenceResult::named_type(expr)`
  excludes `ClassLiteral` so completion distinguishes static type
  qualifiers from `Class<?>` values. Storing `type_names` in boxed
  `InferenceExtras` keeps empty bodies zero-cost and preserves Salsa
  backdating.

Inference records the declaration kind of a local or anonymous class
member using `local_or_anon_members` in `member_def_id`, so reads of a
Kotlin property retain `DefKind::Property` and the collector member
index.

### `this` in anonymous and local class bodies

When inferring a method or field initializer inside an anonymous or
local class, `FunctionLoc.inner_path: Option<Box<[InnerStep]>>`
identifies the enclosing inner class chain (REQ-2212).
`enclosing_class_type` derives the enclosing class `TypeId` without
querying the parent's `inference` result, preventing circular Salsa
dependencies (REQ-9102):

- **Anonymous classes (`InnerClass::Anonymous`)**: Both
  `LoweringCtx::alloc_anonymous_class`
  (`Expr::NewAnonymous::anonymous_type_id`) and `inner_class_type`
  (`this` resolution) mint `DeclOrigin::Anonymous` through the single
  shared
  `vlie_hir_queries::anonymous_class_type_id(db, declaring_fn, anon_idx)`
  helper (flattened `file`, `top_level`, `nesting`, `member_index`,
  `inner`, and `anon_index` with `FqName::empty`), guaranteeing that the
  `TypeId` of `this` equals the enclosing `new` expression's
  `anonymous_type_id`. `inner_class_type` reads neither the parent's
  `function_body` nor its `inference` result.
- **Local classes (`InnerClass::Local`)**: `inner_class_type` reads
  `function_body(declaring_fn)` (acyclic with `inference`) to construct
  the `FqName` chain via `vlie_hir_queries::local_class_type_id`.

Java inference checks receiver availability separately from type
identity (`SPC-1160`). It reads the static modifier of the immediate
body before walking outward through `FunctionLoc` parents and the named
classes of the item tree. An instance body keeps its own `this` and
`super` even when its creating body is static. A static member blocks
access to its declaring instance, while a static nested type blocks
access beyond that type. A receiver across either boundary keeps its
type for subsequent member lookup.

When overload selection finds no applicable or uniquely most specific
method or constructor, the rare `call_candidates` table retains the
owned declaration IDs of the candidates for go-to-definition (SPC-0280).
Recovery typing and its single call resolution remain available to
semantic consumers.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
