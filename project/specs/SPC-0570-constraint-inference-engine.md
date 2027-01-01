---
id: SPC-0570
artifact: spec
status: live
revised: 2026-12-30
states:
  [
    REQ-2401,
    REQ-5844,
    REQ-5845,
    REQ-5846,
    REQ-5847,
    REQ-5848,
    REQ-5849,
    REQ-5850,
    REQ-5772,
    REQ-5774,
    REQ-5778,
    REQ-5780,
    REQ-5782,
    REQ-5784,
    REQ-2402,
    REQ-2403,
    REQ-2404,
    REQ-2405,
    REQ-2406,
    REQ-2407,
    REQ-2408,
    REQ-2409,
    REQ-2410,
    REQ-2411,
    REQ-2412,
    REQ-2413,
    REQ-2414,
    REQ-2415,
    REQ-9764,
    REQ-9765,
    REQ-9766,
    REQ-6845,
    REQ-5694,
    REQ-5695,
    REQ-8544,
    REQ-9309,
  ]
---

# Constraint inference engine

## Status

| Property                 | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state     | **Implemented** (Java JLS §18 constraint engine and Kotlin policy on the shared bound-set engine)                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Owning crate and modules | `vlie-inference-bodies`: `infer/mod.rs`, `infer/bounds.rs`, `infer/constraints/mod.rs`, `infer/constraints/resolve.rs`, `infer/forks.rs`, `infer/java.rs`, `infer/kotlin.rs`, `infer/kotlin/bounds_check.rs`, `infer/kotlin/capture/mod.rs`, `infer/kotlin/capture/step.rs`, `infer/kotlin/capture/contradiction.rs`, `infer/kotlin/readiness.rs`, `infer/kotlin/direction.rs`, `infer/kotlin/glb.rs`, `infer/kotlin/literal.rs`, `infer/kotlin/completion.rs`, `infer/substitution.rs`, `walk/solve.rs`, `walk/java_call.rs`, `walk/kotlin_call/postponed.rs` |

All generic calls—source and bytecode methods, diamond constructors,
method references, overload applicability and most-specific checks, and
Kotlin postponed-atom targets—solve through this engine.

## Scope

This specification owns the constraint-based type inference engine
shared by Java (JLS §18) and Kotlin (`KotlinPolicy`): inference
variables, bounds and provenance, constraint reduction, incorporation,
variable scheduling, resolution, capture conversion, and joint solving
of nested invocations. It is a child of `SPC-0540` and parent of
`SPC-0580` (applicability, capture, and target typing) and `SPC-0590`
(re-derivation inventory and verification protocol).

Not in scope: name resolution, member lookup, the item tree, diagnostic
definitions, CFG/flow analysis, and `SubtypeChecker`'s base subtyping
relation.

## Boundary

The core engine lives in `crates/infer/vlie-inference-constraints/src/`
(`mod.rs`, `bounds.rs`, `constraints/mod.rs`, `constraints/resolve.rs`,
`forks.rs`, `java.rs`, `kotlin.rs`, `kotlin/bounds_check.rs`,
`kotlin/capture/mod.rs`, `kotlin/capture/step.rs`,
`kotlin/capture/contradiction.rs`, `kotlin/readiness.rs`,
`kotlin/direction.rs`, `kotlin/glb.rs`, `kotlin/literal.rs`,
`kotlin/completion.rs`, `substitution.rs`) and is entered from body
inference exclusively through
`crates/infer/vlie-inference-type-attribution/src/lib.rs` (with Java's
multi-round check phase orchestrated by `walk/java_call.rs`). Vlie uses
a custom bound-set engine rather than an external unification solver
(such as Chalk) because JLS §18 requires bound sets with capture
conversion and three applicability phases rather than trait or goal
unification, and a custom engine avoids pulling a large solver
dependency into the hottest analysis path.

### Consumers

| Consumer                                                                         | What it reads                                                                                         |
| -------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `walk::call` / `walk::java_call`                                                 | Invocation type, joint nested-call resolutions, and check-phase callback inputs                       |
| `walk/kotlin_call/postponed.rs` (`complete_kotlin_call`) / `generic_param_types` | Partial expected types for Kotlin postponed-atom completion                                           |
| `walk::overload`                                                                 | Applicability (`solve_for_applicability`) and most-specific subtyping (`solve_as_subtyping`)          |
| `J10002`, `J10003`, `J11001`, `J11002`, `J11003`, `J11005`, `J11006`, `J90001`   | Java inference failure, overload, argument-mismatch, and unsettled-fixpoint states                    |
| `K10003`, `K10004`, `K10005`, `K90001`                                           | Kotlin inference, builder-inference, and unsettled-fixpoint diagnostics                               |
| `flow_diagnostics`, `vlie-analysis`                                              | Final expression types in `InferenceResult`                                                           |
| Salsa (`inference(db, FunctionLoc)`)                                             | `PartialEq`-stable `InferenceResult` (`REQ-2404`); sessions never cross query boundaries (`REQ-2410`) |

### `Problem` and `Solution` contract (`walk/solve.rs`)

- **`Problem<'db>`** carries `owner` (type-parameter placeholder owner),
  `declared_bounds`, `(parameter, argument)` `pairs`, optional
  `return_target`, Kotlin PCLA `recorded` bounds, `exact` explicit type
  arguments, `mode: CompletionMode`, and `exceptions: Exceptions<'db>`
  (`throws` type parameters and callback checked exceptions). PCLA
  `recorded` entries are reduced bounds: an actual type `S` against a
  nullable Kotlin postponed occurrence `α?` contributes `S & Any` to the
  variable `α`, while a bare occurrence contributes `S`. The non-null
  projection preserves nullability within the actual type's arguments.
  Callback result and builder receiver argument collection both use
  `walk/call.rs::extract_postponed_bindings` for this reduction
  (REQ-2412). `walk/pcla.rs` stores pending body bounds in an inference
  session keyed by the postponed variable's call and parameter identity.
  A candidate allocates local aliases for those identities, translates
  relations between variables and imports connected body bounds. Joined
  invocations attribute imported bounds to their enclosing argument.
  Compound error types contribute no bounds. Selected nongeneric calls,
  including constructors and function-value invocations, reduce their
  argument and receiver constraints into the same body storage. Calls
  with explicit type arguments reduce against their substituted
  parameters. Reverse-direction reduction visits function inputs with
  reversed variance and function results with preserved variance.
  Selected delegate conventions share constraints with a resolvable
  delegate initializer carrying open body variables. A selected PCLA
  call exports direct reduced bounds before fixation, so later
  incorporation derives the consequences again with the enclosing
  constraints. Integer literal types remain unapproximated in these
  bounds. At outer completion every committed descendant call
  contributes its variables and bounds, including components independent
  of the builder. The partial solve that types a call's next lambda
  reads the same bounds. An explicit receiver's successful semi-fixation
  records a proper substitution as well as an equality bound. Expression
  reads substitute fixed variables and keep other variables open. Trial
  rollback restores the substitution map together with the pending
  constraints. Source ranges tell a descendant call from an enclosing
  one, and the selector of a safe call has the range of that safe call.
- An argument or lambda result without a proper target completes as
  `AutoPartial` when none of its own arguments or recorded bounds names
  a variable of another call. A target that is open only through the
  enclosing call's variables leaves it to that call's joint solve.
- At body publication, `complete_body_variables` reads instantiations of
  completed invocations and the informed body variables resolved by
  their candidates. Deferred no-information checks use these same
  substitutions, and deferred statement checks replay with the complete
  substitution map. Only proper resolved types reach the substitution
  applied at publication, including calls whose expected types alone
  determined their parameters.
- **Entry points**: `solve` (default `Retry::WithoutTarget`),
  `solve_joint` (joins
  `JoinedKind::{Call(Box<NestedCall>), Branches(Vec<BranchResult>), Lambda(JoinedLambda), MethodRef(JoinedReference)}`
  where `JoinedReference` is `Generic(ReferencedMethod)` or
  `Signature { params, ret }`, and `BranchResult` joins Kotlin branching
  arguments — `if`, `when`, `try`, `?:`, and block tails — against the
  enclosing parameter or its nullable form for Elvis left-hand operands,
  with `Retry::{WithoutTarget, Never}` and
  `Minimize::{Whole, ToReturn, ToCheck}`), `solve_kotlin_call` (runs
  K2's `KotlinCallMode::{Full, Partial, AutoPartial, PclaPostponedCall}`
  with joined partially completed Kotlin nested calls),
  `solve_until_first_lambda` (runs K2's
  `KotlinCompletionMode::UntilFirstLambda` for Kotlin phase-1 callback
  scheduling), `solve_for_applicability` (sets
  `capture_star_arguments = true` and `Minimize::ToReturn`),
  `solve_for_kotlin_applicability` (runs Kotlin applicability under
  `KotlinCompletionMode::Partial`), and `solve_as_subtyping` (uses
  `Rel::Subtype` and `uncaptured_wildcards = true` for JLS §18.5.4).
