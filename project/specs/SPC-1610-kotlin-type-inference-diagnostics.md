---
id: SPC-1610
artifact: spec
status: live
revised: 2026-12-29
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

- **Descriptors in `kind.rs`:** 9 (`K10001`–`K10009`), all `Error`, all
  actively emitted, all with `Counterpart::Kotlinc`, with gold fixtures
  under `tests/diagnostics/kotlin/10-type-inference/`.
- **Emitting crate:** `vlie-infer`:
- `lib.rs` (`implicit_return_type_diagnostics`): `K10001`, `K10002`.
- `walk/call.rs` (consuming `walk/solve.rs` and `infer/kotlin.rs`):
  `K10003`–`K10005`, `K10007`–`K10009`.
- `walk/entry.rs` (`report_unresolved_deferred_params`): `K10006`.

## Scope

Theme `10` covers Kotlin constraint-solver failures: a type parameter
nothing constrains, incompatible inference bounds, an inferred type
violating a declared bound, a lambda parameter with no inferable type,
an implicit return type that depends on itself or resolves to `Nothing`,
and builder-inference restrictions. All nine descriptors (`K10001`
through `K10009`) are actively emitted, with body-driven PCLA solving
for source builders.

## Boundary

- Every code is a model by-product of `vlie-infer`; the poison is
  `TypeKind::Error` on the unfixed variable so the rest of the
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

- For a builder-shaped lambda argument's unresolved type parameter, the
  walk mints an inference variable `TypeKind::InferVar` with flavor
  `InferVarFlavour::BuilderReceiver`, decided by the structural
  predicate `builder_lambda_args_for` in `vlie_infer::walk::call`.
- Receiver binding: `InferenceContext::lambda_receiver_scopes` maps a
  lambda body's scope to its extension-function-type receiver, populated
  once per lambda by `walk::func::bind_lambda_implicit_scope` (shared by
  `schedule_lambda` and `infer_lambda_deferred`) from the lambda's
  expected or unified type (receivers are not stored on
  `vlie_hir::Expr::Lambda` because the expected type is known only
  during inference after HIR lowering); `Expr::This`, `this@label`, bare
  property paths (`infer_path`), and bare calls (`walk/bare_call.rs`) in
  that body ask the receivers of the literals around them, innermost
  first, before the members of the enclosing classes.
- Ordering and resolution scope: `resolve_call_targets` detects a
  builder-shaped lambda parameter from the call's syntax before
  arguments are inferred and substitutes the `BuilderReceiver` variable
  into its receiver position; `mint_postponed_var_id` derives a
  deterministic variable ID from the call expression and type-parameter
  index. `resolve_call_targets` resolves same-file top-level functions
  and receiver or enclosing-class members (not imported or stdlib
  classpath facades such as `buildList` or `buildMap`), and
  `resolve_generic_method` skips `K10003`–`K10009` for bytecode callees.
- Constraint recording and fixup invariant: `lookup_method_as_declared`
  / `type_selected_member` substitutes a matched method's declared
  parameter types through the receiver's type arguments, and
  `extract_postponed_bindings` records `(id, actual_arg_type)` into
  `InferenceContext::postponed_bindings`, which `resolve_generic_method`
  passes as lower bounds into `walk::solve::solve_kotlin_call`. A
  same-file or receiver-member source builder infers its type argument
  from receiver calls inside the lambda body with no diagnostic.
  `InferenceContext::fixup` runs `substitute_solved_infer_vars`
  unconditionally throughout compound types, including definitely
  non-null intersections, so any unsolved `BuilderReceiver` variable
  becomes `TypeKind::Error` and never escapes into `InferenceResult`.
- Expected-context gate: `resolve_generic_method` checks `K10003` and
  `K10007`–`K10009` only when there is no expected-type frame. Typed
  initializers, expression bodies and `return` values with a declared
  target give their calls a frame. Uninformed variables of an open
  nested call are diagnosed after the enclosing completion can inform
  them.
- Reversal conditions: revisit the `BuilderReceiver` `InferVar` model if
  a fixture or corpus case shows a `BuilderReceiver` variable leaking
  unsolved past fixup or diverging from `kotlinc`'s builder-inference
  trigger, or if Kotlin adopts a non-postponed builder-inference model.

## Behaviour

