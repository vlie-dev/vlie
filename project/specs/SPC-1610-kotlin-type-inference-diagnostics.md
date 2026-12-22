---
id: SPC-1610
artifact: spec
status: live
revised: 2026-12-22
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

- **Descriptors in `kind.rs`:** 9 (`K10001`–`K10009`), all `Error`, all actively emitted, all with `Counterpart::Kotlinc`, with gold fixtures under `tests/diagnostics/kotlin/10-type-inference/`.
- **Emitting crate:** `vlie-infer`:
- `lib.rs` (`implicit_return_type_diagnostics`): `K10001`, `K10002`.
- `walk/call.rs` (consuming `walk/solve.rs` and `infer/kotlin.rs`): `K10003`–`K10005`, `K10007`–`K10009`.
- `walk/entry.rs` (`report_unresolved_deferred_params`): `K10006`.

## Scope

Theme `10` covers Kotlin constraint-solver failures: a type parameter nothing constrains, incompatible inference bounds, an inferred type violating a declared bound, a lambda parameter with no inferable type, an implicit return type that depends on itself or resolves to `Nothing`, and builder-inference restrictions. All nine descriptors (`K10001` through `K10009`) are actively emitted, with body-driven PCLA solving for source builders.

## Boundary

- Every code is a model by-product of `vlie-infer`; the poison is `TypeKind::Error` on the unfixed variable so the rest of the constraint system keeps solving.
- `K10001` and `K10002` rest on the implicit return-type model: an expression-bodied Kotlin function with no declared return type derives its return type from its body tail through the tracked fixpoint query `implicit_return`, which the untracked public function `fn_inferred_return_type` wraps, rather than typing all calls to omitted-return-type functions as `TypeKind::Error` (which would lose precise typing for non-recursive implicit-return calls).
- **Implicit-return graph**. A body's inference records the direct functions whose omitted returns it uses (`InferenceContext::record_implicit_return`, stored as `InferenceResult::implicit_returns_read`). For members and top-level functions, `CandidateResult` carries the inferred type and its declaring function through substitution. Probing a result to guide argument typing or compare candidates records no edge. Consuming the selected result records the edge, including when a generic call supplies all type arguments explicitly. The `implicit_return` fixpoint checks whether these direct edges lead back to the function (`SPC-0540`). The call-site check walks the same edges from the callee, skipping proven acyclic branches, with a visited set local to the walk.
- **Recursion contract:** `fn_inferred_return_type` returns `None` exactly for a function that reaches itself, and `Some(ty)` for every other function (falling back to `Some(Type::new_error)` when untyped or bodyless). Callers, including Java JVM-view callers through `inferred_member_return_type`, treat `None` as `TypeKind::Error`. The verdict depends on the program alone, so it is the same at every job count, for every schedule of the batch driver (`SPC-0130`) and for every LSP request order.
- `K10003` through `K10005` run through the call-site constraint entry point `walk::solve::solve` under `KotlinPolicy` (`infer/kotlin.rs`, sharing the solve loop and reduction core with `JavaPolicy`) and report Kotlin diagnostic kinds through `detect_no_information_for_type_param` and `report_inference_failure` in `walk/call.rs`. Java diamond and generic-constructor inference belong to `J10001`.

### Builder inference (PCLA)