- **`Solution<'db>`** returns `types`, `informed`, `inconsistent`,
  `violates_declared_bound` (`J10003`/`K10005` vs. `J10002`/`K10004`,
  `REQ-2411`), `denotable`, `mismatched_argument`, `unsettled`,
  `nested`, `inputs`, `resolutions`, `influence`, `target_irreducible`,
  `target_contradicted`, `completed_partially`, `unchecked_conversion`,
  and `nested_unchecked`.

## Behaviour

### Invariants

1. **Missing facts stay missing**: a variable that an error-typed
   argument or target could have informed ("blind") stays unresolved and
   yields `Error`, absorbing cascading errors (`REQ-2415`). In Java, an
   uninformed non-blind variable resolves to `Object` (or its proper
   upper bounds' glb) via JLS §18.4 (`REQ-9764`).
2. **No `InferVar` escapes**: no inference variable survives into
   `InferenceResult`, Salsa storage, or diagnostics (`REQ-2401`).
   Structurally, Java overload selection is read-only
   (`&InferenceContext`) and only the check phase writes final
   expression types into `InferenceResult` (`REQ-5831`), while
   `InferenceContext::fixup` substitutes each surviving `InferVar`
   throughout compound types with its solved binding or `Error` and
   checks `!Type::has_solver_state` at the fixup boundary. Only
   expression-level Java captures (`CaptureSite::Expression(u32)`) reach
   `InferenceResult` (`REQ-6845`); invocation-internal captures are
   projected out before returning. A Kotlin extension receiver's capture
   (`CaptureSite::ExtensionReceiver(u32)`) uses the call's expression
   index, independent of the order in which the preview and final
   invocation collect argument constraints.
3. **Outcome-driven diagnostics**: diagnostics are emitted from
   `Solution` outcomes, never from intermediate solver states
   (`REQ-2402`).
4. **Deterministic order**: bound storage, incorporation queue
   processing, and fixation scheduling never depend on hash iteration
   order (`REQ-2403`).

### Inference variables in `Type`

```rust
TypeKind::InferVar {
 id: InferVarId,
 flavour: InferVarFlavour, // Invocation | BuilderReceiver
}
```

`InferVarId` is a crate-local opaque identifier in `vlie-type-model`,
avoiding a `vlie-type-model` to `vlie-hir-queries` dependency cycle.
`InferVarFlavour::Invocation` represents ordinary call inference
variables; `InferVarFlavour::BuilderReceiver` represents Kotlin
postponed builder variables. `InferenceResult` fixup maps each remaining
`InferVar` to its solved binding or `Error` (`REQ-2401`).

A variable's occurrence carries its own nullability, which substitution
keeps (SPC-0510).

### Constraint system (`infer/mod.rs`, `infer/bounds.rs`)

```mermaid
flowchart LR
 R["reduce (policy)"] --> Q["incorporate queue (fixpoint)"]
 Q --> S["release_stuck"]
 S --> N["next_to_fix (policy)"]
 N --> V["resolve (policy, escalating StepSet)"]
 V --> F["fix / retry_fresh + substitute"]
 F --> Q
```

- **`InferenceSession<'db>`**: Owns `vars: Vec<InferVar<'db>>`,
  `queue: Vec<(InferVarId, Bound<'db>)>`, a deduplication memo
  `seen: FxHashSet<(InferVarId, BoundKind, Type<'db>, u8)>` (keyed
  including bound attribution class so call-site bounds are never
  dropped by matching declared bounds),
  `fork_points: Vec<ForkPoint<'db>>`, `return_type: Option<Type<'db>>`,
  `postponed_outputs: FxHashSet<InferVarId>`, `stuck: Vec<Stuck<'db>>`
  (waiting callback constraints, each tagged with its invocation owner
  ID), `left_open`, `view: ClassViewKey<'db>`, per-invocation
  unchecked-conversion tracking (`current_owner`, `unchecked_owners`,
  `track_unchecked`), and failure flags (`inconsistent`, `failure`,
  `stuck_failure`, `capture_failed`, `unsettled`). In Java, nested
  invocations join the enclosing session via `solve_joint` and
  `InferenceSession::minimize` (`REQ-2409`, `SPC-0580`); in Kotlin,
  partially completed and suspended nested calls
  (`KotlinCompletionMode::Partial`) — including arguments of
  `Expr::Call`, `Expr::Index` (reads, writes, and array indexing), and
  binary convention operators (`+`, `-`, `*`, `/`, `%`, `in`, `!in`) —
  store a `NestedCall` in `ctx.nested_calls` and join the enclosing
  call's overload applicability check, postponed-atom completion, and
  `solve_kotlin_call` session (or finalize against concrete parameter
  types for non-generic calls, array `Int` indices, and selected `set`
  writes). Sessions never outlive one `inference` query run
  (`REQ-2410`).
- **Structural variable operations (`infer/substitution.rs`)**:
  `mentions`, `is_ground`, `vars_in`, `substitute`, and `replace_var`
  use iterative, DAG-memoized traversals with Salsa cancellation checks
  over all compound type children—including enclosing types, both
  captured and flexible bounds, and `warning_enhancement` payloads
  (`SPC-0500`)—preserving occurrence nullability in Java and Kotlin
  (`SPC-0510`) and following chained variable instantiations.
- **`InferVar<'db>` and `Bound<'db>`**:
- `Bound<'db>` holds
  `{ kind: BoundKind, ty: Type<'db>, source: BoundSource }` with
  `BoundKind::{Lower, Upper, Equal}` and
  `BoundSource::{DeclaredBound, Argument(u16), ExpectedType, Receiver, Explicit, Incorporated, IncorporatedFromDeclaredBound, BuilderBody(u32)}`
  (`REQ-2405`). `DeclaredBound` holds initial declared upper bounds and
  pure declared-bound transitivity; `IncorporatedFromDeclaredBound`
  records bounds derived by crossing a concrete non-variable or compound
  declared bound with call-site information, or by rewriting a compound
  declared bound when an informed variable fixes, keeping declared-bound
  attribution for `J10003`/`K10005` while informing the variable and
  remaining distinct from direct call-site bounds in K2 fixation
  readiness. `BoundSource::Incorporated` tracks call-level
  incorporation, including variable-to-variable declared bounds
  (`U extends T`, `U : T`, `U : T?`) crossed with call-site information
  or rewritten when an informed variable fixes, plus `Argument(u16)` on
  `stuck_failure`.
- `throws: bool`, `reified: bool`, `only_input_types: bool`, and
  `capture: Option<CaptureOf<'db>>` are stored directly on
  `InferVar<'db>`. A call marks `throws` on each type parameter of the
  invoked method its `throws` clause names (JLS 18.1.3), `reified` on
  reified Kotlin type parameters, and `only_input_types` on Kotlin type
  parameters annotated with `@kotlin.internal.OnlyInputTypes` (resolved
  through source imports/aliases or bytecode metadata), which rejects
  widening past all proper input types (`K10004`) while accepting
  individual components of a smart-cast intersection input. Projected
  Kotlin arguments and extension receivers undergo capture conversion
  (`walk/resolve.rs::capture_kotlin_type`, preserving Kotlin
  non-nullability on captures and substituting sibling captures
  simultaneously) before entering `Rel::Compatible` constraints.
  `KotlinPolicy::approximate` approximates integer literal types
  (`infer/kotlin/literal.rs`) and directionally approximates top-level
  or nested captured types (`infer/kotlin/capture.rs`): equality
  solutions remain captured while inside the call session so invariant
  return containers preserve the captured projection, lower-bound
  solutions approximate covariantly, and upper-bound solutions
  approximate contravariantly, except where a dependent declared capture
  upper bound is the proper result witness of a non-contravariant call;
  its supertype approximation must pass the same bound checks. At call
  exit, `approximate_exit_captures` approximates any surviving captures
  in return types, stored type arguments, and substituted parameters so
  transient captures never cross the fixup boundary. Star-projection
  upper-bound instantiation
  (`infer/constraints/mod.rs::instantiate_star_bound`) preserves sibling
  star, `out`, and `in` projections with variance composition and
  function polarity. A Java diamond also marks each class type parameter
  that a member of the class throws when the class reaches the
  compilation as a class file (`class_file_thrown_params`): from an
  archive, the JDK or the output of another compilation. javac's class
  reader marks a thrown class variable where its source reader doesn't.
  A class the compilation compiles, or finds on its own source path when
  no compilation it depends on compiles it, is read from source and gets
  no mark (`vlie_def::reads_from_source`), so the same diamond can infer
  `Exception` for the source class and `RuntimeException` for its
  compiled copy (REQ-5888).
- Unsatisfiability sets `sess.inconsistent = true` and records the first
  failing `Constraint` in `sess.failure`.
- When a `Stuck` atom (a joined inexact method reference or implicitly
  typed lambda) is released after its input variables resolve, a
  constraint that itself reduces to false in an otherwise consistent
  session records its source in `InferenceSession::stuck_failure`.
  `BoundSource::Argument(k)` maps to `Solution::mismatched_argument`
  (`REQ-5825`), so `walk/java_call.rs` emits `J11003`
  (`ArgumentTypeMismatch`) and types the invocation `Error`. A
  contradiction found during incorporation of successfully reduced
  bounds is an inference failure (`J10002` or `J10003`), including when
  two callback result types impose conflicting equality bounds.
- **`incorporate`**: Runs complete incorporation to an order-independent
  fixpoint over one LIFO queue for both `JavaPolicy` and `KotlinPolicy`,
  draining `(InferVarId, Bound<'db>)` items up to `MAX_STEPS = 100_000`
  (`REQ-2406`), memoized via `seen`. For each bound it drops self-bounds
  (`α REL α`), checks `policy.upper_bounds_compatible`, applies JLS
  §18.3.2 capture implications (`bounds::capture_implied`), crosses
  complementary bound pairs via `bounds::implied_constraint` (plus
  `policy.upper_bounds_imply` for upper/upper pairs), propagates
  inter-variable bounds to both sides (`keep_on_both_sides`, excluding
  capture variables because JLS §18.3.2 relates captures to proper types
  rather than variables), substitutes proper equalities
  (`substitute_equalities`, substituting all currently known proper
  equalities mentioned by a bound simultaneously in one pass so
  high-arity compound bounds rewrite in linear rather than exponential
  steps, and adding rewritten bounds rather than replacing them while
  the variable is unfixed), and attributes conflicts through
  variable-to-variable declared bounds (`U extends T`, `U : T`, and
  nullable `U : T?`) to the call (`J10002` / `K10004`, `REQ-5849`). In
  Kotlin, `reduce_nullable_variable` propagates `Nothing?` as a lower
  bound onto any variable constrained above `α?` and reduces `α?` below
  a capture with a contravariant lower bound against that lower bound.
  Equality between `α?` and an open `β` retains both subtype constraints
  on `β`; the reverse is `β <: α?`. When `β` becomes a known type, that
  equality contributes the non-null part to `α`. This preserves `α`'s
  non-null declared bounds even though `β` can hold null.
  `InferenceSession::fix` propagates `nullable_var_lowers` when a
  variable fixes, `reduce_type_argument` projects covariant
  star-projected positions to `star_projection_upper_bound`
  (instantiating sibling type parameters from the enclosing argument
  list and intersecting multiple upper bounds with a cycle guard), raw
  Java types match all-star parameterizations in Kotlin invariant
  positions, `reduce_type_variable` recognizes JVM mapped-type
  equivalence, and `walk/resolve.rs::type_args_as_solved` runs a second
  pass for mutually dependent star-projected class parameters.
  Non-equality subtype constraints emitted by incorporation
  (`capture_implied`, `implied_constraint`, and `substitute_equalities`
  for upper/lower bounds) use `Rel::SubtypeUnchecked` so Java
  incorporation matches javac's `IS_SUBTYPE` (`isSubtypeUnchecked`)
  while strict JLS §18.2.3 subtyping (`Rel::Subtype`) stays free of
  unchecked conversion; `KotlinPolicy` treats `Rel::SubtypeUnchecked`
  identically to `Rel::Subtype`. Where javac's incorporation is lazier
  than the JLS letter, Vlie follows javac, so any contradiction on a
  javac-accepted program is an engine defect traced to the producing
  action. If `MAX_STEPS` is exceeded, the solver clears the queue and
  returns no contradiction with all variables unresolved
  (`Solution::unsettled`), and both Java (`J90001` / `JInternalError`)
  and Kotlin (`K90001` / `KInternalError`) calls emit their internal
  error once per unsettled invocation (for both inferred and
  explicit-type-argument calls) via `report_unsettled_inference`.
- **`fix`**: In `InferenceSession::fix`, rewritten bounds replace stale
  bounds and check whether `v.bounds` already holds the rewritten
  `(kind, ty)` within the same attribution class (`DeclaredBound`,
  `IncorporatedFromDeclaredBound`, or call-site bounds) rather than
  skipping on `self.seen`, so a bound rewritten across multiple
  fixations is never dropped and a direct `Incorporated` rewrite is
  never discarded by an existing `IncorporatedFromDeclaredBound` or
  `DeclaredBound` of the same kind and type. When fixing an informed
  variable (one holding a non-error instantiation and at least one
  non-declared bound), rewriting another variable's `DeclaredBound`
  upgrades its source to `BoundSource::Incorporated` (for bare or
  nullable variable-to-variable bounds) or
  `BoundSource::IncorporatedFromDeclaredBound` (for compound declared
  bounds), whereas fixing an uninformed variable keeps `DeclaredBound`
  so pure declared-bound chains stay uninformed. Kotlin's policy also
  incorporates a proper fixation as an equality before recording the
  instantiation when the variable's own bounds name another open
  variable, as K2's `NewConstraintSystemImpl.fixVariable` does. For
  example, fixing `T` to `Box<String>` reduces the existing lower bound
  `Box<U> <: T` to information about `U`. The equality preserves the
  fixation's bound provenance, and ordinary incorporation reduces the
  resulting constraints.
- **`solve` and `CompletionMode`**:
  `CompletionMode::{Full, Applicability, Kotlin(KotlinCompletionMode)}`
  is passed per `solve` invocation rather than living on
  `InferencePolicy`, because Java uses `Full` (JLS §18.5.2) and
  `Applicability` (JLS §18.5.1), while Kotlin uses K2's four
  `KotlinCompletionMode` shapes (`Full`, `Partial`, `UntilFirstLambda`,
  and `PclaPostponedCall`) over the same constraint engine. `solve`
  incorporates, resolves pending `ForkPoint`s (or probes their
  satisfiability without committing under `Kotlin(Partial)`), releases
  ready `Stuck` atoms, asks `policy.next_to_fix` for `(id, steps)`, and
  resolves `id` by escalating `StepSet` (`Eq` -> `EqLower` -> `All`).
  When `next_to_fix` returns `None` while `stuck` atoms remain (such as
  an input cycle or open `Applicability` inputs),
  `release_stuck(all = true)` reduces all remaining stuck atoms against
  what is known and continues solving. Java `Applicability` stops before
  `StepSet::All` (leaving upper-bound-only variables in `left_open`),
  non-full Kotlin modes leave unconstrained or deferred variables open,
  and full modes (`Full`, `Kotlin(Full)`) escalate through `All` and
  fall back to `policy.on_unresolved(db)` (`Type::new_error`).
- **Postponed atoms**: In Java, `Stuck { inputs, outputs, constraints }`
  (`add_stuck`/`release_stuck`) models JLS §18.5.2.2 callback
  dependencies, while `walk/java_call.rs` drives multi-round attribution
  using `Solution::influence` (`InferenceSession::reach`). In Kotlin,
  `KotlinCandidate` owns the remaining lambda and callable-reference
  atoms. The walk joins unresolved nested invocation problems and
  partially solves the bound set again after attributing each ready
  atom. The completed solution supplies the enclosing and nested call
  instantiations.
- A deferred lambda result can itself be a generic invocation or diamond
  creation. The check phase retains variables named by its pending
  constraints until the input types are known. For an equality
  `B = List<A>`, the callback producing `B` can determine `A` by
  decomposition. Attribution follows this dependency in both directions
  before it fixes inputs from default bounds.
- **Type-argument containment (`reduce_type_argument` in
  `infer/constraints/mod.rs`, `REQ-9309`)**: Two parameterizations of
  one class, or of the two classes of a JVM mapped-type pair
  (`vlie_def::same_mapped_type`), reduce argument-wise by JLS §18.2.3
  containment, with the class and index of each type parameter. When
  `ReductionOptions::declaration_site_variance` is enabled
  (`KotlinPolicy`) and `Rel::Subtype` holds, a bare argument first takes
  its parameter's declaration-site variance from
  `vlie_hir_queries::class_type_params` through
  `promote_by_declared_variance`, the promotion the subtype checker's
  nominal comparison applies (`SPC-0510`): for `class Producer<out T>`,
  `Producer<Cat> <: Producer<α>` records `Cat <: α`, so `Producer<Cat>`
  and `Producer<Dog>` for one `Producer<α>` resolve `α` to their least
  upper bound `Animal`; for `class Consumer<in T>`,
  `Consumer<Animal> <: Consumer<α>` records `α <: Animal`. A use-site
  projection or star projection is kept as written:
  `Producer<out Cat> <: Producer<α>` also records `Cat <: α`, and
  `Producer<*> <: Producer<α>` records nothing. Under `Rel::Equal`, and
  at a `Variance::Invariant` parameter, a bare pair reduces to
  `Rel::Equal`. A Kotlin class declared in source or read from bytecode
  carries the variance its declaration or `@kotlin.Metadata` records.
  For a mapped pair the variance is that of `variance_owner`'s class,
  the one the subtype checker reads: the supertype's class, or the
  subtype's when the supertype is the JVM class of the pair. So
  `MutableList<Dog> <: List<α>` and `java.util.List<Dog> <: List<α>`
  record `Dog <: α` under `kotlin.collections.List<out E>`, a Kotlin
  `List<α> <: java.util.List<Cat>` keeps `List`'s `out E`, and
  `List<Cat> <: MutableList<α>` is an equality. When
  `declaration_site_variance` is disabled (`JavaPolicy`), a bare pair is
  an equality whatever the class declares: Java has no declaration-site
  variance, and javac reads a Kotlin `Producer<out T>` or the standard
  library's `Pair<out A, out B>` as invariant, so a Java call over them
  infers and reports `J10002` as javac does.
- Java ground constraints check subtyping, equality, or assignment
  compatibility with the type parameters of both operands held rigid and
  distinct, including parameters nested inside invariant arguments: two
  type variables are one type only when they have the same owner and
  index. Thus neither `Cursor<X>` and `Cursor<Cursor<X>>` nor
  `Cursor<X>` and `Cursor<Y>` can both solve one inference variable.
  When `ReductionOptions::strict_wildcard_containment` is enabled
  (`JavaPolicy`), type-argument equality also distinguishes invariant
  arguments from wildcard arguments; `?` equals `? extends Object`.
  Applicability rejects an uncaptured ground wildcard (such as a type
  variable's declared bound) in an invariant argument position (JLS
  18.2.3–4), while improper covariant wildcards (`? extends α`) left
  uncaptured by `capture_propagated_return` reduce via
  `(Covariant(s), Invariant(t))`.
- `InferenceSession::mentions` and therefore groundness, dependency
  scheduling, and context minimization include inference variables in
  the enclosing type of a member class.

### `InferencePolicy` and language policies

Scheduling is a first-class language policy (`REQ-2408`) because javac
and Kotlin K2 run the same underlying constraint machine with different
fixing orders that encode accumulated compatibility behavior not
derivable from specification prose alone: javac's
`EQ -> EQ_LOWER -> ALL` order preserves compatibility with pre-Java-8
inference, and K2 prefers `LOWER` over `UPPER` per `KT-41934`. Each
policy reproduces its compiler's observable ordering without copying
compiler code or internal structure, accepting the cost of maintaining
separate schedulers. Likewise, `InferencePolicy::resolve` returns
`Resolution::Failed` (`REQ-2407`) rather than silently defaulting to a
fallback type so javac's `NoUniqueMinimalInstanceExists` and
`NoUniqueMaximalInstanceExists` states stay distinct from `NoBound` and
drive `J10002` and JLS §18.4 second-method retry (`retry_fresh`). This
shared policy boundary holds while both languages can express their
readiness ordering without distorting the shared engine for the other.

`InferencePolicy<'db>` (`infer/mod.rs`) defines five required hooks and
seven defaulted hooks:

| Hook                                       | Required / Default | Role                                                                                                                                                                          |
| ------------------------------------------ | ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `initial_bounds(db, var, declared)`        | Required           | Builds initial `BoundSource::DeclaredBound` upper bounds (filtering `java.lang.Object` for Java; `kotlin.Any?`, `kotlin.Any!`, `Object` for Kotlin)                           |
| `reduce(db, sess, c, out) -> bool`         | Required           | Decomposes `Constraint` (`Subtype`, `SubtypeUnchecked`, `Equal`, `Compatible`) into `Reduced { bounds, forks }`; returns `false` on contradiction                             |
| `reduce_with(db, sess, c, out, unchecked)` | Default (`reduce`) | Like `reduce`, additionally setting `*unchecked = true` when a Java unchecked conversion to a non-reifiable target is required                                                |
| `next_to_fix(db, sess)`                    | Required           | Chooses the next open variable and initial `StepSet` (`REQ-2408`)                                                                                                             |
| `resolve(db, sess, var, steps)`            | Required           | Returns `Resolution::{Solved(Type), NoBound, Failed}` (`REQ-2407`)                                                                                                            |
| `approximate(db, sess, var, t)`            | Required           | Post-resolution type approximation (identity in `JavaPolicy`; in-solver integer-literal-type, then directional captured-type, approximation in `KotlinPolicy`)                |
| `upper_bounds_compatible`                  | Default (`true`)   | Java `CheckUpperBounds` class-hierarchy compatibility check                                                                                                                   |
| `upper_bounds_imply`                       | Default (empty)    | Java JLS §18.3.1 upper-upper type-argument equality derivation (`REQ-5772`)                                                                                                   |
| `on_unresolved`                            | Default (`Error`)  | Fallback type when `Full` completion finds no bound or fails                                                                                                                  |
| `fresh_type_variable`                      | Default (`None`)   | Java JLS §18.4 second-method retry (`instantiateAsUninferredVars`, `REQ-5848`)                                                                                                |
| `fresh_cycle_instantiations`               | Default (`None`)   | Simultaneous Java JLS §18.4 fresh-variable projections for upper-bound-only mutually recursive variable cycles before cross-substitution                                      |
| `check_solved_bounds(db, sess)`            | Default (no-op)    | Post-solve per-parameter declared-bound verification on full completion (`KotlinPolicy` records each distinct violating variable at most once in `declared_bound_violations`) |

Both policies reduce two function types with the same number of inputs
part by part (`constraints::reduce_structural`), while function types of
different arity or mismatched `suspend` modifiers contradict each other.
A Kotlin extension function type's receiver is its first input, so
`A.(B) -> C` and `(A, B) -> C` bound each other's variables. Each
relation preserves its own strength on both inputs and results: under
`Rel::Compatible` (JLS §18.2.1/§18.2.2 lambda and method-reference
compatibility), inputs relate contravariantly and results covariantly by
`Rel::Compatible` (permitting boxing and raw unchecked conversion);
under strict `Rel::Subtype`, inputs and results relate strictly by
`Rel::Subtype`; under `Rel::SubtypeUnchecked` they relate by
`Rel::SubtypeUnchecked`; and under `Rel::Equal` every part is equal. A
`Unit` or `void` result on the supertype side asks nothing of the other
result outside `Rel::Equal`. Array types and rigid type parameters never
equal a function type, no function type is a subtype of a rigid type
parameter or array, and a declared type parameter on the left of a
subtype constraint against a function type reduces through its upper
bounds. In `KotlinPolicy::reduce_core`, a non-ground constraint relating
a `TypeKind::Function` to a nominal class or interface
(`TypeKind::Applied`), or a declared type parameter
(`TypeKind::TypeParam`) on the left against a `TypeKind::Function` on
the right, lowers the function side to its nominal function class
(`kotlin.FunctionN` or `kotlin.coroutines.SuspendFunctionN` via
`subtype_checker::function_class`) before bound reduction or nominal
structural reduction, and `declared_bounds::declared_bound_types` reads
Kotlin function-type bounds as their function class with arguments, so
classes implementing `FunctionN` and type parameters bounded by classes
or function types (directly, chained, or multi-bounded) project their
function supertype arguments while unrelated classes and Java SAM
interfaces contradict. Kotlin converts a plain function value, or a
class or bounded type parameter implementing a plain `kotlin.FunctionN`,
passed as an argument to a `suspend` parameter before it is constrained
(`suspend_converted` in `walk/solve.rs`), which leaves function types
nested in either side unchanged.

- **Neutral constraint modules (`infer/constraints/mod.rs`,
  `infer/constraints/resolve.rs`)**: Own the language-neutral bound
  algebra shared by both policies, with no imports from `infer/java.rs`
  or `infer/kotlin.rs`: variable-bound recording (`reduce_var_bound`),
  structural constraint decomposition (`reduce_structural`,
  parameterized by
  `ReductionOptions { declaration_site_variance, strict_wildcard_containment, skip_nested_functional_return }`),
  type-argument containment (`reduce_type_argument`), declared
  type-variable reduction (`reduce_type_variable`), which uses the
  parameterized declared bounds of rigid source and binary variables
  when reducing a subtype constraint (JLS 18.2.3). This preserves the
  recursive bounds of a candidate's own variables during JLS 18.5.4
  most-specific checking. The neutral modules also own (in
  `constraints/resolve.rs`) proper-bound selection
  (`preferring_proper`), lower-bound least upper bound
  (`resolve_lower_lub` with rigid type-variable owners via
  `collect_type_variable_owners`), capture instantiation
  (`captured_type`), and raw/unreadable-bound helpers (`raw`,
  `has_unreadable_bounds`).
- **`JavaPolicy` (`infer/java.rs`)**:
- **Scheduling**: Tarjan SCCs over `BOUND` (variable mentions in bounds
  and capture bounds) and `STUCK` (callback input -> output) edges,
  selecting ready components with bounds first and ranking within a
  component by proper `equal` > `lower` > `upper` > none.
- **Reduction (`JavaPolicy::reduce_with` +
  `constraints::reduce_structural`)**: Nullness is preserved when types
  enter Java inference (so hover and nullness checks observe annotated
  types at every depth); Java reduction (`reduce_ground`),
  `upper_bounds_compatible`, and Java conversion and subtyping strip
  nullness at comparison time via `Type::with_nullability_stripped`
  (`crates/frontend/vlie-type-model/src/kind/nullability.rs`,
  `REQ-5850`). `with_nullability_stripped` resets nullness to
  `Nullability::Unknown`—never `NotNull`, which would manufacture false
  mismatches such as `String(Unknown)[] <: String(NotNull)[]` on exact
  method references—recursively at every depth (top level, `Applied`
  arguments and `outer`, `Array` elements, `Function`
  receiver/params/return, `Captured` upper/lower bounds, and
  `Intersection` components), while preserving canonical nullabilities
  (primitives, `Unit`, `Error`) and `TypeKind::Never` (so Java `null`
  never converts to a primitive). This boundary holds because javac
  excludes type-use nullness annotations from Java subtyping. Reduction
  drops non-ground `null` lower bounds, rewrites `Compatible` via
  boxing/unboxing (JLS §18.2.2 bullets 2–3), and models JLS §18.2.2
  bullets 4–5 raw-type unchecked conversion (`raw_unchecked_conversion`
  / `reaches_through_raw_type`, implemented iteratively with an explicit
  worklist, visited set, and Salsa cancellation checks over raw class
  types, classes with raw supertype clauses,
  type-variable/capture/intersection bounds reaching a generic
  declaration only raw with no parameterized supertype, and arrays
  `G<T1..Tn>[]k`) under `Rel::Compatible` and `Rel::SubtypeUnchecked` by
  returning `true` with no bounds and setting `unchecked = true` when
  the target is non-reifiable (`!T.is_reifiable(db)`), while rejecting
  raw-to-parameterized under strict `Rel::Subtype` (JLS §18.2.3,
  including type-argument containment and §18.5.4 most-specific checks)
  and `Rel::Equal` (JLS §18.2.4). Parameterized-to-raw
  (`G<T1..Tn> <: G`) holds under `Rel::Subtype` and reduces to `false`
  under `Rel::Equal`. Ground constraints (`reduce_ground`) use
  `SubtypeChecker::strict()` for `Rel::Subtype` and `Rel::Equal`, and
  check strict subtyping or assignability before falling back to
  `raw_unchecked_conversion` for `Rel::SubtypeUnchecked` and
  `Rel::Compatible`; matching-arity `(Function, Function)` constraints
  decompose structurally even when ground only under `Rel::Compatible`
  and `Rel::SubtypeUnchecked` so callback returns track unchecked
  conversion while `Rel::Subtype` and `Rel::Equal` stay strict. In
  `walk/solve.rs`, `join_call` drains bounds already queued by the
  enclosing invocation under the enclosing owner before switching
  `InferenceSession::current_owner` to the nested call's owner ID, then
  incorporates the nested call's own constraints under its owner ID so
  unchecked conversions in the enclosing call never leak onto a nested
  call (`second(raw, id("x"))`, `two(raw, id("x"))`) and unchecked
  conversions discovered in a nested call's B2 constraints before
  propagation are reported in `Solution::nested_unchecked`. When
  `Solution::nested_unchecked` is non-empty, `walk/java_call.rs` marks
  each such nested call unchecked, completes it on its own in `Full`
  mode without a target (passing its instantiated return type through
  `walk/call.rs::erased_invocation_type` so
  `<T> T pick(Function<String, List<T>>, T)` given `(x -> raw, "a")`
  keeps its instantiated `String` result), replaces its joined context
  with that erased result, and re-solves the enclosing invocation. A
  nested invocation whose B2 constraints stay clean propagates its
  inference context into the enclosing invocation
  (`ctx.propagated_invocations`) and is not marked unchecked by a stuck
  callback released later during `solve()`; in
  `InferenceSession::release_stuck`, `atom.owner` is scoped to reducing
  the atom's own constraints while incorporation runs under the
  enclosing owner so unchecked bounds arising from the enclosing call's
  declared bounds or target (`bounded(lateT(x -> raw))`,
  `id(lateBounded(x -> raw))`) are attributed to the enclosing
  invocation. Before deciding whether to incorporate `return_target`,
  Java incorporates B2 argument and declared-bound constraints
  (including ground-input callbacks whose `inputs` are empty): when
  `sess.unchecked_conversion()` (owner `0`) is already set,
  `return_target` is omitted (JLS §18.5.2.1); otherwise
  `track_unchecked` is cleared while incorporating `return_target` (so
  target-only unchecked conversion belongs to the enclosing assignment)
  and re-enabled while releasing `Stuck` argument atoms. When
  `Solution::unchecked_conversion` holds for a non-propagated
  invocation, `walk/java_call.rs` marks the invocation unchecked
  (`J09017`, JLS §15.12.2.6), completes any `Applicability`-mode nested
  invocation in `Full` mode, and erases its instantiated return type.
  Reduction also drops standalone `Function` arguments against bare type
  parameters (`REQ-5778`, `REQ-5780`) and delegates structural
  decomposition to `constraints::reduce_structural` with
  `declaration_site_variance: false` and
  `skip_nested_functional_return: true`, reducing `S <: I1 & .. & In`
  per component (`REQ-5774`), `I1 & .. & In <: G<..>` through the first
  component reaching `G` (`REQ-5782`), and typed lambdas against
  functional-interface parameters (`REQ-2413`).
- **Resolution (`resolve_java` + `JavaPolicy::resolve`)**: Uses
  `constraints::preferring_proper`, `constraints::resolve_lower_lub`,
  and `constraints::captured_type`. An equality bound naming another
  open variable (`α = β`) waits when the variable has a proper
  non-`Never` lower bound, so `LOWER` resolves the variable first
  instead of fixing it to the open variable (matching javac's `EQ` step
  admitting proper equalities alone). Resolution escalates `EQ` ->
  `EQ_LOWER` (`SubtypeChecker::jls_lub` over the whole lower-bound set,
  order-independent, `REQ-5846`, `REQ-5847`) -> `ALL` (`THROWS` to
  `RuntimeException` only when `RuntimeException` is a subtype of every
  proper upper bound, otherwise falling through to `java_glb`;
  `java_glb` over proper upper bounds; `CAPTURED` to
  `TypeKind::Captured`; or `Object` when unbounded, `REQ-9764`,
  `REQ-9765`). A non-capture variable bounded from above alone whose
  upper bounds name itself or a mutually dependent variable group
  (`T extends Comparable<T>`, `<A extends List<B>, B extends List<A>>`)
  resolves directly through `fresh_type_variable` / `project_fresh`
  (`REQ-5828`) to its 1-level JLS §4.10.5 upward projection (`? extends`
  its upper bound with group variables replaced by `?`, and `?` deeper),
  because invocation-local fresh type variables do not outlive the
  invocation. When an entire mutually-dependent cycle group has only
  upper bounds (`fresh_cycle_instantiations`), `try_fix_cycle_group`
  fixes the group's fresh projections simultaneously on a cloned trial
  session, validates every non-cyclic bound of each group member against
  its instantiation, rewrites and incorporates bounds on remaining open
  variables with matching `BoundSource` attribution, and commits only if
  the trial stays consistent and settled (rolling back to standard
  single-variable resolution otherwise). When a variable is fixed to its
  `fresh_type_variable` projection (during resolution or when re-pinning
  check-phase `exact` inputs after incorporating declared bounds),
  `InferenceSession::fix` skips re-checking that variable's own
  self-referential upper bounds so the upward projection does not
  falsely contradict its recursive bound. Cross-owner declared
  type-parameter bounds (such as a method parameter `<S extends T>`
  bounded by an enclosing class parameter) are followed iteratively with
  a cycle guard during `reduce_type_variable`. Resolution rejects
  primitive and error instantiations (`Resolution::Failed`), applies JLS
  §18.4's second-method retry (`fix_or_retry_fresh` / `retry_fresh`,
  `REQ-5848`) to any failed variable set on a clone of the bound set
  taken before proper-bound fixation so that if the retry also
  contradicts or fails to settle the original contradiction is preserved
  for diagnostic reporting, and outputs platform nullability.