Every descriptor in this theme has severity `Error`, is emitted by
`vlie-infer`, and carries `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Descriptor                                | Level | Counterpart                                                                            | Stage     | Status  |
| -------- | ----------------------------------------- | ----- | -------------------------------------------------------------------------------------- | --------- | ------- |
| `K10001` | `KRecursionInImplicitTypes`               | Error | `kotlinc["TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM", "RECURSION_IN_IMPLICIT_TYPES"]` | Inference | Emitted |
| `K10002` | `KImplicitNothingType`                    | Error | `kotlinc["IMPLICIT_NOTHING_RETURN_TYPE", "IMPLICIT_NOTHING_PROPERTY_TYPE"]`            | Inference | Emitted |
| `K10003` | `KNoInformationForTypeParameter`          | Error | `kotlinc["CANNOT_INFER_PARAMETER_TYPE"]`                                               | Inference | Emitted |
| `K10004` | `KIncompatibleInferenceBounds`            | Error | `kotlinc["INFERENCE_ERROR", "NEW_INFERENCE_ERROR"]`                                    | Inference | Emitted |
| `K10005` | `KInferredTypeViolatesBounds`             | Error | `kotlinc["INFERENCE_ERROR", "NEW_INFERENCE_ERROR"]`                                    | Inference | Emitted |
| `K10006` | `KCannotInferParameterType`               | Error | `kotlinc["CANNOT_INFER_VALUE_PARAMETER_TYPE"]`                                         | Inference | Emitted |
| `K10007` | `KBuilderInferenceMultiLambdaRestriction` | Error | `kotlinc["BUILDER_INFERENCE_MULTI_LAMBDA_RESTRICTION"]`                                | Inference | Emitted |
| `K10008` | `KBuilderInferenceStubReceiverEscapes`    | Error | `kotlinc["BUILDER_INFERENCE_STUB_RECEIVER"]`                                           | Inference | Emitted |
| `K10009` | `KBuilderInferenceAnonymousType`          | Error | `kotlinc["AMBIGUOUS_ANONYMOUS_TYPE_INFERRED"]`                                         | Inference | Emitted |

When the constraint solver cannot fix a type variable of a Kotlin
generic call, the analyzer reports an inference error whose code
distinguishes the cause: no constraining information (`K10003`),
conflicting constraints (`K10004`), or a declared upper-bound violation
(`K10005`), without flagging generic calls that infer cleanly
(REQ-8499).

### K10001 RecursionInImplicitTypes

- Trigger: `implicit_return_type_diagnostics`
  (`crates/vlie-infer/src/lib.rs`) finds a Kotlin expression-bodied
  function with an omitted return type whose `fn_inferred_return_type`
  is `None`, because the function reaches its own implicit return type,
  by calling itself or through a cycle of other implicit-return
  functions. It reports at the declaration's body range, once for each
  function of the cycle. An explicit return type breaks the dependency.
  (REQ-6051)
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
- Emission: inference (`crates/vlie-infer/src/lib.rs`); FIR
  `TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM`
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
  it. (REQ-6052)
- Message:
  `"Implicit 'Nothing' type inferred. Declare an explicit type to make the intent clear."`
- Emission: inference (`crates/vlie-infer/src/lib.rs`); FIR
  `IMPLICIT_NOTHING_RETURN_TYPE`.

### K10003 NoInformationForTypeParameter

- Trigger: `resolve_generic_method`
  (`crates/vlie-infer/src/walk/call.rs`) finds a type parameter with
  `sol.informed[i] == false` (no information from call arguments or the
  expected return type) and no expected-type frame
  (`ctx.current_expected.is_none`). When a nested call completes in
  `KotlinCompletionMode::Partial` or suspends for postponed-atom
  completion, `K10003` is deferred until the enclosing candidate has
  completed their joint system. A relation between two uninformed
  variables supplies no information by itself. A postponed
  builder-inference variable that solves to a non-`Error` type does not
  fire, and neither does a call with an argument of unknown type for a
  parameter that names a type parameter, a builder lambda excepted. This
  check covers unconstrained type parameters only and does not check
  `INFERRED_TYPE_VARIABLE_INTO_EMPTY_INTERSECTION`. (REQ-6053)
- Message:
  `"Cannot infer a type for type parameter '{0}'. Specify it explicitly with a type argument."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); deferred
  diagnostics emit in expression-ID order from `InferenceContext::fixup`
  (`crates/vlie-infer/src/context.rs`) after recording partial nested
  instantiations. FIR `CANNOT_INFER_PARAMETER_TYPE`.

### K10004 IncompatibleInferenceBounds

