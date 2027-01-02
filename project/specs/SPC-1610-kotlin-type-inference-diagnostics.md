---
id: SPC-1610
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-6051,
    REQ-6052,
    REQ-6053,
    REQ-6054,
    REQ-6055,
    REQ-6056,
    REQ-6057,
    REQ-6058,
    REQ-6059,
    REQ-8499,
  ]
---

# Kotlin type inference diagnostics (K10)

## Status

- **Descriptors in `kind.rs`:** 9 (`K10001`–`K10009`), all `Error`,
  seven emitted and two reserved legacy identities, all with
  `Counterpart::Kotlinc`. The emitted codes have gold fixtures under
  `tests/diagnostics/kotlin/10-type-inference/`.
- **Emitting crate:** `vlie-inference-bodies`:
- `lib.rs` (`implicit_return_type_diagnostics`): `K10001`, `K10002`.
- `walk/call.rs` (consuming `walk/solve.rs` and `infer/kotlin.rs`):
  `K10003`–`K10005`.
- `walk/pcla.rs`: `K10008`, called by call, property,
  callable-reference, and operator resolution.
- `walk/entry.rs` (`report_unresolved_deferred_params`): `K10006`.

## Scope

Theme `10` covers Kotlin constraint-solver failures: a type parameter
nothing constrains, incompatible inference bounds, an inferred type
violating a declared bound, a lambda parameter with no inferable type,
an implicit return type that depends on itself or resolves to `Nothing`,
and body-driven builder inference. Seven descriptors (`K10001` through
`K10006` and `K10008`) are emitted. `K10007` and `K10009` preserve
historical code identities. Supported K2 versions use the ordinary
constraint solver for these builder shapes.

## Boundary

- Every code is a model by-product of `vlie-inference-bodies`; the
  poison is `TypeKind::Error` on the unfixed variable so the rest of the
  constraint system keeps solving.
- A Kotlin function's resolved declared return type other than `Unit`
  supplies an expected type to its expression body and to values
  returned to the function. Generic calls in those positions can infer
  type arguments from that expected type, including when the declared
  type is nullable (`SPC-0540`).
- `K10001` and `K10002` rest on the implicit return-type model: an
  expression-bodied Kotlin function with no declared return type derives
  its return type from its completed inference body tail through the
  tracked fixpoint query `implicit_return`, which the untracked public
  function `fn_inferred_return_type` wraps, rather than typing all calls
  to omitted-return-type functions as `TypeKind::Error` (which would
  lose precise typing for non-recursive implicit-return calls).
- **Implicit-return graph**. A body's inference records the direct
  function and property bodies whose omitted types it uses
  (`InferenceContext::record_implicit_return`, stored as
  `InferenceResult::implicit_returns_read`). For functions and extension
  properties, `CandidateResult` carries the inferred type and its
  declaring body through substitution. Probing a result to guide
  argument typing or compare candidates records no edge. Consuming the
  selected result records the edge, including when a generic call
  supplies all type arguments explicitly, and when the function is a
  Kotlin override of a Java getter whose property the body reads or
  whose value it calls (`hook`, `hook(1)`). The `implicit_return`
  fixpoint checks whether these direct edges lead back to the function
  (`SPC-0540`). The call-site check walks the same edges from the
  callee, skipping proven acyclic branches, with a visited set local to
  the walk.
- **Recursion contract:** `fn_inferred_return_type` returns `None`
  exactly for a function that reaches itself, and `Some(ty)` for every
  other function (falling back to `Some(Type::new_error)` when untyped
  or bodyless). Callers, including Java JVM-view callers through
  `inferred_member_return_type`, treat `None` as `TypeKind::Error`. The
  verdict depends on the program alone, so it is the same at every job
  count, for every schedule of the batch driver (`SPC-0130`) and for
  every LSP request order.
- `K10003` through `K10005` run through the call-site constraint entry
  point `walk::solve::solve_kotlin_call` under `KotlinPolicy`
  (`infer/kotlin.rs`, `infer/forks.rs`, `infer/kotlin/readiness.rs`,
  `infer/kotlin/completion.rs`, sharing the solve loop and reduction
  core with `JavaPolicy`) and report Kotlin diagnostic kinds through
  `detect_no_information_for_type_param` and `report_inference_failure`
  in `walk/call.rs`. Java diamond and generic-constructor inference
  belong to `J10001`.

### Builder inference (PCLA)

- For a builder-shaped lambda argument's unresolved type parameter in a
  receiver or compound value parameter, the walk mints an inference
  variable `TypeKind::InferVar` with flavor
  `InferVarFlavour::BuilderReceiver`, decided by the structural
  predicate `builder_lambda_args_for` in
  `vlie_inference_bodies::walk::call`.
- Receiver binding: `InferenceContext::lambda_receiver_scopes` maps a
  lambda body's scope to its extension-function-type receiver, populated
  once per lambda by `walk::func::bind_lambda_implicit_scope` (shared by
  `schedule_lambda` and `infer_lambda_deferred`) from the lambda's
  expected or unified type (receivers are not stored on
  `vlie_hir_queries::Expr::Lambda` because the expected type is known
  only during inference after HIR lowering); `Expr::This`, `this@label`,
  bare property paths (`infer_path`), and bare calls
  (`walk/bare_call.rs`) in that body ask the receivers of the literals
  around them, innermost first, before the members of the enclosing
  classes.
- Ordering and resolution scope: `resolve_call_targets` detects a
  builder-shaped lambda parameter from the call's syntax before
  arguments are inferred and substitutes the `BuilderReceiver` variable
  into the callback's input type, including a compound SAM parameter;
  `Pcla::variable` derives a deterministic variable ID from the
  body-qualified call expression and type-parameter index. Local class
  bodies privately attribute against live enclosing variables, keeping
  their own call slots disjoint and importing only selected constraints
  connected to the parent. `resolve_call_targets` and
  `resolve_generic_method` cover both source declarations and complete
  imported or stdlib class-path builders (`buildList`, `buildMap`,
  `sequence`), skipping `K10003`–`K10005` only for erased or incomplete
  class-file signatures, annotated callbacks whose attribution stays
  provisional, and calls that are already ill-formed or reported.
- Constraint recording and fixup invariant: `record_builder_bounds`
  reads the selected candidate of every call in the lambda body, generic
  or not, member, extension, constructor or function value, with its
  parameters substituted through type arguments, including written
  arguments. `extract_postponed_bindings` and
  `extract_postponed_from_expected` reduce the argument and extension
  receiver types according to declared variance. They record bounds in
  the body's PCLA inference-session storage, with their direction and
  expression identity (`SPC-0560`). Selected generic PCLA calls also
  contribute their reduced candidate constraints. A nullable Kotlin
  variable occurrence `α?` takes the non-null part of the actual type as
  its bound for `α` (`SPC-0570`, REQ-2412). Reverse expected-type
  contexts (typed locals, assignments, destructuring components, and the
  parameters of typed calls) record directional bounds via
  `record_postponed_from_expected` (`BoundKind::Upper` in covariant
  positions, `BoundKind::Lower` in contravariant positions, and
  `BoundKind::Equal` in invariant positions) and defer statement
  assignability checks into `InferenceContext::postponed_assignability`
  so reverse expected-type mismatches report at the owning inner use
  (`K08001`, `K12001` for assignments or `K11003` for selected call
  arguments). Completion checks all settled body variables, including
  variables of nested generic calls. Committed calls defer `K10003`
  until their final substitutions are known. `resolve_generic_method`
  passes the bounds of both directions into
  `walk::solve::solve_kotlin_call` and enforces
  `@kotlin.internal.OnlyInputTypes` via `K10004`.
  `InferenceContext::fixup` runs `substitute_solved_infer_vars`
  unconditionally throughout compound types, including definitely
  non-null intersections, so any unsolved `BuilderReceiver` variable
  becomes `TypeKind::Error` and never escapes into `InferenceResult`.
- Expected-context gate: `resolve_generic_method` checks no-information
  failures after accounting for the expected-type frame. Typed
  initializers, expression bodies and `return` values with a declared
  target give their calls a frame. A written block body of a named,
  local, or anonymous function gives no expected type to its final
  statement. Lambda literals and value blocks retain their result
  target. Uninformed variables of an open nested call are diagnosed
  after the enclosing completion can inform them.
- Reversal conditions: revisit the `BuilderReceiver` `InferVar` model if
  a fixture or corpus case shows a `BuilderReceiver` variable leaking
  unsolved past fixup or diverging from `kotlinc`'s builder-inference
  trigger, or if Kotlin adopts a non-postponed builder-inference model.

## Behaviour