- **Eager resolution, lambdas, and diamonds**: `needs_eager_resolution`
  implements JLS §18.5.2.1's eager resolution cases (primitive target
  with wrapper bound, wildcard-parameterized bound, conflicting generic
  lower bounds, raw bound against parameterized target, `REQ-5845`). A
  bound is raw against the target when `raw_unchecked_conversion` holds,
  which includes a raw class whose own clause parameterizes the target's
  class, because its supertypes are erased (JLS §4.8). A bound holding a
  `CaptureSite::MethodReference` capture is wildcard-parameterized. A
  nested generic invocation whose return variable meets
  `needs_eager_resolution` resolves eagerly and is not joined into the
  enclosing inference context (`resolves_eagerly` in
  `walk/java_call.rs`); for an invocation's own target or lambda result,
  `eager_return` solves on a copy of the session, fixes the return
  variable, and checks its capture against the target. Under JLS §18.5.3
  (`REQ-5844`), an explicitly typed lambda against a
  wildcard-parameterized functional interface is incompatible when no
  parameterization exists or the inferred parameterization is not a
  subtype of the target, whereas an implicitly typed lambda stays on JLS
  §9.9 non-wildcard parameterization (using a wildcard's own bound where
  §9.9 gives none). `walk::call::solve_diamond` models a diamond
  creation as a JLS §15.9.3 generic constructor invocation and delegates
  directly to `walk::java_call::infer_generic_invocation`, so multiple
  lambda arguments resolve in the same multi-round input/output
  dependency order as generic method calls (`REQ-8544`).