- For a builder-shaped lambda argument's unresolved type parameter, the walk mints an inference variable `TypeKind::InferVar` with flavor `InferVarFlavour::BuilderReceiver`, decided by the structural predicate `builder_lambda_args_for` in `vlie_infer::walk::call`.
- Receiver binding: `InferenceContext::lambda_receiver_scopes` maps a lambda body's scope to its extension-function-type receiver, populated by `schedule_lambda` from the lambda's expected type (receivers are not stored on `vlie_hir::Expr::Lambda` because the expected type is known only during inference after HIR lowering); a bare call in that body consults `enclosing_lambda_receiver` before scope resolution.
- Ordering and resolution scope: `resolve_call_signature` detects a builder-shaped lambda parameter from the call's syntax before arguments are inferred and substitutes the `BuilderReceiver` variable into its receiver position; `mint_postponed_var_id` derives a deterministic variable ID from the call expression and type-parameter index. `resolve_call_signature` resolves same-file top-level functions and receiver or enclosing-class members (not imported or stdlib classpath facades such as `buildList` or `buildMap`), and `resolve_generic_method` skips `K10003`–`K10009` for bytecode callees.
- Constraint recording and fixup invariant: `lookup_method_as_declared` / `type_selected_member` substitutes a matched method's declared parameter types through the receiver's type arguments, and `extract_postponed_bindings` records `(id, actual_arg_type)` into `InferenceContext::postponed_bindings`, which `resolve_generic_method` passes as lower bounds into `walk::solve::solve`. A same-file or receiver-member source builder infers its type argument from receiver calls inside the lambda body with no diagnostic. `InferenceContext::fixup` runs `substitute_solved_infer_vars` unconditionally so any unsolved `BuilderReceiver` variable becomes `TypeKind::Error` and never escapes into `InferenceResult`.
- Expected-context gate: because `resolve_generic_method` gates `K10003` and `K10007`–`K10009` on `!has_expected_context` (`ctx.current_expected.is_none`, interacting with `ctx.return_ty` timing), those diagnostics do not fire in `val x: Declared = call(...)` or `return call(...)` positions where an expected-type frame is active.
- Reversal conditions: revisit the `BuilderReceiver` `InferVar` model if a fixture or corpus case shows a `BuilderReceiver` variable leaking unsolved past fixup or diverging from `kotlinc`'s builder-inference trigger, or if Kotlin adopts a non-postponed builder-inference model.

## Behaviour