Every descriptor in this theme has severity `Error`, is emitted by
`vlie-inference-bodies`, and carries `Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Descriptor                                | Level | Counterpart                                                                                                                     | Stage     | Status   |
| -------- | ----------------------------------------- | ----- | ------------------------------------------------------------------------------------------------------------------------------- | --------- | -------- |
| `K10001` | `KRecursionInImplicitTypes`               | Error | `kotlinc["TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM", "RECURSION_IN_IMPLICIT_TYPES"]`                                          | Inference | Emitted  |
| `K10002` | `KImplicitNothingType`                    | Error | `kotlinc["IMPLICIT_NOTHING_RETURN_TYPE", "IMPLICIT_NOTHING_PROPERTY_TYPE"]`                                                     | Inference | Emitted  |
| `K10003` | `KNoInformationForTypeParameter`          | Error | `kotlinc["CANNOT_INFER_PARAMETER_TYPE"]`                                                                                        | Inference | Emitted  |
| `K10004` | `KIncompatibleInferenceBounds`            | Error | `kotlinc["INFERENCE_ERROR", "NEW_INFERENCE_ERROR", "ARGUMENT_TYPE_MISMATCH", "INAPPLICABLE_CANDIDATE"]`                         | Inference | Emitted  |
| `K10005` | `KInferredTypeViolatesBounds`             | Error | `kotlinc["INFERENCE_ERROR", "NEW_INFERENCE_ERROR", "ARGUMENT_TYPE_MISMATCH", "CANNOT_INFER_PARAMETER_TYPE", "NONE_APPLICABLE"]` | Inference | Emitted  |
| `K10006` | `KCannotInferParameterType`               | Error | `kotlinc["CANNOT_INFER_VALUE_PARAMETER_TYPE", "VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE"]`                                         | Inference | Emitted  |
| `K10007` | `KBuilderInferenceMultiLambdaRestriction` | Error | `kotlinc["BUILDER_INFERENCE_MULTI_LAMBDA_RESTRICTION"]`                                                                         | Inference | Reserved |
| `K10008` | `KBuilderInferenceStubReceiverEscapes`    | Error | `kotlinc["BUILDER_INFERENCE_STUB_RECEIVER"]`                                                                                    | Inference | Emitted  |
| `K10009` | `KBuilderInferenceAnonymousType`          | Error | `kotlinc["AMBIGUOUS_ANONYMOUS_TYPE_INFERRED"]`                                                                                  | Inference | Reserved |

When the constraint solver cannot fix a type variable of a Kotlin
generic call, the analyzer reports an inference error whose code
distinguishes the cause: no constraining information (`K10003`),
conflicting constraints (`K10004`), or a declared upper-bound violation
(`K10005`), without flagging generic calls that infer cleanly
(REQ-8499).

### K10001 RecursionInImplicitTypes

- Trigger: `implicit_return_type_diagnostics`
  (`crates/infer/vlie-inference-bodies/src/lib.rs`) finds a Kotlin
  expression-bodied function with an omitted return type whose
  `fn_inferred_return_type` is `None`, because the function reaches its
  own implicit return type, by calling itself or through a cycle of
  other implicit-return functions. It reports at the declaration's body
  range, once for each function of the cycle. An explicit return type
  breaks the dependency. (REQ-6051)
- Call sites: `K10001` also reports at each expression typed by a
  function whose omitted return type depends on a cycle, naming the
  function: a call, an operator, a callable reference, or a use of a
  local that holds one's value. For a call, the callee is on a cycle, or
  reads, directly or through other implicit-return functions, the type
  of a function that is. This covers expression and block bodies,
  including functions with a declared return type. A body whose own
  implicit return type is recursive reports at its declaration alone.
  - The inference post-pass `walk/implicit_calls.rs` derives
    `InferenceResult::implicit_return_calls` from completed call,
    callable-reference and property resolutions. The result is
    independent of evaluation order.
  - A bare or qualified read of an implicitly typed Kotlin member of a
    class declared outside a body, or of a top-level property, reports
    when the value forwards a type that depends on a cycle. Bare reads
    include members reached through extension and function-literal
    receivers. A read that closes the cycle in a property's own value or
    getter also reports. A surrounding computation can supply a result
    type to later reads, as in `val label = "p" + label`. A value whose
    type holds the property's own, as in `val label = { label }`,
    supplies none, and the read inside it reports. A written getter type
    supplies the result of a getter-only property directly.
  - A safe call `a?.f()` reports at the whole safe call.
  - A call of a local `fun` whose expression body is a recorded call,
    and whose return type is omitted, reports too, naming the local
    function.
  - A block written with braces whose value is a reported call also
    reports at its `{`: a function body, an `if`, `when` or loop body,
    or a `try` block. A lambda literal's body reports at its calls
    alone.
  - An operator that calls a function by convention reports at the
    operator expression: `+`, `-`, `*`, `/`, `%`, `..`, unary `-`, `+`
    and `!`, `in` and `!in`, `a[i]`, and the call `a()` of a value, an
    object or a class's companion object through a member or extension
    `invoke` (`SPC-0560`). The receiver can be of a built-in type:
    `1 + v` reports through a poisoned `fun Int.plus(v: V)`. An `in` or
    `!in` condition of a `when` reports at the condition. A comparison,
    a `for` loop, a destructuring declaration and a delegated property
    report nothing, as kotlinc reports nothing there.
  - A callable reference, `::f`, `x::f` or `T::f`, reports when its
    function's type is poisoned. The reference is also an edge of the
    implicit-return graph, so `fun f() = ::f` is on a cycle.
  - A local without a declared type holds the type of its initializer.
    When the initializer is a reported expression, each read of the
    local, and an assignment's target, reports, through any number of
    such locals. When the initializer is a function value, a callable
    reference, or a lambda or `fun` expression whose result is reported,
    each call of the local reports, `k.invoke()` included. A `when`
    whose subject reads such a local reports at each of its conditions
    too. A declared type stops both, and so does an initializer that
    only contains the reported expression, `if (c) f() else 1`. The
    target of a compound assignment reports nothing.
  - The reports cover each body `file_functions` lists (`SPC-0610`), at
    every nesting depth: function and constructor bodies with the
    default values of their parameters, class initializations, top-level
    property values, property accessors, enum entries and the members of
    anonymous and local classes.
  - Kotlinc also reports at sites that report nothing here: `a[i] = v`
    through `set`; `a += b` through `plusAssign`; the operand of `++`
    and `--`; the call `{ x }()` of a lambda literal; a constructor's
    delegation arguments; a member call on the type variable of a
    generic extension property, a recursive generic extension property
    such as `val <T> List<T>.self get() = self`, callable references to
    recursive properties (`::rec`, `r::rec`, and `R::rec`), and reads of
    recursive properties of local and anonymous classes. A self-reading
    initializer in a local or anonymous class can report K21001.
- Message:
  `"The implicit return type of '{0}' depends on itself. Declare an explicit return type."`
- Emission: inference (`crates/infer/vlie-inference-bodies/src/lib.rs`);
  FIR `TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM`
  (`FirRecursiveProblemChecker`) for functions, and
  `RECURSION_IN_IMPLICIT_TYPES` for delegated properties.

### K10002 ImplicitNothingType

- Trigger: `implicit_return_type_diagnostics` finds a Kotlin
  expression-bodied function with no declared return type whose
  `fn_inferred_return_type` is the not-null `Nothing`
  (`Type::is_nothing`: `TypeKind::Never`, or the `kotlin.Nothing` class
  a class file's function returns), such as a `throw` body or a call to
  a `Nothing`-returning function like `error(..)`; reported at the body
  range. A `null` body, of type `Nothing?`, reports nothing, nor does an
  `override`, whose return type is the overridden function's. An object
  expression's function takes part in K10001 and K10002 as a declared
  one does, and a call of it reads the type its expression body gives
  it. The expression body's source range is derived from the current
  syntax tree, including zero or multiple spaces before the equals token
  (SPC-0710). (REQ-6052)
- Message:
  `"Implicit 'Nothing' type inferred. Declare an explicit type to make the intent clear."`
- Emission: inference (`crates/infer/vlie-inference-bodies/src/lib.rs`);
  FIR `IMPLICIT_NOTHING_RETURN_TYPE`.

### K10003 NoInformationForTypeParameter

- Trigger: `resolve_generic_method`
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`)
  finds a type parameter with `sol.informed[i] == false` (no information
  from call arguments or the expected return type) and no expected-type
  frame (`ctx.current_expected.is_none`). When a nested call completes
  in `KotlinCompletionMode::Partial` or suspends for postponed-atom
  completion, `K10003` is deferred until the enclosing candidate has
  completed their joint system. A call that is the result of a branching
  expression waits for the join of the branches, and reports nothing
  when another branch gives the type argument it leaves open. A call on
  a receiver of unknown type, or with more arguments than its callee
  takes, reports no inference failure. A relation between two uninformed
  variables supplies no information by itself. A proper, nontrivial
  upper bound on the enclosing variable informs a nested argument
  through a direct lower or equality relation, before fixation rewrites
  the bounds. A common type supported by an independent call-site lower
  or equality bound also transfers evidence when incorporation
  constrains several nested type variables. Default fixations supply no
  such evidence. A postponed builder-inference variable that solves to a
  non-`Error` type does not fire, and neither does a call with an
  argument of unknown type, which fits every overload and so can't tell
  which one the call means. A value whose function type names an
  unresolved class is such an argument. A function literal isn't, as its
  inputs can be unknown only because the call hasn't given them yet.
  This check covers unconstrained type parameters only and does not
  check `INFERRED_TYPE_VARIABLE_INTO_EMPTY_INTERSECTION`. (REQ-6053)
- Message:
  `"Cannot infer a type for type parameter '{0}'. Specify it explicitly with a type argument."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`);
  deferred diagnostics emit in expression-ID order from
  `InferenceContext::fixup`
  (`crates/infer/vlie-inference-context/src/lib.rs`) after recording
  partial nested instantiations. FIR `CANNOT_INFER_PARAMETER_TYPE`.

### K10004 IncompatibleInferenceBounds