- Trigger: `walk::solve::solve_kotlin_call` under `KotlinPolicy` returns
  `sol.inconsistent == true` with `sol.violates_declared_bound == false`
  (conflicting constraints from the call's arguments or target, or an
  occurs-check failure), and `report_inference_failure`
  (`crates/vlie-infer/src/walk/call.rs`) emits `K10004` at the call
  range, which for a safe call holds its receiver. Skipped when an
  argument that is not joined into the enclosing solve is itself a
  generic call without written type arguments, as `list("a")` in
  `same(1, list("a"))`: kotlinc solves it with the call around it, which
  can widen what it was given. Arguments joined into the enclosing solve
  participate directly in the joint constraint system and do not
  suppress `K10004`. A nullable argument to a platform generic parameter
  does not contradict a compatible invariant argument's type, because
  the variable's platform occurrence retains flexible bounds (SPC-0570).
  (REQ-6054)
- Message:
  `"Cannot infer a consistent type: the inference variable has incompatible bounds. Provide explicit type arguments to resolve the constraints."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`, solved in
  `crates/vlie-infer/src/walk/solve.rs` and
  `crates/vlie-infer/src/infer/kotlin.rs`); FIR `INFERENCE_ERROR`,
  `NEW_INFERENCE_ERROR`.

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
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`, solved in
  `crates/vlie-infer/src/walk/solve.rs`,
  `crates/vlie-infer/src/infer/kotlin.rs`,
  `crates/vlie-infer/src/infer/kotlin/bounds_check.rs`, and
  `crates/vlie-infer/src/infer/kotlin/capture/mod.rs`); FIR
  `INFERENCE_ERROR`, `NEW_INFERENCE_ERROR`.

### K10006 CannotInferParameterType

- Trigger: `report_unresolved_deferred_params`
  (`crates/vlie-infer/src/walk/entry.rs`) inspects each parameter of a
  Kotlin deferred lambda (case C of `schedule_lambda`: no declared
  parameter type and no expected function or SAM type) after Phase 2
  passes and reports when `ctx.table.is_wholly_unconstrained` holds for
  the parameter's inference variable. An unconstrained deferred lambda
  parameter reports `K10006` and types as `TypeKind::Error` rather than
  falling back to `Object` or `Any`, avoiding spurious member or type
  cascades inside the lambda body. Skipped when the lambda, annotated or
  not, is a direct argument of a call whose callee failed to resolve or
  whose receiver's type has an unknown part, when a call the lambda is
  nested in as an argument has an expected type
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
- Emission: inference (`crates/vlie-infer/src/walk/entry.rs`); FIR
  `CANNOT_INFER_PARAMETER_TYPE`, `CANNOT_INFER_VALUE_PARAMETER_TYPE`.

### K10007 BuilderInferenceMultiLambdaRestriction

- Trigger: in a call with no expected-type context, a type parameter has
  no bindings from arguments or expected context and
  `builder_lambda_args_for` finds more than one builder-shaped lambda
  argument (`Function { receiver: Some(recv), .. }` with `recv`
  mentioning that type parameter); every builder lambda past the first
  reports at its own range. (REQ-6057)
- Message:
  `"Builder inference allows only one builder lambda argument per call. Add an explicit type argument, or restructure the call to use a single builder lambda."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR
  `BUILDER_INFERENCE_MULTI_LAMBDA_RESTRICTION`.

### K10008 BuilderInferenceStubReceiverEscapes

- Trigger: `check_postponed_receiver_escapes`
  (`crates/vlie-infer/src/walk/call.rs`), run once per postponed type
  parameter, scans each builder lambda's body subtree
  (`exprs_in_subtree`) for any call argument expression whose resolved
  type contains the postponed variable (`type_contains_postponed`,
  walking `Applied`, `Array`, and `Function` receiver, parameters, and
  return) and is neither in `InferenceContext::postponed_consumed_args`
  nor one of the builder lambda arguments itself, or a builder lambda
  tail expression whose type contains the postponed variable. Values
  threaded through a local variable inside the lambda body are still
  caught. (REQ-6058)
- Message:
  `"Builder inference could not complete here: the receiver's type is not yet known at this point. Add an explicit type argument, or restructure the call so this value does not leave the builder lambda."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR
  `BUILDER_INFERENCE_STUB_RECEIVER`.

### K10009 BuilderInferenceAnonymousType

- Trigger: `check_postponed_anonymous_type`
  (`crates/vlie-infer/src/walk/call.rs`) finds a postponed type
  parameter solved to `TypeKind::Applied` whose `TypeId` origin is
  `DeclOrigin::Anonymous`; ordinary generic calls do not fire, and a LUB
  over the same anonymous `TypeId` stays anonymous. (REQ-6059)
- Message:
  `"Builder inference could not complete here: the inferred type is an anonymous object, which has no name to write down. Add an explicit type argument."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR
  `AMBIGUOUS_ANONYMOUS_TYPE_INFERRED`.