Every descriptor in this theme has severity `Error`, is emitted by `vlie-infer`, and carries `Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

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

When the constraint solver cannot fix a type variable of a Kotlin generic call, the analyzer reports an inference error whose code distinguishes the cause: no constraining information (`K10003`), conflicting constraints (`K10004`), or a declared upper-bound violation (`K10005`), without flagging generic calls that infer cleanly (REQ-8499).

### K10001 RecursionInImplicitTypes

- Trigger: `implicit_return_type_diagnostics` (`crates/vlie-infer/src/lib.rs`) finds a Kotlin expression-bodied function with an omitted return type whose `fn_inferred_return_type` is `None`, because the function reaches its own implicit return type, by calling itself or through a cycle of other implicit-return functions. It reports at the declaration's body range, once for each function of the cycle. An explicit return type breaks the dependency. (REQ-6051)
- Call sites: `K10001` also reports at each call whose callee's omitted return type depends on a cycle, naming the callee. The callee is on a cycle, or reads, directly or through other implicit-return functions, the type of a function that is. This covers expression and block bodies, including functions with a declared return type. A body whose own implicit return type is recursive reports at its declaration alone.
  - A body's inference records its calls to omitted-return-type Kotlin functions in `InferenceResult::implicit_return_calls`. A post-pass (`walk/implicit_calls.rs`) derives the table from the completed call resolutions, so it doesn't depend on evaluation order.
  - A safe call `a?.f()` reports at the whole safe call.
  - A call of a local `fun` whose expression body is a recorded call, and whose return type is omitted, reports too, naming the local function.
  - A block written with braces whose value is a reported call also reports at its `{`: a function body, an `if`, `when` or loop body, or a `try` block. A lambda literal's body reports at its calls alone.
  - The reports cover the bodies `file_functions` lists, and the calls inference resolves to a member or to such a local function. That list holds no member of a Kotlin nested class, companion object or anonymous object. A read of a variable that holds a poisoned value, operator conventions such as `a + b`, callable references, property initializers, property accessors and parameter default values report nothing.
- Message: `"The implicit return type of '{0}' depends on itself. Declare an explicit return type."`
- Emission: inference (`crates/vlie-infer/src/lib.rs`); FIR `TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM` (`FirRecursiveProblemChecker`) for functions, and `RECURSION_IN_IMPLICIT_TYPES` for delegated properties.

### K10002 ImplicitNothingType

- Trigger: `implicit_return_type_diagnostics` finds a Kotlin expression-bodied function with no declared return type whose `fn_inferred_return_type` resolves to `Nothing` (`TypeKind::Never`), such as a `throw` body or a call to a `Nothing`-returning function; reported at the body range. (REQ-6052)
- Message: `"Implicit 'Nothing' type inferred. Declare an explicit type to make the intent clear."`
- Emission: inference (`crates/vlie-infer/src/lib.rs`); FIR `IMPLICIT_NOTHING_RETURN_TYPE`.

### K10003 NoInformationForTypeParameter

- Trigger: `resolve_generic_method` (`crates/vlie-infer/src/walk/call.rs`) finds a type parameter with `sol.informed[i] == false` (no bounds from call arguments or expected return type) and no expected-type frame (`ctx.current_expected.is_none`); a postponed builder-inference variable that solves to a non-`Error` type does not fire. This check covers unconstrained type parameters only and does not check `INFERRED_TYPE_VARIABLE_INTO_EMPTY_INTERSECTION`. (REQ-6053)
- Message: `"Cannot infer a type for type parameter '{0}'. Specify it explicitly with a type argument."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR `INFERENCE_ERROR`, `NEW_INFERENCE_ERROR`.

### K10004 IncompatibleInferenceBounds

- Trigger: `walk::solve::solve` under `KotlinPolicy` returns `sol.inconsistent == true` with `sol.violates_declared_bound == false` (conflicting constraints from the call's arguments or target, or an occurs-check failure), and `report_inference_failure` (`crates/vlie-infer/src/walk/call.rs`) emits `K10004` at the call range. (REQ-6054)
- Message: `"Cannot infer a consistent type: the inference variable has incompatible bounds. Provide explicit type arguments to resolve the constraints."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`, solved in `crates/vlie-infer/src/walk/solve.rs` and `crates/vlie-infer/src/infer/kotlin.rs`); FIR `INFERENCE_ERROR`, `NEW_INFERENCE_ERROR`.

### K10005 InferredTypeViolatesBounds

- Trigger: `walk::solve::solve` under `KotlinPolicy` returns `sol.inconsistent == true` with `sol.violates_declared_bound == true` (the contradiction traces to a type parameter's declared upper bound), and `report_inference_failure` (`crates/vlie-infer/src/walk/call.rs`) emits `K10005` at the call range. (REQ-6055)
- Message: `"The inferred type does not conform to the declared bound(s). Supply an explicit type argument within the bound."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`, solved in `crates/vlie-infer/src/walk/solve.rs` and `crates/vlie-infer/src/infer/kotlin.rs`); FIR `INFERENCE_ERROR`, `NEW_INFERENCE_ERROR`.

### K10006 CannotInferParameterType

- Trigger: `report_unresolved_deferred_params` (`crates/vlie-infer/src/walk/entry.rs`) inspects each parameter of a Kotlin deferred lambda (case C of `schedule_lambda`: no declared parameter type and no expected function or SAM type) after Phase 2 passes and reports when `ctx.table.is_wholly_unconstrained` holds for the parameter's inference variable. An unconstrained deferred lambda parameter reports `K10006` and types as `TypeKind::Error` rather than falling back to `Object` or `Any`, avoiding spurious member or type cascades inside the lambda body. Skipped when the lambda is a direct argument of a call whose callee failed to resolve, and for synthetic `$destructuredN` bindings. This check inspects explicit deferred lambda parameters and does not cover implicit `it` or extension-function-type receivers. Lambda parameter type annotations are lowered into `Expr::Lambda::param_types` by `lower_kt_lambda_param`/`lower_kt_lambda_expr`. (REQ-6056)
- Message: `"Cannot infer a type for parameter '{0}'. Declare it explicitly."`
- Emission: inference (`crates/vlie-infer/src/walk/entry.rs`); FIR `CANNOT_INFER_PARAMETER_TYPE`, `CANNOT_INFER_VALUE_PARAMETER_TYPE`.

### K10007 BuilderInferenceMultiLambdaRestriction

- Trigger: in a call with no expected-type context, a type parameter has no bindings from arguments or expected context and `builder_lambda_args_for` finds more than one builder-shaped lambda argument (`Function { receiver: Some(recv), .. }` with `recv` mentioning that type parameter); every builder lambda past the first reports at its own range. (REQ-6057)
- Message: `"Builder inference allows only one builder lambda argument per call. Add an explicit type argument, or restructure the call to use a single builder lambda."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR `BUILDER_INFERENCE_MULTI_LAMBDA_RESTRICTION`.

### K10008 BuilderInferenceStubReceiverEscapes

- Trigger: `check_postponed_receiver_escapes` (`crates/vlie-infer/src/walk/call.rs`), run once per postponed type parameter, scans each builder lambda's body subtree (`exprs_in_subtree`) for any call argument expression whose resolved type contains the postponed variable (`type_contains_postponed`, walking `Applied`, `Array`, and `Function` receiver, parameters, and return) and is neither in `InferenceContext::postponed_consumed_args` nor one of the builder lambda arguments itself, or a builder lambda tail expression whose type contains the postponed variable. Values threaded through a local variable inside the lambda body are still caught. (REQ-6058)
- Message: `"Builder inference could not complete here: the receiver's type is not yet known at this point. Add an explicit type argument, or restructure the call so this value does not leave the builder lambda."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR `BUILDER_INFERENCE_STUB_RECEIVER`.

### K10009 BuilderInferenceAnonymousType

- Trigger: `check_postponed_anonymous_type` (`crates/vlie-infer/src/walk/call.rs`) finds a postponed type parameter solved to `TypeKind::Applied` whose `TypeId` origin is `DeclOrigin::Anonymous`; ordinary generic calls do not fire, and a LUB over the same anonymous `TypeId` stays anonymous. (REQ-6059)
- Message: `"Builder inference could not complete here: the inferred type is an anonymous object, which has no name to write down. Add an explicit type argument."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR `AMBIGUOUS_ANONYMOUS_TYPE_INFERRED`.

### Builder-inference restrictions

A violated Kotlin builder-inference restriction reports the code for that restriction: `K10007` for multiple builder lambdas, `K10008` for an escaping stub receiver, or `K10009` for an inferred anonymous type.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs (`REQ-9433`).

| Code     | Condition                | What the fixture shows                                                                        |
| -------- | ------------------------ | --------------------------------------------------------------------------------------------- |
| `K10001` | `self-recursion`         | a top-level function whose implicit return type is its own call, `fun f() = f()`              |
| `K10001` | `generic-self-recursion` | a top-level function that calls itself with explicit type arguments, `fun <T> f() = f<Int>()` |
| `K10001` | `member-self-recursion`  | a member function whose implicit return type is its own call                                  |
| `K10001` | `mutual-recursion`       | two functions whose implicit return types are each other's, in one file and across two files  |
| `K10001` | `indirect-recursion`     | a cycle `a -> b -> c -> a` of implicit return types, in one file and across three files       |
| `K10001` | `call-into-cycle`        | calls that only reach a cycle, directly and transitively, in expression and block bodies      |

## Failure paths

- `K10001`: types every call to a function on the cycle as `TypeKind::Error`, and reports at each recorded call that reaches the cycle.
- `K10002`: uses the declared type if present, otherwise `TypeKind::Error`.
- `K10003`, `K10004`: pin the offending variable to `TypeKind::Error` while remaining variables keep solving; lower-bound LUB recovery remains for constrained variables.
- `K10005`: clamps the inferred type to the declared bound.
- `K10006`: types the parameter as `TypeKind::Error` (rather than falling back to `Object` or `Any`) and continues checking the lambda body best effort.
- `K10007`: pins the type parameter to `TypeKind::Error` when body-driven solving finds nothing; otherwise keeps the solved type.
- `K10008`: reports at the escaping expression; the type stays the `BuilderReceiver` `TypeKind::InferVar` during the walk and becomes `TypeKind::Error` at fixup if unsolved, absorbing downstream like `TypeKind::Error`.
- `K10009`: reports at the call expression and keeps the anonymous type.