- Trigger: `walk::solve::solve_kotlin_call` under `KotlinPolicy` returns
  `sol.inconsistent == true` with `sol.violates_declared_bound == false`
  (conflicting constraints from the call's arguments or target, or an
  occurs-check failure), and `report_inference_failure`
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`)
  emits `K10004` at the call range, which for a safe call holds its
  receiver. Skipped when an argument that is not joined into the
  enclosing solve is itself a generic call without written type
  arguments, as `list("a")` in `same(1, list("a"))`: kotlinc solves it
  with the call around it, which can widen what it was given. Arguments
  joined into the enclosing solve participate directly in the joint
  constraint system and do not suppress `K10004`. Skipped too when no
  candidate takes the call's arguments, which SPC-1620 reports, and when
  an argument is an annotated lambda, which is typed before the type
  arguments are known. A nullable argument to a platform generic
  parameter does not contradict a compatible invariant argument's type,
  because the variable's platform occurrence retains flexible bounds
  (SPC-0570). (REQ-6054)
- Message:
  `"Cannot infer a consistent type: the inference variable has incompatible bounds. Provide explicit type arguments to resolve the constraints."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`,
  solved in `crates/infer/vlie-inference-type-attribution/src/lib.rs`
  and `crates/infer/vlie-inference-constraints-kotlin/src/lib.rs`); FIR
  `INFERENCE_ERROR`, `NEW_INFERENCE_ERROR`.

### K10005 InferredTypeViolatesBounds

- Trigger: `walk::solve::solve_kotlin_call` under `KotlinPolicy` returns
  `sol.inconsistent == true` with `sol.violates_declared_bound == true`
  (the contradiction traces to a type parameter's concrete resolved
  declared upper bound, either during incorporation or in
  `KotlinPolicy::check_solved_bounds` when checking each solved
  approximated type argument against its declared bounds, skipping
  unresolved or error bounds). `Solution::declared_bound_violations`
  preserves each distinct violating type parameter index at most once in
  parameter order, and `walk/call.rs` emits `K10005` once per distinct
  violating parameter at the call range (falling back to one report when
  the violation comes from a joined nested call). (REQ-6055)
- Numeric arguments meet the self-bound `T : Comparable<T>` through
  their Kotlin class supertypes. Typed values of `Byte`, `Short`, `Int`,
  `Long`, `Float`, and `Double` and literals that infer those types
  satisfy the bound (SPC-0530, SPC-0570).
- Message:
  `"The inferred type does not conform to the declared bound(s). Supply an explicit type argument within the bound."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`,
  solved in `crates/infer/vlie-inference-type-attribution/src/lib.rs`,
  `crates/infer/vlie-inference-constraints-kotlin/src/lib.rs`,
  `crates/infer/vlie-inference-constraints-kotlin/src/bounds_check.rs`,
  and
  `crates/infer/vlie-inference-constraints-kotlin/src/capture/mod.rs`);
  FIR `INFERENCE_ERROR`, `NEW_INFERENCE_ERROR`.

### K10006 CannotInferParameterType

- Trigger: `report_unresolved_deferred_params`
  (`crates/infer/vlie-inference-bodies/src/entry.rs`) inspects each
  parameter of a Kotlin deferred lambda (case C of `schedule_lambda`: no
  declared parameter type and no expected function or SAM type) after
  Phase 2 passes and reports when `ctx.table.is_wholly_unconstrained`
  holds for the parameter's inference variable. An unconstrained
  deferred lambda parameter reports `K10006` and types as
  `TypeKind::Error` rather than falling back to `Object` or `Any`,
  avoiding spurious member or type cascades inside the lambda body. A
  lambda takes its parameter types from an agreed functional overload
  target even when another overload has a known non-functional
  descriptor (`SPC-0550`). A call with only an `Object` parameter can
  still leave the lambda's explicit parameter unconstrained. Skipped
  when the lambda, annotated or not, is a direct argument of a call
  whose callee failed to resolve or whose receiver's type has an unknown
  part, when a call the lambda is nested in as an argument has an
  expected type
  (`val m: Map<String, (Int) -> Unit> = mapOf("" to { a -> })`), which
  kotlinc infers the nested calls with, and for synthetic
  `$destructuredN` bindings. This check inspects explicit deferred
  lambda parameters. It does not cover extension-function-type receivers
  or the implicit `it`, which no lambda without an expected function
  type has (`SPC-0560`). Lambda parameter type annotations are lowered
  into `Expr::Lambda::param_types` by
  `lower_kt_lambda_param`/`lower_kt_lambda_expr`. (REQ-6056)
- Message:
  `"Cannot infer a type for parameter '{0}'. Declare it explicitly."`
- Emission: inference
  (`crates/infer/vlie-inference-bodies/src/entry.rs`); FIR
  `CANNOT_INFER_PARAMETER_TYPE`, `CANNOT_INFER_VALUE_PARAMETER_TYPE`.

### Builder inference legacy identities

The
[reference compilers](SPC-0790-gold-test-harness.md#reference-compilers),
in every supported language version, accept multiple builder-shaped
lambda arguments, postponed values used outside the receiver's member
set, and anonymous object arguments when the ordinary constraint system
can solve the call. Vlie applies the same constraint solver and reports
`K10003` through `K10006` for actual inference failures (REQ-6057,
REQ-6058, REQ-6059). Codes `K10007` and `K10009` remain reserved for
compatibility.

### K10008 — Unfixed explicit builder receiver

A selected call, property, callable reference or operator reports
`K10008` at the explicit receiver expression when it exposes an unfixed
original builder type variable, including through a flexible lower bound
or an intersection. The check follows K2's
`TypeVariablesInExplicitReceivers` resolution stage. Receiver
semi-fixation runs first so a receiver with sufficient constraints can
use its fixed type. Delegate convention calls and the synthetic
`iterator()` of a `for` loop are exempt. A written `iterator()` call and
selected prefix or postfix increment/decrement operators check the
explicit receiver. Passing or returning the variable through an ordinary
value position contributes constraints through the regular solver
(REQ-6058).

- Emission: `walk/pcla.rs` (`report_stub_receiver`), on the receiver's
  source range, with one diagnostic per range.
- `quickfix` code action: no evident repair. The enclosing constraints
  and the intended receiver type determine the type argument or prior
  constraint.

### Conditions

The conditions below identify the diagnostic rule and its fixture
coverage (`REQ-9433`).

| Code     | Condition                                                         | Kind        | What the fixture shows                                                                                                                                                                                                                                                               |
| -------- | ----------------------------------------------------------------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `K10001` | -                                                                 | binary      | An implicit return cycle is found by following source bodies; a class-file method has a declared return signature.                                                                                                                                                                   |
| `K10001` | -                                                                 | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                                                                                                                |
| `K10001` | `anonymous-function`                                              | fires       | a property whose value is an anonymous function that returns the property                                                                                                                                                                                                            |
| `K10001` | `call-into-cycle`                                                 | fires       | calls that only reach a cycle, directly and transitively, in expression and block bodies                                                                                                                                                                                             |
| `K10001` | `call-to-an-overload-with-declared-type`                          | near-miss   | Call To An Overload With Declared Type.                                                                                                                                                                                                                                              |
| `K10001` | `implicit-result-overloaded-function-receivers`                   | near-miss   | Overloaded extensions on distinct function interfaces derive their omitted result types through safe calls without a recursive dependency.                                                                                                                                           |
| `K10001` | `convention-into-cycle`                                           | fires       | operators whose function reaches a cycle, for each convention that reports                                                                                                                                                                                                           |
| `K10001` | `declared-return-type-guides-generic-calls`                       | near-miss   | Declared Return Type Guides Generic Calls.                                                                                                                                                                                                                                           |
| `K10001` | `extension-receiver`                                              | fires       | a bare read of a recursive property through an extension function's receiver                                                                                                                                                                                                         |
| `K10001` | `generic-self-recursion`                                          | fires       | a top-level function that calls itself with explicit type arguments, `fun <T> f() = f<Int>()`                                                                                                                                                                                        |
| `K10001` | `implicit-property-reads-are`                                     | near-miss   | Implicit Property Reads Are.                                                                                                                                                                                                                                                         |
| `K10001` | `implicit-property-written-getter`                                | near-miss   | Implicit Property Written Getter.                                                                                                                                                                                                                                                    |
| `K10001` | `indirect-recursion`                                              | fires       | a cycle `a -> b -> c -> a` of implicit return types, in one file and across three files                                                                                                                                                                                              |
| `K10001` | `init-block-property-parameter-means-the-property`                | near-miss   | Init Block Property Parameter Means The Property.                                                                                                                                                                                                                                    |
| `K10001` | `initializer-into-cycle`                                          | fires       | calls in initializers, `init` blocks, accessors and default values that reach a cycle                                                                                                                                                                                                |
| `K10001` | `lambda-receiver`                                                 | fires       | a bare read of a recursive property through a lambda receiver in `with` or `apply`                                                                                                                                                                                                   |
| `K10001` | `lambda`                                                          | fires       | a property whose value is a function literal that returns the property                                                                                                                                                                                                               |
| `K10001` | `member-self-recursion`                                           | fires       | a member function whose implicit return type is its own call                                                                                                                                                                                                                         |
| `K10001` | `member`                                                          | fires       | a member property whose value is a function literal that returns the property                                                                                                                                                                                                        |
| `K10001` | `mutual-first`                                                    | fires       | a property whose function literal returns another property that returns it back                                                                                                                                                                                                      |
| `K10001` | `mutual-recursion`                                                | fires       | two functions whose implicit return types are each other's, in one file and across two files                                                                                                                                                                                         |
| `K10001` | `mutual-second`                                                   | fires       | the other property of such a pair                                                                                                                                                                                                                                                    |
| `K10001` | `non-recursive-implicit-call`                                     | near-miss   | Non Recursive Implicit Call.                                                                                                                                                                                                                                                         |
| `K10001` | `object-mutual-recursion`                                         | fires       | two functions of one object expression whose implicit return types are each other's                                                                                                                                                                                                  |
| `K10001` | `object-self-recursion`                                           | fires       | an object expression's function whose implicit return type is its own call                                                                                                                                                                                                           |
| `K10001` | `poisoned-local-read`                                             | fires       | uses of a local whose initializer reaches a cycle, transitively                                                                                                                                                                                                                      |
| `K10001` | `read-of-recursive-property`                                      | fires       | a qualified read of a member whose inferred type depends on a cycle                                                                                                                                                                                                                  |
| `K10001` | `read`                                                            | fires       | a function literal that returns a property whose type nests itself                                                                                                                                                                                                                   |
| `K10001` | `recursive-getter`                                                | fires       | a member getter reads its own implicitly typed property                                                                                                                                                                                                                              |
| `K10001` | `recursive-initializer`                                           | fires       | a read in an initializer closes its property's implicit type cycle, directly or through another property                                                                                                                                                                             |
| `K10001` | `recursive-property-recovery`                                     | recovery    | Recursive property diagnostics preserve the separate initializer check.                                                                                                                                                                                                              |
| `K10001` | `recursive-top-level-getter`                                      | fires       | a top-level getter reads its own implicitly typed property                                                                                                                                                                                                                           |
| `K10001` | `recursive-with-declared-type`                                    | near-miss   | Recursive With Declared Type.                                                                                                                                                                                                                                                        |
| `K10001` | `reference-into-cycle`                                            | fires       | callable references to functions that reach a cycle, and calls of the values that hold them                                                                                                                                                                                          |
| `K10001` | `self-recursion`                                                  | fires       | a top-level function whose implicit return type is its own call, `fun f() = f()`                                                                                                                                                                                                     |
| `K10001` | `unknown-callee`                                                  | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                                                                                                                                 |
| `K10002` | -                                                                 | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                                                                                                                |
| `K10002` | `binary-nothing-return`                                           | binary      | A standard library function declares a Nothing return type.                                                                                                                                                                                                                          |
| `K10002` | `class-method-throw-body`                                         | fires       | Class Method Throw Body.                                                                                                                                                                                                                                                             |
| `K10002` | `declared-nothing`                                                | near-miss   | Declared Nothing.                                                                                                                                                                                                                                                                    |
| `K10002` | `implicit-nothing-call-bodies-are-flagged`                        | fires       | Implicit Nothing Call Bodies Are Flagged.                                                                                                                                                                                                                                            |
| `K10002` | `normal-expression-body`                                          | near-miss   | Normal Expression Body.                                                                                                                                                                                                                                                              |
| `K10002` | `null-against-nullable-type-parameter-bounds-nothing`             | near-miss   | Null Against Nullable Type Parameter Bounds Nothing.                                                                                                                                                                                                                                 |
| `K10002` | `object-expression-implicit-return-types-are-flagged`             | fires       | Object Expression Implicit Return Types Are Flagged.                                                                                                                                                                                                                                 |
| `K10002` | `object-expression-member-nothing-body`                           | near-miss   | Object Expression Member Nothing Body.                                                                                                                                                                                                                                               |
| `K10002` | `override-throw-body-takes-the-overridden-return-type`            | near-miss   | Override Throw Body Takes The Overridden Return Type.                                                                                                                                                                                                                                |
| `K10002` | `recovery`                                                        | recovery    | A later independent initializer is checked after the reported error.                                                                                                                                                                                                                 |
| `K10002` | `throw-body`                                                      | fires       | Throw Body.                                                                                                                                                                                                                                                                          |
| `K10002` | `unknown-callee`                                                  | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                                                                                                                                 |
| `K10002` | `error-body`                                                      | fires       | An expression body calling error infers Nothing.                                                                                                                                                                                                                                     |
| `K10002` | `object-function-throw-body`                                      | fires       | An object member expression body throwing an exception infers Nothing.                                                                                                                                                                                                               |
| `K10002` | `todo-body`                                                       | fires       | An expression body calling TODO infers Nothing.                                                                                                                                                                                                                                      |
| `K10003` | `delegate-local-factory-expected-type`                            | `near-miss` | A lexical delegate factory supplies the expected result type, including member and top-level values that shadow classifiers.                                                                                                                                                         |
| `K10003` | -                                                                 | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                                                                                                                |
| `K10003` | `anonymous-object-inference-002`                                  | near-miss   | Anonymous object arguments can inform builder type parameters.                                                                                                                                                                                                                       |
| `K10003` | `anonymous-object-inference-003`                                  | near-miss   | Anonymous object arguments can inform builder type parameters.                                                                                                                                                                                                                       |
| `K10003` | `anonymous-object-inference-basic-basic`                          | near-miss   | Anonymous object arguments can inform builder type parameters.                                                                                                                                                                                                                       |
| `K10003` | `anonymous-object-inference-basic`                                | near-miss   | Anonymous object arguments can inform builder type parameters.                                                                                                                                                                                                                       |
| `K10003` | `anonymous-object-inference-recovery`                             | recovery    | The builder call is checked and the subsequent incompatible initializer still reports.                                                                                                                                                                                               |
| `K10003` | `binary-unconstrained`                                            | binary      | A compiled Kotlin generic member with no argument or expected type leaves its variable unconstrained.                                                                                                                                                                                |
| `K10003` | `joint-compound-vararg-evidence`                                  | fires       | A common type that does not constrain the nested generic arguments leaves both uninferred.                                                                                                                                                                                           |
| `K10003` | `argument-informs-variable`                                       | near-miss   | The argument to an identity function supplies its type.                                                                                                                                                                                                                              |
| `K10003` | `builder-inference-body-driven-002`                               | near-miss   | Builder Inference Body Driven 002.                                                                                                                                                                                                                                                   |
| `K10003` | `builder-inference-body-driven`                                   | near-miss   | Builder Inference Body Driven.                                                                                                                                                                                                                                                       |
| `K10003` | `builder-inference-multi-lambda-002`                              | fires       | Builder Inference Multi Lambda 002.                                                                                                                                                                                                                                                  |
| `K10003` | `builder-inference-multi-lambda-003`                              | fires       | Builder Inference Multi Lambda 003.                                                                                                                                                                                                                                                  |
| `K10003` | `builder-inference-multi-lambda-004`                              | fires       | Builder Inference Multi Lambda 004.                                                                                                                                                                                                                                                  |
| `K10003` | `builder-inference-multi-lambda`                                  | fires       | Builder Inference Multi Lambda.                                                                                                                                                                                                                                                      |
| `K10003` | `builder-inference-stub-receiver-escapes-002`                     | fires       | Builder Inference Stub Receiver Escapes 002.                                                                                                                                                                                                                                         |
| `K10003` | `built-in-arithmetic-follows-kotlin-promotion`                    | near-miss   | Built In Arithmetic Follows Kotlin Promotion.                                                                                                                                                                                                                                        |
| `K10003` | `callable-reference-postponed-atoms-are`                          | near-miss   | Callable Reference Postponed Atoms Are.                                                                                                                                                                                                                                              |
| `K10003` | `callable-references-adapt-to-the-expected-type`                  | near-miss   | Callable References Adapt To The Expected Type.                                                                                                                                                                                                                                      |
| `K10003` | `callable-references-have-their-functions-type`                   | near-miss   | Callable References Have Their Functions Type.                                                                                                                                                                                                                                       |
| `K10003` | `calls-of-function-values-take-their-return-type`                 | near-miss   | Calls Of Function Values Take Their Return Type.                                                                                                                                                                                                                                     |
| `K10003` | `cannot-infer-parameter-type`                                     | near-miss   | Cannot Infer Parameter Type.                                                                                                                                                                                                                                                         |
| `K10003` | `casts-to-an-unknown-type-are-of-unknown-type`                    | unknown     | Casts To An Unknown Type Are Of Unknown Type.                                                                                                                                                                                                                                        |
| `K10003` | `char-literal-in-script`                                          | near-miss   | Char Literal In Script.                                                                                                                                                                                                                                                              |
| `K10003` | `common-supertype-of-branches`                                    | near-miss   | Common Supertype Of Branches.                                                                                                                                                                                                                                                        |
| `K10003` | `contextual-integer-script`                                       | near-miss   | Contextual Integer Script.                                                                                                                                                                                                                                                           |
| `K10003` | `declared-result-expected`                                        | near-miss   | Declared Result Expected.                                                                                                                                                                                                                                                            |
| `K10003` | `discarded-builder-call-informed`                                 | near-miss   | A discarded builder call receives a bound from the lambda body; explicit returns, expression bodies and value-returning lambdas retain their result targets.                                                                                                                         |
| `K10003` | `discarded-unconstrained-builder-call`                            | fires       | A single unconstrained builder call is discarded in a function block, including its final statement and a local function body.                                                                                                                                                       |
| `K10003` | `expected-type-constrains-type-parameter`                         | near-miss   | Expected Type Constrains Type Parameter.                                                                                                                                                                                                                                             |
| `K10003` | `explicit-backing-field`                                          | near-miss   | Explicit Backing Field.                                                                                                                                                                                                                                                              |
| `K10003` | `explicit-call-type-arguments-are-flagged`                        | near-miss   | Explicit Call Type Arguments Are Flagged.                                                                                                                                                                                                                                            |
| `K10003` | `explicit-call-type-arguments-are`                                | near-miss   | Explicit Call Type Arguments Are.                                                                                                                                                                                                                                                    |
| `K10003` | `extension-wins-over-an-enclosing-member-on-a-receiver`           | near-miss   | Extension Wins Over An Enclosing Member On A Receiver.                                                                                                                                                                                                                               |
| `K10003` | `fully-qualified-static-members-are-typed`                        | near-miss   | Fully Qualified Static Members Are Typed.                                                                                                                                                                                                                                            |
| `K10003` | `function-without-a-return-type-gives-unit`                       | near-miss   | Function Without A Return Type Gives Unit.                                                                                                                                                                                                                                           |
| `K10003` | `generic-argument-call-widens`                                    | near-miss   | Generic Argument Call Widens.                                                                                                                                                                                                                                                        |
| `K10003` | `generic-function-result-substitution`                            | near-miss   | Generic Function Result Substitution.                                                                                                                                                                                                                                                |
| `K10003` | `generic-source-extension-receiver-informs`                       | near-miss   | Generic Source Extension Receiver Informs.                                                                                                                                                                                                                                           |
| `K10003` | `infer-builder-inference`                                         | near-miss   | Infer Builder Inference.                                                                                                                                                                                                                                                             |
| `K10003` | `pcla-constructor-argument`                                       | near-miss   | A selected constructor constrains the builder through an argument.                                                                                                                                                                                                                   |
| `K10003` | `pcla-cross-body-delegation`                                      | near-miss   | A local class super-constructor or member body constrains a captured open builder variable, including calls within nested local classes.                                                                                                                                             |
| `K10003` | `pcla-function-value-receiver`                                    | near-miss   | A function value supplies the expected type of the builder receiver.                                                                                                                                                                                                                 |
| `K10003` | `pcla-delegate-conventions`                                       | near-miss   | Selected delegate getter, setter and provider calls constrain an open initializer.                                                                                                                                                                                                   |
| `K10003` | `pcla-nested-collection-callbacks`                                | near-miss   | Collection callbacks preserve open inputs, and a nested collection builder receives its expected type from the enclosing builder's prior constraints.                                                                                                                                |
| `K10003` | `pcla-nested-compound-input`                                      | near-miss   | A nested callback selects the nominal input shape while its type arguments remain open to further enclosing-body constraints.                                                                                                                                                        |
| `K10003` | `pcla-typed-wildcard-extension-property`                          | near-miss   | A typed wildcard component and a selected extension property's concrete receiver constrain the open builder receiver.                                                                                                                                                                |
| `K10003` | `pcla-bound-callable-reference`                                   | near-miss   | A selected bound reference of the callback receiver contributes an ordinary contravariant input constraint.                                                                                                                                                                          |
| `K10003` | `pcla-uninformed-generic-base`                                    | fires       | An initializer with no expected type calls extensions whose receiver gives no constraint on the builder type parameter.                                                                                                                                                              |
| `K10003` | `projected-self-bound-member-inference`                           | near-miss   | A star-projected self-bounded receiver supplies the dependent bound of its generic member and the inferred result remains usable as a receiver.                                                                                                                                      |
| `K10003` | `infer-control-flow`                                              | near-miss   | Infer Control Flow.                                                                                                                                                                                                                                                                  |
| `K10003` | `infer-literals`                                                  | near-miss   | Infer Literals.                                                                                                                                                                                                                                                                      |
| `K10003` | `infer-loop-expressions`                                          | near-miss   | Infer Loop Expressions.                                                                                                                                                                                                                                                              |
| `K10003` | `infer-suspend-functions`                                         | near-miss   | Infer Suspend Functions.                                                                                                                                                                                                                                                             |
| `K10003` | `infer-when-expression`                                           | near-miss   | Infer When Expression.                                                                                                                                                                                                                                                               |
| `K10003` | `inference-cause-no-information`                                  | fires       | Inference Cause No Information.                                                                                                                                                                                                                                                      |
| `K10003` | `integer-literal-approximation-in-calls`                          | near-miss   | Integer Literal Approximation In Calls.                                                                                                                                                                                                                                              |
| `K10003` | `integer-literal-approximation-mismatch`                          | near-miss   | Integer Literal Approximation Mismatch.                                                                                                                                                                                                                                              |
| `K10003` | `invoked-value-takes-its-function-type-result`                    | near-miss   | Invoked Value Takes Its Function Type Result.                                                                                                                                                                                                                                        |
| `K10003` | `java-comparable-integer-literal`                                 | near-miss   | Java Comparable Integer Literal.                                                                                                                                                                                                                                                     |
| `K10003` | `java-generic-constructor-expected-type`                          | near-miss   | Java Generic Constructor Expected Type.                                                                                                                                                                                                                                              |
| `K10003` | `java-generic-nullable-result`                                    | near-miss   | Java Generic Nullable Result.                                                                                                                                                                                                                                                        |
| `K10003` | `java-reads-inferred-return-type-of-kotlin-expression-body`       | near-miss   | Java Reads Inferred Return Type Of Kotlin Expression Body.                                                                                                                                                                                                                           |
| `K10003` | `local-function-overloads-are-told-apart`                         | near-miss   | Local Function Overloads Are Told Apart.                                                                                                                                                                                                                                             |
| `K10003` | `multiple-builder-lambdas-builder-inference-multi-lambda-003`     | fires       | A single empty builder lambda in a discarded-result call leaves its type parameter unconstrained.                                                                                                                                                                                    |
| `K10003` | `multiple-builder-lambdas-builder-inference-multi-lambda`         | near-miss   | Multiple receiver lambdas participate in ordinary constraint solving.                                                                                                                                                                                                                |
| `K10003` | `multiple-builder-lambdas-recovery`                               | recovery    | The builder call is checked and the subsequent incompatible initializer still reports.                                                                                                                                                                                               |
| `K10003` | `nested-indexed-generic-call`                                     | near-miss   | Nested Indexed Generic Call.                                                                                                                                                                                                                                                         |
| `K10003` | `generic-factory-nested-lambda-targets`                           | near-miss   | A generic companion factory takes lambda input types from the enclosing member call, including through an implicit receiver.                                                                                                                                                         |
| `K10003` | `nested-partial-call-beside-lambda`                               | near-miss   | near miss: a partially completed nested call joined into phase-1 `UntilFirstLambda` supplies concrete types to a sibling lambda                                                                                                                                                      |
| `K10003` | `nested-partial-call-expected-type`                               | near-miss   | near miss: an expected type constrains both an enclosing call and its joined partially completed nested call                                                                                                                                                                         |
| `K10003` | `nested-partial-call-unconstrained`                               | fires       | an enclosing call and its joined partially completed nested call both report `K10003` when neither receives constraining bounds                                                                                                                                                      |
| `K10003` | `nested-partial-call-unknown-child`                               | near-miss   | near miss: a partially completed nested call whose own argument carries an unresolved `Error` suppresses `K10003`                                                                                                                                                                    |
| `K10003` | `nested-unknown-recovery`                                         | recovery    | Inference continues across joined partially completed calls.                                                                                                                                                                                                                         |
| `K10003` | `null-argument-informs-type-parameter`                            | near-miss   | Null Argument Informs Type Parameter.                                                                                                                                                                                                                                                |
| `K10003` | `nullable-any-bound-has-no-information`                           | fires       | Nullable Any Bound Has No Information.                                                                                                                                                                                                                                               |
| `K10003` | `nullable-argument-of-a-type-variable`                            | near-miss   | Nullable Argument Of A Type Variable.                                                                                                                                                                                                                                                |
| `K10003` | `one-uninformed-variable`                                         | fires       | One of two type parameters remains unconstrained.                                                                                                                                                                                                                                    |
| `K10003` | `operator-results-are-typed-from-their-functions`                 | near-miss   | Operator Results Are Typed From Their Functions.                                                                                                                                                                                                                                     |
| `K10003` | `ordinary-lambda-receiver-unconstrained`                          | fires       | An ordinary receiverless lambda supplies no constraint for the unused type parameter.                                                                                                                                                                                                |
| `K10003` | `partial-completion-nested-call`                                  | near-miss   | Partial Completion Nested Call.                                                                                                                                                                                                                                                      |
| `K10003` | `pending-arguments-take-the-chosen-candidate`                     | near-miss   | Pending Arguments Take The Chosen Candidate.                                                                                                                                                                                                                                         |
| `K10003` | `postponed-atom-failed-suspension`                                | fires       | Postponed Atom Failed Suspension.                                                                                                                                                                                                                                                    |
| `K10003` | `postponed-atom-object-argument-missing-member`                   | fires       | Postponed Atom Object Argument Missing Member.                                                                                                                                                                                                                                       |
| `K10003` | `postponed-atom-partial-instantiation`                            | fires       | Postponed Atom Partial Instantiation.                                                                                                                                                                                                                                                |
| `K10003` | `postponed-call-atoms-are`                                        | near-miss   | Postponed Call Atoms Are.                                                                                                                                                                                                                                                            |
| `K10003` | `postponed-call-atoms-no-information`                             | fires       | Postponed Call Atoms No Information.                                                                                                                                                                                                                                                 |
| `K10003` | `postponed-call-atoms-unresolved-member`                          | unknown     | Postponed Call Atoms Unresolved Member.                                                                                                                                                                                                                                              |
| `K10003` | `postponed-value-usage-003`                                       | near-miss   | Postponed values can be passed or returned while the enclosing constraints solve.                                                                                                                                                                                                    |
| `K10003` | `postponed-value-usage-basic-basic`                               | near-miss   | Postponed values can be passed or returned while the enclosing constraints solve.                                                                                                                                                                                                    |
| `K10003` | `postponed-value-usage-basic`                                     | near-miss   | Postponed values can be passed or returned while the enclosing constraints solve.                                                                                                                                                                                                    |
| `K10003` | `postponed-value-usage-recovery`                                  | recovery    | The builder call is checked and the subsequent incompatible initializer still reports.                                                                                                                                                                                               |
| `K10003` | `property-receiver-takes-no-expected-type`                        | near-miss   | Property Receiver Takes No Expected Type.                                                                                                                                                                                                                                            |
| `K10003` | `receiver-generic-call`                                           | fires       | A generic member call has no argument or expected result constraining its type parameter.                                                                                                                                                                                            |
| `K10003` | `recovery`                                                        | recovery    | A later independent initializer is checked after the reported error.                                                                                                                                                                                                                 |
| `K10003` | `safe-call-receiver-is-non-null`                                  | near-miss   | Safe Call Receiver Is Non Null.                                                                                                                                                                                                                                                      |
| `K10003` | `scalar-operands-take-extension-operators`                        | near-miss   | Scalar Operands Take Extension Operators.                                                                                                                                                                                                                                            |
| `K10003` | `sibling-methods-resolve-nested-type`                             | near-miss   | Sibling Methods Resolve Nested Type.                                                                                                                                                                                                                                                 |
| `K10003` | `suspend-library-function-type-receiver`                          | binary      | Suspend Library Function Type Receiver.                                                                                                                                                                                                                                              |
| `K10003` | `targeted-generic-overload-probe`                                 | near-miss   | Targeted Generic Overload Probe.                                                                                                                                                                                                                                                     |
| `K10003` | `unconstrained-result`                                            | fires       | A generic no-argument call supplies no information about its result.                                                                                                                                                                                                                 |
| `K10003` | `unknown-argument`                                                | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                                                                                                                                 |
| `K10003` | `unknown-types-report-no-missing-information`                     | unknown     | Unknown Types Report No Missing Information.                                                                                                                                                                                                                                         |
| `K10003` | `unread-constraint`                                               | unknown     | Unread Constraint.                                                                                                                                                                                                                                                                   |
| `K10003` | `values-are-called-through-their-invoke`                          | near-miss   | Values Are Called Through Their Invoke.                                                                                                                                                                                                                                              |
| `K10003` | `invoked-value-parameter`                                         | near-miss   | The parameter of a called value's `invoke` or function type informs a generic argument and the branches of one                                                                                                                                                                       |
| `K10003` | `invoked-value-unconstrained`                                     | fires       | A value's generic `invoke` and its generic argument both report `K10003` when neither says what the other's variable is                                                                                                                                                              |
| `K10003` | `supertype-delegate`                                              | near-miss   | The interface gives a generic call after `by` its type arguments.                                                                                                                                                                                                                    |
| `K10003` | `builder-call-names-no-variable`                                  | fires       | a builder lambda whose only call names no type argument of the builder; near miss: a generic member, member extension or builder extension bounds the variable                                                                                                                       |
| `K10003` | `unknown-argument-beside-overload`                                | near-miss   | an argument of unknown type fits an overload whose type parameter nothing names; the same overload with known arguments fires                                                                                                                                                        |
| `K10003` | `unknown-function-value-argument`                                 | near-miss   | an argument whose function type names an unresolved class; the same call with a known function type or a function literal fires                                                                                                                                                      |
| `K10003` | `lambda-decides-the-receiver-of-another`                          | near-miss   | a named lambda written before the lambda that decides its receiver                                                                                                                                                                                                                   |
| `K10003` | `non-null-part-of-parameter`                                      | near-miss   | a parameter of type `X<T & Any>` is the only evidence for `T`                                                                                                                                                                                                                        |
| `K10003` | `branch-pair-empty-list`                                          | near-miss   | A sibling Pair branch constrains an empty list element type.                                                                                                                                                                                                                         |
| `K10003` | `branch-open-type-argument`                                       | near-miss   | The joined branch argument retains the known type.                                                                                                                                                                                                                                   |
| `K10003` | `receiver-invoked-value`                                          | near-miss   | A smart-cast receiver property supplies the generic call argument type.                                                                                                                                                                                                              |
| `K10003` | `zero-argument-invoked-value`                                     | near-miss   | A zero-argument callable value leaves the applicable function to constrain the generic argument.                                                                                                                                                                                     |
| `K10003` | `nullable-postponed-receiver-sam-bounds`                          | near-miss   | Nullable receiver and SAM bounds constrain generic call results.                                                                                                                                                                                                                     |
| `K10003` | `nested-criteria-comparable-inference`                            | near-miss   | Nested Java criteria calls infer comparable path types from the overloaded comparison target.                                                                                                                                                                                        |
| `K10003` | `contextual-generic-constructor-argument`                         | near-miss   | The expected type of a member extension or companion function argument determines the generic constructor type arguments.                                                                                                                                                            |
| `K10003` | `ordinary-comparable-bound-does-not-inform`                       | fires       | A constructor with a recursive Comparable bound receives no inference information from the bound alone.                                                                                                                                                                              |
| `K10003` | `projected-nonrecursive-receiver-bound`                           | fires       | A member type parameter bounded by the receiver class parameter remains uninformed for concrete and star-projected receivers.                                                                                                                                                        |
| `K10003` | `standalone-branch-completion`                                    | near-miss   | An if or Elvis sibling supplies a type argument to a generic call before standalone branch completion.                                                                                                                                                                               |
| `K10003` | `uninformed-recursive-class-type-parameter`                       | near-miss   | A recursive class constructor receives its type argument through the dependent extension receiver.                                                                                                                                                                                   |
| `K10003` | `unit-contextual-completion`                                      | near-miss   | Unit-bounded callbacks, nested Unit targets and bare returns constrain generic result calls.                                                                                                                                                                                         |
| `K10003` | `operator-assignment-value-targets`                               | near-miss   | The selected compound-assignment operator supplies the expected result type of a generic value call.                                                                                                                                                                                 |
| `K10004` | -                                                                 | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                                                                                                                |
| `K10004` | `annotated-lambda`                                                | near-miss   | near miss: an annotated lambda gives a source or library function its type arguments                                                                                                                                                                                                 |
| `K10004` | `chained-bounds-consistent`                                       | near-miss   | Chained Bounds Consistent.                                                                                                                                                                                                                                                           |
| `K10004` | `chained-bounds-contradiction`                                    | fires       | Chained Bounds Contradiction.                                                                                                                                                                                                                                                        |
| `K10004` | `consistent-invariant-arguments`                                  | near-miss   | Two invariant arguments supply the same type.                                                                                                                                                                                                                                        |
| `K10004` | `contravariant-direction-resolves-from-upper-bounds`              | near-miss   | Contravariant Direction Resolves From Upper Bounds.                                                                                                                                                                                                                                  |
| `K10004` | `cyclic-sibling-bounds-fork`                                      | fires       | cyclic sibling type-parameter bounds terminate without stack overflow and report `K10004`                                                                                                                                                                                            |
| `K10004` | `declared-in-variance-infers-common-subtype`                      | near-miss   | Declared In Variance Infers Common Subtype.                                                                                                                                                                                                                                          |
| `K10004` | `declared-out-variance-infers-common-supertype`                   | near-miss   | Declared Out Variance Infers Common Supertype.                                                                                                                                                                                                                                       |
| `K10004` | `declared-variance-contradiction`                                 | fires       | Declared Variance Contradiction.                                                                                                                                                                                                                                                     |
| `K10004` | `declared-variance-of-java-list-results-infers-common-supertype`  | near-miss   | Declared Variance Of Java List Results Infers Common Supertype.                                                                                                                                                                                                                      |
| `K10004` | `declared-variance-of-mapped-collections-infers-common-supertype` | near-miss   | Declared Variance Of Mapped Collections Infers Common Supertype.                                                                                                                                                                                                                     |
| `K10004` | `fork-point-intersection-call`                                    | near-miss   | Fork Point Intersection Call.                                                                                                                                                                                                                                                        |
| `K10004` | `fork-point-intersection-clean`                                   | near-miss   | near miss: a smart-cast intersection fork resolves cleanly with or without a disambiguating argument                                                                                                                                                                                 |
| `K10004` | `inconsistent-invariant-arguments`                                | fires       | Two invariant arguments require different type arguments.                                                                                                                                                                                                                            |
| `K10004` | `inference-cause-incompatible-bounds`                             | fires       | Inference Cause Incompatible Bounds.                                                                                                                                                                                                                                                 |
| `K10004` | `binary-incompatible`                                             | binary      | Invariant arguments of a compiled Kotlin generic member give its variable conflicting bounds.                                                                                                                                                                                        |
| `K10004` | `java-generic-binary-overload-fallback`                           | binary      | Java Generic Binary Overload Fallback.                                                                                                                                                                                                                                               |
| `K10004` | `java-generic-null-fallback`                                      | fires       | Java Generic Null Fallback.                                                                                                                                                                                                                                                          |
| `K10004` | `java-generic-target-fallback-mismatch`                           | near-miss   | Java Generic Target Fallback Mismatch.                                                                                                                                                                                                                                               |
| `K10004` | `literals-beside-a-reference-take-its-parameter-type`             | fires       | Literals Beside A Reference Take Its Parameter Type.                                                                                                                                                                                                                                 |
| `K10004` | `nullable-chained-bounds-consistent`                              | near-miss   | Nullable Chained Bounds Consistent.                                                                                                                                                                                                                                                  |
| `K10004` | `nullable-chained-bounds-contradiction`                           | fires       | Nullable Chained Bounds Contradiction.                                                                                                                                                                                                                                               |
| `K10004` | `one-of-two-variables-inconsistent`                               | fires       | One of two inferred variables receives inconsistent invariant arguments.                                                                                                                                                                                                             |
| `K10004` | `platform-generic-fallback`                                       | near-miss   | near miss: nullable platform arguments constrained by invariant keys, rigid variables, or a target and other evidence                                                                                                                                                                |
| `K10004` | `postponed-atom-covariant-and-receiver-are`                       | near-miss   | Postponed Atom Covariant And Receiver Are.                                                                                                                                                                                                                                           |
| `K10004` | `projected-argument-at-declared-variance-infers-its-argument`     | near-miss   | Projected Argument At Declared Variance Infers Its Argument.                                                                                                                                                                                                                         |
| `K10004` | `recovery`                                                        | recovery    | A later independent initializer is checked after the reported error.                                                                                                                                                                                                                 |
| `K10004` | `safe-call-forwarded-bound`                                       | near-miss   | near miss: a safe call that forwards a callback over the caller's bounded type parameter, declared in a common source set                                                                                                                                                            |
| `K10004` | `consistent-bounds-across-mapped-calls`                           | near-miss   | Receiver and callback constraints agree in chained mappings, infix calls, smart-cast updates and a generic function alias loader.                                                                                                                                                    |
| `K10004` | `safe-call-invariant-disagreement`                                | fires       | a safe call whose two invariant arguments name different type parameters of the caller                                                                                                                                                                                               |
| `K10004` | `three-invariant-arguments`                                       | fires       | Three invariant arguments demand inconsistent instantiations.                                                                                                                                                                                                                        |
| `K10004` | `unknown-argument`                                                | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                                                                                                                                 |
| `K10004` | `joined-captured-arguments-distinct`                              | fires       | two distinct joined calls capturing identical projected classes mint separate capture identities and contradict an enclosing invariant parameter                                                                                                                                     |
| `K10004` | `bound-names-type-parameter`                                      | near-miss   | a type parameter bounded by a generic class of another one, fixed by a lambda's result                                                                                                                                                                                               |
| `K10004` | `pcla-unit-bound-callback-result`                                 | near-miss   | A lambda's normal tail is coerced to Unit when its open return variable has a non-null Unit upper or equality bound.                                                                                                                                                                 |
| `K10004` | `lambda-return-overload-integer-context`                          | near-miss   | An annotated callback-result overload receives the selected signed or unsigned integer type of an untyped literal result, including when nested in a generic argument.                                                                                                               |
| `K10004` | `pcla-nested-revisable-callback-result`                           | near-miss   | A nested returned lambda receives its function-shaped expected type while the enclosing variables remain open.                                                                                                                                                                       |
| `K10004` | `inferred-sam-constructor-function-value`                         | fires       | A generic method call has incompatible input constraints from its receiver and the inferred functional-interface constructor result. The selected generic recovery candidate's joined inference reports the contradiction; kotlinc reports `NONE_APPLICABLE` for the enclosing call. |
| `K10004` | `binary-compiler-companion-registration-type`                     | fires       | A generic member extension reaches a binary companion descriptor through its superclass, fixing the extension type that an incompatible value argument contradicts.                                                                                                                  |
| `K10004` | `forkhandles-bounds`                                              | near-miss   | Generic list overloads accept a nullable container bound and an outbound mapping whose value unwraps that container safely.                                                                                                                                                          |
| `K10005` | -                                                                 | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                                                                                                                |
| `K10005` | `argument-outside-class-bound`                                    | fires       | An unrelated class argument violates the class bound.                                                                                                                                                                                                                                |
| `K10005` | `argument-within-class-bound`                                     | near-miss   | A subclass argument satisfies the class bound.                                                                                                                                                                                                                                       |
| `K10005` | `binary-bound`                                                    | binary      | An inferred argument violates a method bound read from a compiled Kotlin declaration.                                                                                                                                                                                                |
| `K10005` | `bound-rewritten-from-informed-variable`                          | near-miss   | Bound Rewritten From Informed Variable.                                                                                                                                                                                                                                              |
| `K10005` | `bounded-type-parameter-receiver-infers`                          | near-miss   | Bounded Type Parameter Receiver Infers.                                                                                                                                                                                                                                              |
| `K10005` | `expected-result-outside-bound`                                   | fires       | Expected result context does not repair an argument outside its bound.                                                                                                                                                                                                               |
| `K10005` | `generic-bound-failure-beside-other-arity`                        | fires       | Generic Bound Failure Beside Other Arity.                                                                                                                                                                                                                                            |
| `K10005` | `inference-cause-violates-bounds`                                 | fires       | Inference Cause Violates Bounds.                                                                                                                                                                                                                                                     |
| `K10005` | `interface-bound`                                                 | fires       | An argument does not implement the required interface.                                                                                                                                                                                                                               |
| `K10005` | `nested-partial-call-satisfies-bound`                             | near-miss   | near miss: a partially completed nested call whose jointly inferred type satisfies the enclosing call's declared upper bound                                                                                                                                                         |
| `K10005` | `nested-bounded-callback-vararg`                                  | near-miss   | Nested generic callbacks satisfy a variable-arity extension bound with concrete and generic receivers across source modules.                                                                                                                                                         |
| `K10005` | `nested-partial-call-unknown-child`                               | near-miss   | near miss: a partially completed nested call whose own argument carries an unresolved `Error` suppresses `K10005`                                                                                                                                                                    |
| `K10005` | `nested-partial-call-violates-bound`                              | fires       | a partially completed nested call whose jointly inferred type violates the enclosing call's declared upper bound reports `K10005`                                                                                                                                                    |
| `K10005` | `nested-unknown-recovery`                                         | recovery    | Inference continues after a joined nested call violates its bound.                                                                                                                                                                                                                   |
| `K10005` | `nullable-any-bound-informed-by-argument`                         | near-miss   | Nullable Any Bound Informed By Argument.                                                                                                                                                                                                                                             |
| `K10005` | `numeric-comparable-bounds-are`                                   | near-miss   | Numeric Comparable Bounds Are.                                                                                                                                                                                                                                                       |
| `K10005` | `object-expression-generic-method-bound`                          | fires       | a generic method declared on an anonymous object expression rejects an argument outside its declared upper bound while valid object overloads, local generic extension properties and nested object expressions in generic getters stay clean                                        |
| `K10005` | `safe-call-outside-bound`                                         | fires       | a safe call whose invariant argument names a type parameter outside the callee's declared upper bound                                                                                                                                                                                |
| `K10005` | `self-bounded-supertype-arguments-are`                            | near-miss   | Self Bounded Supertype Arguments Are.                                                                                                                                                                                                                                                |
| `K10005` | `self-bounded-type-parameter`                                     | near-miss   | Self Bounded Type Parameter.                                                                                                                                                                                                                                                         |
| `K10005` | `unknown-argument`                                                | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                                                                                                                                 |
| `K10005` | `vararg-providers-in-overloaded-call`                             | near-miss   | Vararg Providers In Overloaded Call.                                                                                                                                                                                                                                                 |
| `K10005` | `vararg-providers-outside-the-bound-are-flagged`                  | fires       | Vararg Providers Outside The Bound Are Flagged.                                                                                                                                                                                                                                      |
| `K10005` | `binary-bound-violated`                                           | binary      | a captured type violating a binary standard-library bound (`Comparable<T>`) reports `K10005` once                                                                                                                                                                                    |
| `K10005` | `captured-type-violates-bound`                                    | fires       | a call through a star-projected or contravariantly projected argument whose captured type violates the declared bound reports `K10005` once                                                                                                                                          |
| `K10005` | `distinct-parameters-reported-once-each`                          | fires       | distinct violating type parameters of one call each report `K10005` once                                                                                                                                                                                                             |
| `K10005` | `multi-bound-reported-once`                                       | fires       | a solved type argument violating multiple declared bounds on the same type parameter reports `K10005` once                                                                                                                                                                           |
| `K10005` | `nullable-multi-bound-violates-any`                               | fires       | an all-nullable multi-bound intersection capture (`I1? & I2?`) passed to a non-null `T : Any` bound reports `K10005` once                                                                                                                                                            |
| `K10005` | `nullable-top-capture-violates-any`                               | fires       | a star-projected capture with nullable `Any?` upper bound passed to a non-null `T : Any` bound reports `K10005` once                                                                                                                                                                 |
| `K10005` | `recursive-self-bound-lub-violated`                               | fires       | a solved LUB type argument that violates its own recursive covariant self-bound reports `K10005` once                                                                                                                                                                                |
| `K10005` | `star-projected-receiver-satisfies-bound`                         | near-miss   | near miss: a call through a star-projected receiver, nested contravariant `Key<in Box<V>>`, mixed multi-bound, or binary bound is clean                                                                                                                                              |
| `K10005` | `captured-receiver-nullable-projection`                           | near-miss   | A captured nullable receiver projection satisfies the non-null extension result bound.                                                                                                                                                                                               |
| `K10005` | `non-null-part-of-parameter`                                      | near-miss   | a parameter of type `X<T & Any>` fixes `T` for a bound that a following call checks                                                                                                                                                                                                  |
| `K10005` | `bound-names-type-parameter`                                      | near-miss   | a type parameter bounded by a generic class of another one, fixed by a lambda's result                                                                                                                                                                                               |
| `K10005` | `nullable-lambda-result`                                          | near-miss   | a lambda that returns null, or a nullable or Java value, where `T?` is expected                                                                                                                                                                                                      |
| `K10005` | `forkhandles-invalid`                                             | fires       | A non-comparable value fails the inferred recursive `Comparable<T>` bound of a validator factory.                                                                                                                                                                                    |
| `K10005` | `forkhandles-validator`                                           | near-miss   | Two factories with a recursive `Comparable<T>` bound compose their nullable function-type validators.                                                                                                                                                                                |
| `K10005` | `unit-contextual-completion`                                      | near-miss   | A Unit-bounded callback coerces its result to Unit, satisfying the declared bound.                                                                                                                                                                                                   |
| `K10006` | -                                                                 | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                                                                                                                |
| `K10006` | `classpath-suspend-lambda-receivers-are`                          | binary      | Classpath Suspend Lambda Receivers Are.                                                                                                                                                                                                                                              |
| `K10006` | `constructor-lambda-of-generic-class`                             | near-miss   | Constructor Lambda Of Generic Class.                                                                                                                                                                                                                                                 |
| `K10006` | `deferred-lambda-sam-branch`                                      | fires       | Deferred Lambda Sam Branch.                                                                                                                                                                                                                                                          |
| `K10006` | `destructuring-lambda-components-are-typed`                       | near-miss   | Destructuring Lambda Components Are Typed.                                                                                                                                                                                                                                           |
| `K10006` | `destructuring-lambda-components-mismatch`                        | near-miss   | Destructuring Lambda Components Mismatch.                                                                                                                                                                                                                                            |
| `K10006` | `expected-type-of-constructor-lambda`                             | near-miss   | Expected Type Of Constructor Lambda.                                                                                                                                                                                                                                                 |
| `K10006` | `function-parameter-overload`                                     | near-miss   | Function Parameter Overload.                                                                                                                                                                                                                                                         |
| `K10006` | `function-type-overload-beats-a-vararg-of-a-fun-interface`        | fires       | Function Type Overload Beats A Vararg Of A Fun Interface.                                                                                                                                                                                                                            |
| `K10006` | `function-value-types-its-callbacks`                              | near-miss   | Function Value Types Its Callbacks.                                                                                                                                                                                                                                                  |
| `K10006` | `implicit-it-lambda-in-typed-local`                               | near-miss   | Implicit It Lambda In Typed Local.                                                                                                                                                                                                                                                   |
| `K10006` | `infer-scope-functions`                                           | near-miss   | Infer Scope Functions.                                                                                                                                                                                                                                                               |
| `K10006` | `invoke-operator-types-its-lambda-arguments`                      | near-miss   | Invoke Operator Types Its Lambda Arguments.                                                                                                                                                                                                                                          |
| `K10006` | `lambda-before-selection-takes-target-inputs`                     | near-miss   | Lambda Before Selection Takes Target Inputs.                                                                                                                                                                                                                                         |
| `K10006` | `lambda-in-nested-call-takes-outer-target`                        | near-miss   | Lambda In Nested Call Takes Outer Target.                                                                                                                                                                                                                                            |
| `K10006` | `generic-factory-nested-lambda-targets`                           | near-miss   | A generic companion factory takes lambda input types from the enclosing member call, including through an implicit receiver.                                                                                                                                                         |
| `K10006` | `lambda-operands-take-the-operators-parameter-types`              | near-miss   | Lambda Operands Take The Operators Parameter Types.                                                                                                                                                                                                                                  |
| `K10006` | `lambda-receivers-and-implicit-parameter`                         | near-miss   | Lambda Receivers And Implicit Parameter.                                                                                                                                                                                                                                             |
| `K10006` | `lambdas-beside-literals-and-invokes-are-typed`                   | near-miss   | Lambdas Beside Literals And Invokes Are Typed.                                                                                                                                                                                                                                       |
| `K10006` | `mapped-overloaded-trailing-lambda`                               | near-miss   | Mapped Overloaded Trailing Lambda.                                                                                                                                                                                                                                                   |
| `K10006` | `member-receiver-function-types-the-lambda-parameter`             | fires       | Member Receiver Function Types The Lambda Parameter.                                                                                                                                                                                                                                 |
| `K10006` | `operator-callbacks-take-operator-targets`                        | near-miss   | Operator Callbacks Take Operator Targets.                                                                                                                                                                                                                                            |
| `K10006` | `ordinary-extension-lambda-receiver`                              | near-miss   | Ordinary Extension Lambda Receiver.                                                                                                                                                                                                                                                  |
| `K10006` | `ordinary-lambda-receiver-binding`                                | near-miss   | An ordinary lambda with a written type argument resolves its bare call in lexical scope.                                                                                                                                                                                             |
| `K10006` | `postponed-atom-receiver-missing-member`                          | unknown     | Postponed Atom Receiver Missing Member.                                                                                                                                                                                                                                              |
| `K10006` | `qualified-generic-constructor-lambda`                            | near-miss   | Qualified Generic Constructor Lambda.                                                                                                                                                                                                                                                |
| `K10006` | `recovery`                                                        | recovery    | A later independent initializer is checked after the reported error.                                                                                                                                                                                                                 |
| `K10006` | `sam-constructor-lambdas-take-the-interfaces-parameters`          | near-miss   | Sam Constructor Lambdas Take The Interfaces Parameters.                                                                                                                                                                                                                              |
| `K10006` | `scope-function-receiver-and-it-chain`                            | near-miss   | Scope Function Receiver And It Chain.                                                                                                                                                                                                                                                |
| `K10006` | `trailing-lambda-after-arguments-infers-return-type`              | near-miss   | Trailing Lambda After Arguments Infers Return Type.                                                                                                                                                                                                                                  |
| `K10006` | `untyped-local-lambda`                                            | fires       | A local lambda has no declared or expected parameter type.                                                                                                                                                                                                                           |
| `K10006` | `untyped-member-lambda`                                           | fires       | A local lambda inside a member has no parameter type.                                                                                                                                                                                                                                |
| `K10006` | `untyped-multiple-lambda-parameters`                              | fires       | Two untyped lambda parameters have no expected function type.                                                                                                                                                                                                                        |
| `K10006` | `cannot-infer-sam-branch-param`                                   | fires       | An untyped lambda in a SAM branch has no inferable parameter type.                                                                                                                                                                                                                   |
| `K10006` | `cannot-infer-sam-elvis-param`                                    | fires       | An untyped lambda in an Elvis operand has no inferable parameter type.                                                                                                                                                                                                               |
| `K10006` | `cannot-infer-sam-wrong-arity-param`                              | fires       | An incompatible SAM arity leaves the lambda parameter unconstrained.                                                                                                                                                                                                                 |
| `K10006` | `implicitly-typed-lambda-to-interface-without-fun`                | fires       | An ordinary Kotlin interface provides no SAM parameter type.                                                                                                                                                                                                                         |
| `K10006` | `implicitly-typed-lambda-to-java-non-sam-interface`               | fires       | A non-SAM Java interface provides no lambda parameter type.                                                                                                                                                                                                                          |
| `K10006` | `nothing-gives-the-parameter-a-type`                              | fires       | No argument or expected type supplies the lambda parameter type.                                                                                                                                                                                                                     |
| `K10006` | `star-projected-for-each-untyped-lambda`                          | fires       | A star-projected List supplies the first lambda input but a standalone untyped lambda reports.                                                                                                                                                                                       |
| `K10006` | `star-projected-for-each`                                         | near-miss   | A star-projected List supplies the lambda parameter as Any?.                                                                                                                                                                                                                         |
| `K10006` | `nearest-invoked-value`                                           | near-miss   | The nearest callable value supplies the lambda parameter type.                                                                                                                                                                                                                       |
| `K10006` | `java-sam-competing-object-overloads`                             | fires       | Competing Java SAM and Object overloads leave a lambda parameter unconstrained.                                                                                                                                                                                                      |
| `K10006` | `java-sam-bounded-type-parameter`                                 | near-miss   | Java SAM methods on a bounded type parameter type their lambda parameters.                                                                                                                                                                                                           |
| `K10006` | `kotlin-callback-competing-any`                                   | near-miss   | A Kotlin callback overload supplies the lambda parameter type beside Any.                                                                                                                                                                                                            |
| `K10006` | `member-overloads-across-bounds`                                  | near-miss   | Overloads from unrelated bounds retain the applicable lambda parameter type.                                                                                                                                                                                                         |
| `K10006` | `forkhandles-overloadedinfix`                                     | near-miss   | The successful callback overload of a generic infix extension gets its parameter type from either receiver type argument.                                                                                                                                                            |
| `K10006` | `pcla-parameter-input`                                            | near-miss   | A compound callback input remains open while calls in the body constrain its argument.                                                                                                                                                                                               |
| `K10006` | `extension-lambda-receiver-parameter`                             | near-miss   | An extension-function target supplies explicitly listed receiver and ordinary lambda parameter types.                                                                                                                                                                                |
| `K10006` | `operator-assignment-value-targets`                               | near-miss   | The selected indexed-write operator types explicit and implicit lambda value parameters.                                                                                                                                                                                             |
| `K10008` | `pcla-unfixed-explicit-receiver`                                  | fires       | Member, extension, callable-reference, property and operator access on an unfixed explicit receiver, including written iteration and updates.                                                                                                                                        |
| `K10008` | `pcla-fixed-or-non-receiver`                                      | near-miss   | Fixed receiver accesses, implicit iteration and ordinary value uses of an open variable.                                                                                                                                                                                             |
| `K10008` | `pcla-recovery`                                                   | recovery    | After a report, a later constraint fixes the receiver and its members resolve.                                                                                                                                                                                                       |
| `K10008` | -                                                                 | gate        | The rule applies at all supported Kotlin levels.                                                                                                                                                                                                                                     |
| `K10008` | `pcla-binary-member`                                              | binary      | `toString` resolves through the standard library receiver bound.                                                                                                                                                                                                                     |
| `K10008` | `pcla-unknown-member`                                             | unknown     | An unknown member has no selected callable.                                                                                                                                                                                                                                          |

## Failure paths

- `K10001`: types every call to a function on the cycle as
  `TypeKind::Error`, and reports at each recorded expression that
  reaches the cycle.
- `K10002`: uses the declared type if present, otherwise
  `TypeKind::Error`.
- `K10003`, `K10004`: pin the offending variable to `TypeKind::Error`
  while remaining variables keep solving; lower-bound LUB recovery
  remains for constrained variables.
- `K10005`: clamps the inferred type to the declared bound.
- `K10006`: types the parameter as `TypeKind::Error` (rather than
  falling back to `Object` or `Any`) and continues checking the lambda
  body best effort.
- `K10008`: retain the selected expression type and continue
  incorporating the builder body constraints.