### Builder-inference restrictions

A violated Kotlin builder-inference restriction reports the code for
that restriction: `K10007` for multiple builder lambdas, `K10008` for an
escaping stub receiver, or `K10009` for an inferred anonymous type.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`).

| Code     | Condition                                 | What the fixture shows                                                                                                                                                                                                                        |
| -------- | ----------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K10001` | `self-recursion`                          | a top-level function whose implicit return type is its own call, `fun f() = f()`                                                                                                                                                              |
| `K10001` | `generic-self-recursion`                  | a top-level function that calls itself with explicit type arguments, `fun <T> f() = f<Int>()`                                                                                                                                                 |
| `K10001` | `member-self-recursion`                   | a member function whose implicit return type is its own call                                                                                                                                                                                  |
| `K10001` | `mutual-recursion`                        | two functions whose implicit return types are each other's, in one file and across two files                                                                                                                                                  |
| `K10001` | `indirect-recursion`                      | a cycle `a -> b -> c -> a` of implicit return types, in one file and across three files                                                                                                                                                       |
| `K10001` | `call-into-cycle`                         | calls that only reach a cycle, directly and transitively, in expression and block bodies                                                                                                                                                      |
| `K10001` | `convention-into-cycle`                   | operators whose function reaches a cycle, for each convention that reports                                                                                                                                                                    |
| `K10001` | `reference-into-cycle`                    | callable references to functions that reach a cycle, and calls of the values that hold them                                                                                                                                                   |
| `K10001` | `poisoned-local-read`                     | uses of a local whose initializer reaches a cycle, transitively                                                                                                                                                                               |
| `K10001` | `initializer-into-cycle`                  | calls in initializers, `init` blocks, accessors and default values that reach a cycle                                                                                                                                                         |
| `K10001` | `recursive-initializer`                   | a read in an initializer closes its property's implicit type cycle, directly or through another property                                                                                                                                      |
| `K10001` | `lambda`                                  | a property whose value is a function literal that returns the property                                                                                                                                                                        |
| `K10001` | `anonymous-function`                      | a property whose value is an anonymous function that returns the property                                                                                                                                                                     |
| `K10001` | `mutual-first`                            | a property whose function literal returns another property that returns it back                                                                                                                                                               |
| `K10001` | `mutual-second`                           | the other property of such a pair                                                                                                                                                                                                             |
| `K10001` | `member`                                  | a member property whose value is a function literal that returns the property                                                                                                                                                                 |
| `K10001` | `read`                                    | a function literal that returns a property whose type nests itself                                                                                                                                                                            |
| `K10001` | `recursive-getter`                        | a member getter reads its own implicitly typed property                                                                                                                                                                                       |
| `K10001` | `recursive-top-level-getter`              | a top-level getter reads its own implicitly typed property                                                                                                                                                                                    |
| `K10001` | `read-of-recursive-property`              | a qualified read of a member whose inferred type depends on a cycle                                                                                                                                                                           |
| `K10001` | `extension-receiver`                      | a bare read of a recursive property through an extension function's receiver                                                                                                                                                                  |
| `K10001` | `lambda-receiver`                         | a bare read of a recursive property through a lambda receiver in `with` or `apply`                                                                                                                                                            |
| `K10001` | `object-self-recursion`                   | an object expression's function whose implicit return type is its own call                                                                                                                                                                    |
| `K10001` | `object-mutual-recursion`                 | two functions of one object expression whose implicit return types are each other's                                                                                                                                                           |
| `K10003` | `invoked-value-parameter`                 | near miss: the parameter of a called value's `invoke` or function type informs a generic argument and the branches of one                                                                                                                     |
| `K10003` | `invoked-value-unconstrained`             | a value's generic `invoke` and its generic argument both report `K10003` when neither says what the other's variable is                                                                                                                       |
| `K10003` | `nested-partial-call-beside-lambda`       | near miss: a partially completed nested call joined into phase-1 `UntilFirstLambda` supplies concrete types to a sibling lambda                                                                                                               |
| `K10003` | `nested-partial-call-expected-type`       | near miss: an expected type constrains both an enclosing call and its joined partially completed nested call                                                                                                                                  |
| `K10003` | `nested-partial-call-unconstrained`       | an enclosing call and its joined partially completed nested call both report `K10003` when neither receives constraining bounds                                                                                                               |
| `K10003` | `nested-partial-call-unknown-child`       | near miss: a partially completed nested call whose own argument carries an unresolved `Error` suppresses `K10003`                                                                                                                             |
| `K10004` | `cyclic-sibling-bounds-fork`              | cyclic sibling type-parameter bounds terminate without stack overflow and report `K10004`                                                                                                                                                     |
| `K10004` | `fork-point-intersection-clean`           | near miss: a smart-cast intersection fork resolves cleanly with or without a disambiguating argument                                                                                                                                          |
| `K10004` | `joined-captured-arguments-distinct`      | two distinct joined calls capturing identical projected classes mint separate capture identities and contradict an enclosing invariant parameter                                                                                              |
| `K10004` | `safe-call-forwarded-bound`               | near miss: a safe call that forwards a callback over the caller's bounded type parameter, declared in a common source set                                                                                                                     |
| `K10004` | `safe-call-invariant-disagreement`        | a safe call whose two invariant arguments name different type parameters of the caller                                                                                                                                                        |
| `K10004` | `platform-generic-fallback`               | near miss: nullable platform arguments constrained by invariant keys, rigid variables, or a target and other evidence                                                                                                                         |
| `K10005` | `nested-partial-call-satisfies-bound`     | near miss: a partially completed nested call whose jointly inferred type satisfies the enclosing call's declared upper bound                                                                                                                  |
| `K10005` | `nested-partial-call-unknown-child`       | near miss: a partially completed nested call whose own argument carries an unresolved `Error` suppresses `K10005`                                                                                                                             |
| `K10005` | `nested-partial-call-violates-bound`      | a partially completed nested call whose jointly inferred type violates the enclosing call's declared upper bound reports `K10005`                                                                                                             |
| `K10005` | `safe-call-outside-bound`                 | a safe call whose invariant argument names a type parameter outside the callee's declared upper bound                                                                                                                                         |
| `K10005` | `star-projected-receiver-satisfies-bound` | near miss: a call through a star-projected receiver, nested contravariant `Key<in Box<V>>`, mixed multi-bound, or binary bound is clean                                                                                                       |
| `K10005` | `captured-type-violates-bound`            | a call through a star-projected or contravariantly projected argument whose captured type violates the declared bound reports `K10005` once                                                                                                   |
| `K10005` | `nullable-top-capture-violates-any`       | a star-projected capture with nullable `Any?` upper bound passed to a non-null `T : Any` bound reports `K10005` once                                                                                                                          |
| `K10005` | `nullable-multi-bound-violates-any`       | an all-nullable multi-bound intersection capture (`I1? & I2?`) passed to a non-null `T : Any` bound reports `K10005` once                                                                                                                     |
| `K10005` | `binary-bound-violated`                   | a captured type violating a binary standard-library bound (`Comparable<T>`) reports `K10005` once                                                                                                                                             |
| `K10005` | `multi-bound-reported-once`               | a solved type argument violating multiple declared bounds on the same type parameter reports `K10005` once                                                                                                                                    |
| `K10005` | `distinct-parameters-reported-once-each`  | distinct violating type parameters of one call each report `K10005` once                                                                                                                                                                      |
| `K10005` | `recursive-self-bound-lub-violated`       | a solved LUB type argument that violates its own recursive covariant self-bound reports `K10005` once                                                                                                                                         |
| `K10005` | `object-expression-generic-method-bound`  | a generic method declared on an anonymous object expression rejects an argument outside its declared upper bound while valid object overloads, local generic extension properties and nested object expressions in generic getters stay clean |
| `K10005` | `generic-overloaded-get-bound`            | a direct call to overloaded generic `operator fun get` methods rejects an argument outside every overload's declared upper bound                                                                                                              |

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
- `K10007`: pins the type parameter to `TypeKind::Error` when
  body-driven solving finds nothing; otherwise keeps the solved type.
- `K10008`: reports at the escaping expression; the type stays the
  `BuilderReceiver` `TypeKind::InferVar` during the walk and becomes
  `TypeKind::Error` at fixup if unsolved, absorbing downstream like
  `TypeKind::Error`.
- `K10009`: reports at the call expression and keeps the anonymous type.