- **Target contradiction retry**: For non-invocation contexts
  (`Retry::WithoutTarget`), if solving with `return_target` is
  inconsistent, `solve_joint` retries without the target so assignment
  mismatches report once (`J08001` or `target_contradicted`) without
  hiding argument-level contradictions (`REQ-2415`).
- **Informed tracking**: A variable whose declared bound names another
  variable counts as informed only once that dependency is informed
  (`REQ-5784`); uninformed target-less calls resolve via declared bounds
  or `Object` (`REQ-2414`, `REQ-9764`). In a Kotlin joint solve, a
  declared bound that names another variable (`S : T?`) passes the
  evidence of either variable on to the other, while one that names none
  is no evidence.
- **`KotlinPolicy` (`infer/kotlin.rs`, `infer/kotlin/bounds_check.rs`,
  `infer/kotlin/capture/mod.rs`, `infer/kotlin/readiness.rs`,
  `infer/kotlin/direction.rs`, `infer/kotlin/glb.rs`,
  `infer/kotlin/literal.rs`, `infer/kotlin/completion.rs`,
  `infer/forks.rs`)**:
  - **Standalone boundary**: Imports nothing from `infer/java.rs`,
    relying only on `infer/mod.rs`, `infer/bounds.rs`, `infer/forks.rs`,
    `infer/constraints/mod.rs`, and `infer/constraints/resolve.rs`. A
    static test
    (`no_java_only_rule_is_reachable_from_the_kotlin_policy`) enforces
    that `infer/kotlin.rs`, `infer/kotlin/bounds_check.rs`,
    `infer/kotlin/capture/mod.rs`, `infer/kotlin/capture/step.rs`,
    `infer/kotlin/capture/contradiction.rs`,
    `infer/kotlin/readiness.rs`, `infer/kotlin/direction.rs`,
    `infer/kotlin/glb.rs`, `infer/kotlin/literal.rs`, and
    `infer/kotlin/completion.rs` import nothing from `infer/java.rs` and
    that `infer/constraints/mod.rs` and `infer/constraints/resolve.rs`
    import neither language policy (`REQ-9766`).
  - **Initial bounds and reduction**: `initial_bounds` filters Kotlin's
    implicit default upper bound `kotlin.Any?` (along with platform
    `kotlin.Any!` and `java.lang.Object`) while retaining explicit
    non-null `kotlin.Any` (`<T : Any>`). Reduction keeps nullability
    significant, holds declared type parameters rigid and distinct in
    ground checks (`reduce_ground_kotlin` via
    `SubtypeChecker::with_distinct_rigid`), reduces nullable inference
    variables (`α?`) — stripping `?` from both sides under
    `TypeParam? = α?` and preserving `β <: α?` as an upper bound on open
    `β` until `β` receives concrete bounds or fixes — reduces definitely
    non-null intersections (`α & Any <: T` as `α <: T?`, and an equality
    as both subtype directions, so an invariant `X<α & Any>` against
    `X<T>` gives `α = T`), rejects concrete `Nullable <: NotNull`
    constraints and opposite-nullability concrete equalities directly in
    `reduce_core`, treats `Array` as a subtype of `kotlin.Any`, omits
    Java boxing rewrites, enables `declaration_site_variance: true`
    while leaving Java's `strict_wildcard_containment` off in
    `constraints::reduce_structural` (so Kotlin star-projected receivers
    match open generic parameters during specificity comparison and let
    `discriminate_generics` prefer the non-generic overload), and
    permits primitive instantiations (`REQ-2412`).
    `SubtypeChecker::lub_functions` computes the common supertype of
    same-arity, same-`suspend` `TypeKind::Function` types
    contravariantly in parameters and covariantly in return types.
    Kotlin assignability allows nested Java flexible platform types
    inside compound and function types to assign while keeping genuine
    nullable-to-non-null mismatches rejected. `kotlin_view` reads
    non-primitive Java arrays `T[]` as Kotlin flexible arrays
    `(Array<T!>..Array<out T!>?)`, and override matching unwraps
    flexible types before comparing erased parameters. A Kotlin `null`
    argument (`Nothing?`) is recorded as a lower bound so a variable
    whose lower bounds carry it resolves through `kotlin_nullable` to
    the nullable form of their least upper bound (`listOf(1, null)`
    infers `Int?`). Substituting an unannotated Java type parameter with
    an inference variable preserves its platform occurrence (`α!`). An
    argument that can hold null, including a rigid type variable with
    nullable bounds, meets that occurrence through a flexible interval
    (`S? <: α!` gives `(S & Any .. S?) <: α`). Subtyping uses the lower
    end, and equality on a platform occurrence checks both ends,
    retaining an exact non-flexible equality when available. If no
    equality fixes the variable, resolution computes the least upper
    bounds of the interval endpoints. It retains the nullable evidence
    unless a proper non-null argument supplies type information and
    proper upper bounds select the compatible non-null endpoint. An
    untyped integer literal alone supplies no such non-null type
    evidence.
  - **Complete incorporation**: Runs complete order-independent
    incorporation through `InferenceSession::incorporate`—propagating
    inter-variable bounds on both sides, substituting proper equalities
    into nested bounds, relating a fixed variable's type to those of its
    own bounds that still name open variables (`S := String` beside
    `S : T?` bounds `T` from below), dropping self-bounds, and tracking
    attribution classes (`DeclaredBound`,
    `IncorporatedFromDeclaredBound`, and call-site bounds) for `K10003`,
    `K10004`, and `K10005`—with no Java-only `upper_bounds_imply` or
    `fresh_type_variable`. An upper bound of unknown type contradicts
    nothing: the known upper bounds decide, and a variable with no other
    upper bound gets no solution from it.
  - **Fixation readiness**: Schedules open variables in K2's
    lexicographic `FixationReadiness` order
    (`infer/kotlin/readiness.rs`), prioritizing highest-to-lowest:
    1. a proper non-declared constraint or self-type-based declared
       upper bound whose base class declares a recursive type parameter
       (such as `Enum<E : Enum<E>>` or `Self<S : Self<S>>`, not
       non-recursive `Comparable<T>`) (`HAS_PROPER_CONSTRAINTS`);
    2. a proper non-declared constraint rather than only a self-type
       declared upper bound
       (`HAS_PROPER_NON_SELF_TYPE_BASED_CONSTRAINT`);
    3. no compound dependency on another open variable
       (`HAS_NO_DEPENDENCIES_TO_OTHER_VARIABLES`);
    4. a proper non-declared constraint other than lower `Nothing` or
       `Nothing?` (`HAS_PROPER_NON_TRIVIAL_CONSTRAINTS`);
    5. a proper non-trivial constraint not incorporated from a declared
       upper bound
       (`HAS_PROPER_NON_TRIVIAL_CONSTRAINTS_OTHER_THAN_INCORPORATED_FROM_DECLARED_UPPER_BOUND`);
    6. a `reified` type parameter (`REIFIED`);
    7. a proper flexible (platform) lower constraint
       (`HAS_PROPER_FLEXIBLE_LOWER_CONSTRAINT`);
    8. a proper non-declared constraint containing no integer literal
       type (`HAS_PROPER_NON_ILT_CONSTRAINT`);
    9. no explicit lower `Nothing` or `Nothing?` constraint
       (`HAS_NO_EXPLICIT_LOWER_NOTHING_CONSTRAINT`);
    10. a proper non-declared equality constraint
        (`HAS_PROPER_EQUALITY_CONSTRAINT`);
    11. a proper non-declared non-`Nothing` lower or equality constraint
        (`HAS_PROPER_NON_NOTHING_NON_UPPER_CONSTRAINT`).

    Only when no open variable has any proper non-declared constraint
    does a fallback prefer variables carrying a proper declared upper
    bound, so declared bounds never override declaration-order
    tie-breaking once call-site constraints exist. Ties break in
    declaration order (earliest open variable wins).

  - **Direction calculation (`infer/kotlin/direction.rs`)**:
    `resolve_direction` walks `InferenceSession::return_type` with
    effective declaration-site and use-site variance (sharing
    `walk_type_variances` with `infer/kotlin/completion.rs`) and runs a
    monotone order-independent worklist fixpoint over a three-bit
    lattice (`covariant`, `contravariant`, `invariant`) across equality
    and directional bounds with cancellation checks (`REQ-9889`,
    `REQ-2403`), assigning each open variable
    `ResolveDirection::ToSubtype` (covariant-only),
    `ResolveDirection::ToSupertype` (contravariant-only), or
    `ResolveDirection::Unknown` (invariant, mixed covariant and
    contravariant, or absent from the return type). `walk/solve.rs`
    populates `InferenceSession::return_type` for `solve_kotlin_call`,
    `solve_for_kotlin_applicability`, and `solve_until_first_lambda`.
  - **Resolution, integer-literal-type, and captured-type approximation
    (`infer/kotlin.rs`, `infer/kotlin/glb.rs`,
    `infer/kotlin/literal.rs`, `infer/kotlin/capture.rs`)**:
    `resolve_kotlin` (using `constraints::preferring_proper`,
    `constraints::resolve_lower_lub`, and `constraints::captured_type`)
    resolves captures, then equalities (`preferring_proper` chooses
    proper equalities when present and otherwise falls back to
    non-proper equalities, preferring concrete non-ILT and non-flexible
    equalities, then non-flexible equalities, then the upper endpoint of
    a flexible equality), then direction-guided bounds: a `ToSupertype`
    variable with at least one proper non-declared upper bound resolves
    from all proper upper bounds through `glb::resolve_upper_glb` before
    lower bounds; covariant, invariant, mixed, absent, and
    declared-bound-only variables resolve from lower bounds first
    (`resolve_kotlin_lowers`, using `resolve_lower_lub` on the flexible
    endpoints and applying `kotlin_nullable` when `Nothing?` is present
    for non-ILT results) and fall back to `glb::resolve_upper_glb`.
    `resolve_upper_glb` flattens nested intersections (keeping `T & Any`
    atomic), computes meet nullability (`NotNull < Unknown < Nullable`)
    and tightens each component to that nullability
    (`kotlin_view::non_null` for `NotNull`,
    `with_top_nullability(Unknown)` for `Unknown`) so mixed bounds such
    as `I1?` and `I2` normalize to non-null `I1 & I2`, sorts components
    by a deterministic stack-safe structural key independent of
    interning IDs or hash order (`REQ-2403`), deduplicates, and drops
    redundant supertypes via `SubtypeChecker::with_distinct_rigid`
    before building `TypeKind::Intersection`. An untyped integer
    constant enters and stays a `TypeKind::IntegerLiteral` through
    reduction and incorporation: `reduce_integer_literal` reduces
    non-ground `ILT <: Comparable<α>` (`kotlin.Comparable` and
    `java.lang.Comparable`) to `ILT <: α`, checks `accepts_constant`
    (`subtype_checker/integer_literal.rs`) against ground
    `Comparable<T>`, lets bare variables record the literal bound, and
    rejects non-supertype non-ground compound targets. Wherever a
    literal type reaches resolution, `KotlinPolicy::approximate`
    (`approximate_integer_literal`) settles a top-level literal to the
    first proper upper bound holding the constant
    (`val x: Long = id(1)`, `val x: Byte = id(1)`,
    `val x: ULong = id(1u)`) or its default (`Int` / `UInt`), applies
    `kotlin_nullable` when a `Nothing?` lower bound is present
    (`val x: Long? = pick(1, null)`), including the upper endpoint of a
    flexible lower bound, and rewrites nested literals inside compound
    types via an iterative stack-safe postorder traversal with
    memoization, a cycle guard, subtree sharing, and cancellation checks
    (`REQ-9889`). Settled literals and typed numeric arguments
    participate in bound checks as Kotlin class types (`SPC-0530`),
    while suffixed `Long` and floating-point literals enter with their
    concrete class types.
  - **Captured-type approximation and declared-bound checking
    (`infer/kotlin/capture/`, `infer/kotlin/bounds_check.rs`,
    `infer/kotlin.rs`)**: Kotlin arguments and extension receivers
    carrying top-level projections (`*`, `out`, `in`) are
    capture-converted through `capture_kotlin_type` (`walk/resolve.rs`)
    before constraining a call (`SPC-0580`), preserving Kotlin
    nullability and intersection nullability (`kotlin_view::holds_null`
    follows `TypeKind::Captured` upper bounds and
    `TypeKind::Intersection` components). Constraining a type that can
    hold null (a type parameter or captured type) against a nullable
    inference variable (`S <: α?`) narrows `S` through
    `kotlin_view::non_null` (`S & Any`) so non-null declared bounds
    (`<T : Any>`, as on `Array<out T?>.filterNotNull()`) stay
    consistent. Inside `KotlinPolicy::approximate`, equality solutions
    stay captured inside the call session so invariant return containers
    preserve capture identity, while `approximate_captured_type`
    approximates `TypeKind::Captured` occurrences for lower- and
    upper-bound solutions by position following K2's
    `AbstractTypeApproximator` and `ResultTypeResolver`, simplifying
    non-null `X & kotlin.Any` intersections through
    `kotlin_view::non_null`: structural traversal runs iteratively on an
    explicit heap-allocated post-order stack with single-pass change
    propagation (`REQ-9889`), while nested capture-bound unfolding is
    bounded independently by `MAX_APPROX_DEPTH = 4` and an active
    self-placeholder cycle guard. Variables without proper equality
    bounds resolving contravariantly (`ToSupertype` with call-site upper
    bounds) or from upper bounds alone approximate toward their subtype
    (`lower`, or `Nothing` / `Nothing?` when absent; collapsing
    invariant applied types to `Nothing`), while lower-bound and
    covariant resolutions approximate toward their supertype (`upper`,
    preserving nullability, flipping polarity in contravariant,
    function-receiver, and function-parameter positions, widening
    captured `in Nothing` to `*`, and promoting invariant arguments to
    `in <sub_approx>`, `*`, or `out <super_approx>`). A captured upper
    bound incorporated from a dependent declaration is a proper result
    witness when the result direction is not solely contravariant. Its
    candidate approximates toward a supertype and retains the proper
    capture if that supertype violates the dependent bound. An
    intersection is a subtype of each captured component even when the
    capture has no lower bound, and approximation of any intersection
    component to non-null bottom collapses the intersection to bottom. A
    recursively bounded argument approximated through its contravariant
    declaration occurrence widens to a star projection, retaining its
    recursive upper bound for later capture conversion. A Kotlin
    `in Nothing` projection accepts every projection of its type
    argument, since `Nothing` is the minimum lower bound. Before
    accepting an approximated candidate,
    `approximation_introduces_contradiction` checks the variable's own
    ground bounds and, whenever non-ground bounds, references from any
    other variable (open, `left_open`, or fixed), or pending session
    work (`queue`, `stuck`, or `fork_points`) exist, runs a cloned
    session trial (`trial_stays_consistent`) that re-checks own and
    dependent bounds, drains incorporation, and probes
    `forks::check_fork_satisfiability`, keeping the captured type
    whenever approximation introduces a contradiction. At call exit,
    `approximate_exit_captures` approximates any surviving transient
    captures in return types, stored type arguments, and substituted
    parameters so captures never cross the fixup boundary. The same
    iterative approximation walker handles anonymous object types in
    externally visible inferred Kotlin declaration types, using their
    single resolved direct supertype and preserving variance
    (`SPC-0540`). On full Kotlin completion,
    `KotlinPolicy::check_solved_bounds` verifies each solved variable's
    concrete approximated instantiation (and remaining variables'
    concrete bounds if incorporation halted early on a declared-bound
    failure) against concrete resolved declared upper bounds
    (`DeclaredBound` and `IncorporatedFromDeclaredBound`), recording
    each distinct violating variable at most once in
    `InferenceSession::declared_bound_violations` (projected to
    `Solution::declared_bound_violations`) so `K10005` fires at most
    once per violating type parameter (`REQ-6055`).
    `walk/solve.rs::close` projects surviving invocation-local captures
    whose upper bound is nullable `kotlin.Any?` to `*` alongside
    `java.lang.Object`.
  - **Fork-point resolution (`infer/forks.rs`)**: When a non-ground
    Kotlin `Rel::Subtype` constraint can hold in more than one way—an
    intersection LHS (`I1 & ... & In <: rhs`, flattened and ordered
    right-to-left after decomposing any RHS intersection and after
    `α & Any` handling so smart-cast components appended to the declared
    type by `refinements.rs::apply_narrowing` are tried first) or a
    declared type parameter with a sibling type-parameter upper bound
    (even a single bound, such as `S : T` where `T` carries multiple
    bounds) or two or more upper bounds (collecting transitive class
    bounds iteratively with a visited set over `(owner, index)` so
    cyclic sibling bounds terminate cleanly, `REQ-9889`)—reduction
    dry-runs each candidate branch via `reduce_fork_candidates`. If zero
    branches reduce, the constraint fails immediately; if one reduces,
    its `Reduced` output is emitted directly; if two or more reduce, a
    `ForkPoint { origin, branches }` is recorded on the session. In
    `Full`, `UntilFirstLambda`, and `PclaPostponedCall` modes,
    `resolve_fork_points` runs after `incorporate` (and again if
    fixation introduces new fork points), partitions independent fork
    points into disjoint connected components over every uninstantiated
    variable (including `left_open` variables in `Partial` mode) so each
    component receives its own bounded backtracking budget
    (`MAX_FORK_ATTEMPTS = 256`), and commits the first consistent branch
    combination, substituting fixed variables before testing each
    branch. Only when every branch combination in a component is proved
    contradictory does the session mark `inconsistent` and attribute
    `failure` to a declared bound (`K10005`) if and only if every failed
    branch traced to a declared bound, and otherwise to the call
    (`K10004`). When an entangled component reaches `MAX_FORK_ATTEMPTS`
    before disproving every branch combination, `try_resolve_forks`
    returns `BudgetExhausted` and the component is left uncommitted
    without marking `inconsistent` or `unsettled` so satisfiable
    over-budget systems never receive false contradictions (`REQ-8499`).
    In `Partial` mode, `check_fork_satisfiability` probes pending forks
    on a cloned session without committing, rejecting a candidate only
    on a proved contradiction across all branches.
  - **K2 completion modes (`infer/kotlin/completion.rs`)**: Kotlin calls
    run under `CompletionMode::Kotlin(KotlinCompletionMode)`:
    - `Full`: commits fork points, fixes all open variables in readiness
      order, and pins remaining uninferred variables to `Error`.
    - `Partial`: probes fork satisfiability without committing, leaves
      variables reachable from the call's `return_type` through
      undirected bound edges open (`left_open`), fixes unrelated
      variables only when they hold proper non-declared constraints, and
      leaves remaining variables open (`None`). Used for Kotlin overload
      applicability (`walk/kotlin_call/selection.rs`) and for nested
      argument calls that `compute_completion_mode` keeps partial; such
      calls save a `NestedCall` in `ctx.nested_calls` and join the
      enclosing call's overload check and `solve_kotlin_call` session.
    - `UntilFirstLambda`: commits fork points, fixes ready variables
      except `postponed_outputs` bounded only by a non-function upper
      bound, and leaves unconstrained variables open. Drives Kotlin
      phase-1 callback scheduling (`walk/func.rs`), joining partially
      completed nested argument calls from `ctx.nested_calls` into the
      session.
    - `PclaPostponedCall`: commits fork points and fixes ready variables
      with proper call-site constraints for calls inside a builder
      lambda interacting with a `BuilderReceiver` variable. The selected
      call commits direct reduced bounds to the body system. It can use
      a proper independent instantiation immediately, while variables
      connected to another call or lacking information stay open until
      enclosing completion.

    For an argument-position Kotlin call without a proper expected type,
    `compute_completion_mode` walks the return type with effective
    declaration-site and use-site variance (and transitively through
    variable bounds) to assign each open variable `ToSubtype` (covariant
    `out` position) or `Equality` (invariant or contravariant `in`
    position), selecting `Full` only when every variable carries a
    proper non-declared constraint of the required kind (and a
    non-`Nothing`, non-ILT proper bound whenever an integer literal
    constraint is present) and `Partial` otherwise.

### Capture conversion

A capture is represented as
`TypeKind::Captured { owner, index, upper, lower, site, siblings }`
(`SPC-0500`). Captures are keyed by positional `CaptureSite`
variants—`Expression(u32)` (the body's positional `ExprId` arena index),
`Receiver`, `ExtensionReceiver(u32)`, `Argument(u16)`,
`JoinedArgument(u32)`, `MethodReference(u16)`, and
`Resolution(InferVarId)`—rather than a global fresh-ID counter, so
repeated query runs intern identical `Type` values, preserve Salsa
backdating and evaluation-order independence, and keep distinct
expressions unequal.

- Java captures the types of `LocalRef`, `Path`, `FieldAccess`, `Call`,
  `Cast`, and `Assign` expressions, plus every member-access receiver
  via `receiver_ty` (`REQ-6845`). Assignment LHS targets, array element
  reads (`a[0]`), and conditionals are excluded, matching javac `Attr`
  so `(List<?>) a[0]` remains redundant for `J29002`. Cast checks
  (`J29002`, `J08007`, `J09012`) read the written target via
  `recorded_ty` rather than the cast expression's captured `expr_ty`.
- Arguments are captured before constraining a call; an argument that is
  itself a capture constrains as its upper bound unless the parameter is
  that same capture (`REQ-5694`), and each arm of a reference
  conditional constrains independently (`REQ-5695`).
- A return type `G<A1, ..., An>` with wildcard arguments introduces
  capture variables (`CaptureOf`) whose proper bounds follow JLS §18.3.2
  (`bounds::capture_implied`) and resolve in the `CAPTURED` step
  (`REQ-9765`).
- Joined Java lambda results and inexact method references contribute
  captured return types to the bound set, including when a result target
  is a bare inference variable. These captures participate in dependent
  declared bounds and type-argument containment before resolution.
- `type_method_ref` and `finish_lambda` (`walk/java_call.rs`) project
  invocation-local captures when recording callback types in the Java
  check phase, regardless of the shape of the result target. The
  recorded SAM retains the variance of its argument slots, with each
  instantiation projected. `finish_lambda` also upward-projects the
  function type's result (JLS §4.10.5) before retyping and checking the
  body's results. Expression-local captures retain their identity. Split
  conditional and switch arguments record projected instantiated
  formals, and method type arguments are projected before recording even
  when a nested solve keeps the enclosing target's captures. Selected
  poly argument retyping records the projected check-phase type.
  Explicit and zero-parameter lambdas record the final projected result
  in their native function type while retaining the parameter types.
- Full solves preserve `CaptureSite::Expression` captures
  (`outlives_invocation`), while nested-call
  `CompletionMode::Applicability` solves close them to their bounds
  because applicability solves run apart from enclosing joint inference.
  Invocation-internal captures (`Receiver`, `Argument`, `Resolution`)
  are projected back to wildcards (in type-argument positions) or upper
  bounds (elsewhere) before leaving `Solution::types`, while
  `Solution::inputs` and `Solution::resolutions` retain them for
  check-phase callback attribution and `Solution::denotable` records
  whether a capture or intersection was present. Java `var` applies JLS
  §4.10.5 upward projection.

### Groundness enforcement at `fixup`

`InferenceContext::fixup` verifies every type written into
`InferenceResult` (expressions, bindings, type references, record
components, anonymous supertypes, and the type arguments solved for each
generic call, `method_type_args`, each list kept with the owner of the
type parameters it instantiates) via `TypeFlags`. A Kotlin callback may
use its enclosing invocation's captures while it is attributed. The
expression, binding, assignment value, implicit parameter and lambda
receiver types that leave the body approximate their invocation-local
captures after all callback constraints have been checked. Any surviving
`has_infer_var` or `has_solver_state` panics in debug builds and
degrades to `TypeKind::Error` counted under `escaped_solver_state` in
release builds. A Java invocation's check phase reuses the receiver
value capture from selection rather than minting a duplicate capture.

## Failure paths

Unresolved names, cyclic type definitions, and malformed signatures
lower to `Ty::Error` (`TypeKind::Error`), which suppresses cascading
type-mismatch diagnostics while preserving downstream inference
progress. Recursive type traversal and constraint solving enforce
bounded depth and cycle guards, and Salsa cancellation unwinds cleanly.
