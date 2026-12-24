---
id: SPC-1620
artifact: spec
status: live
revised: 2026-12-24
states:
  [
    REQ-6101,
    REQ-6102,
    REQ-6103,
    REQ-6104,
    REQ-6105,
    REQ-6106,
    REQ-6107,
    REQ-6108,
    REQ-6109,
    REQ-6110,
  ]
---

# Kotlin call application diagnostics (K11)

## Status

- **Descriptors in `kind.rs`:** 10 (`K11001`–`K11010`), 9 `Error`
  (`K11001`–`K11009`) and 1 `Warning` (`K11010`, `REQ-9200`), all
  actively emitted, all with `Counterpart::Kotlinc`, with gold fixtures
  under `tests/diagnostics/kotlin/11-call-application/`.
- **Emitting crates:**
- `vlie-infer` (`walk/call.rs`, `walk/kotlin_call/diagnostics.rs`):
  `K11001`–`K11009`.
- `vlie-cfg` (`flow_diagnostics.rs`): `K11010`.

## Scope

Theme `11` covers applying a Kotlin call to its arguments: wrong
argument count, no applicable overload, named-argument misuse, spread
and vararg shape, and the `inline` and `tailrec` call rules. All ten
descriptors (`K11001` through `K11010`) are implemented and emitted.

## Boundary

- `K11001` through `K11009` are model by-products of the `inference`
  walk (`vlie-infer`); `K11010` is emitted by flow analysis
  (`vlie-cfg`).
- For Kotlin, the argument-mapping codes (`K11002` through `K11009`)
  fire only for scope-resolved calls (implicit-receiver or bare calls,
  extension functions, local or top-level functions). The
  direct-receiver-type path (`obj.method(...)` on a statically known
  receiver) emits no Kotlin argument-application diagnostics.
- `K11004` and `K11005` run only when a single candidate exposes
  Kotlin-declared, non-vararg parameter names; the spread codes
  (`K11008`, `K11009`) run only against a single resolvable candidate.
- Named-argument faults (`K11004`–`K11007`) and spread faults
  (`K11008`–`K11009`) each carry a dedicated diagnostic code rather than
  grouped cards because each failure mode requires its own diagnostic
  message, detection recipe, and independent suppression, matching Java
  theme `11`'s separation of arity, applicability, and varargs. Revisit
  this split if a fixture or corpus project causes two of these codes to
  fire on the same argument for a single fault, or if Java theme `11`
  merges its arity, applicability, and varargs codes.
- `diagnose_kt_named_arguments` applies short-circuit precedence
  `K11007` -> `K11006` -> `K11004`/`K11005` and returns after the first
  finding; `diagnose_kt_spread_errors` likewise returns after the first
  `K11008` or `K11009` finding.
- A bare Kotlin call whose name is also a class in scope offers the
  class's constructors at its declaration's scope level. Selection
  compares applicable constructors and functions in the first applicable
  level (`SPC-0550`). A package-qualified call takes the class or
  functions of that package. The argument-mapping codes apply to the
  functions being considered; a constructor call uses its
  constructor-specific checks.
- An arity mismatch is diagnosed by `K11002` first and is not re-flagged
  by later argument-mapping codes. Ambiguity between applicable
  candidates belongs to theme `06` (`K06008`).

## Behaviour

`K11001`–`K11009` have severity `Error`, and `K11010` has severity
`Warning` (`REQ-9200`, configurable and gated by
`vlie_salsa::check_enabled`, `REQ-3915`). Every descriptor in this theme
carries `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Descriptor                           | Level   | Counterpart                                               | Stage         | Status  |
| -------- | ------------------------------------ | ------- | --------------------------------------------------------- | ------------- | ------- |
| `K11001` | `KRecursionInInline`                 | Error   | `kotlinc["RECURSION_IN_INLINE"]`                          | Inference     | Emitted |
| `K11002` | `KInvalidArgumentCount`              | Error   | `kotlinc["TOO_MANY_ARGUMENTS", "NO_VALUE_FOR_PARAMETER"]` | Inference     | Emitted |
| `K11003` | `KInapplicableCandidate`             | Error   | `kotlinc["INAPPLICABLE_CANDIDATE", "NONE_APPLICABLE"]`    | Inference     | Emitted |
| `K11004` | `KUnknownNamedArgument`              | Error   | `kotlinc["NAMED_PARAMETER_NOT_FOUND"]`                    | Inference     | Emitted |
| `K11005` | `KArgumentPassedTwice`               | Error   | `kotlinc["ARGUMENT_PASSED_TWICE"]`                        | Inference     | Emitted |
| `K11006` | `KNamedArgumentsNotAllowed`          | Error   | `kotlinc["NAMED_ARGUMENTS_NOT_ALLOWED"]`                  | Inference     | Emitted |
| `K11007` | `KMixingNamedAndPositionalArguments` | Error   | `kotlinc["MIXING_NAMED_AND_POSITIONAL_ARGUMENTS"]`        | Inference     | Emitted |
| `K11008` | `KNonVarargSpread`                   | Error   | `kotlinc["NON_VARARG_SPREAD"]`                            | Inference     | Emitted |
| `K11009` | `KSpreadOfNullableArray`             | Error   | `kotlinc["SPREAD_OF_NULLABLE"]`                           | Inference     | Emitted |
| `K11010` | `KTailRecursionInTry`                | Warning | `kotlinc["TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED"]`       | Flow analysis | Emitted |

### K11001 RecursionInInline

- Trigger: a resolved call inside an `inline` function targets that same
  enclosing top-level function or class method; emitted at the call,
  including an extension called through a lambda receiver. This check
  detects direct self-recursion only and does not trace mutual recursion
  across multiple inline functions. (REQ-6101)
- Message:
  `"An 'inline' function cannot call itself recursively. Remove 'inline', or restructure the recursion."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR
  `RECURSION_IN_INLINE`.

### K11002 InvalidArgumentCount

- Trigger: `diagnose_kt_arity` finds no candidate (class
  `Member`/`Extension` or top-level function) whose fixed parameter
  count matches the argument count; skipped when any candidate has a
  `vararg` or defaulted parameter, or when no candidate exposes a
  parameter list. A named argument counts as the argument it is, and a
  trailing lambda counts as the call's last argument, after its
  parenthesized arguments as without any. (REQ-6102)
- Message:
  `"'{0}' expects {1} argument(s), but {2} were supplied. Correct the number of arguments."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`); FIR
  `TOO_MANY_ARGUMENTS`, `NO_VALUE_FOR_PARAMETER`.

### K11003 InapplicableCandidate

- Trigger: `diagnose_kt_inapplicable_candidate` reads the same call
  selection as inference. At least one candidate matches the arity, and
  none is applicable. For a Kotlin candidate with known parameter
  shapes, `map_kotlin_call_args` maps the supplied positional and named
  arguments to their value parameters using source declarations or
  library metadata. A defaulted parameter can remain unbound.
  Applicability checks supplied arguments against their mapped types,
  with a Kotlin array type for an unspread named vararg argument.
  Skipped for a callable-reference argument, any argument whose type is
  a function type or has one among its type arguments (a lambda, an
  anonymous function, a `Pair` of a callable reference), a
  static-type-reference argument, and any argument whose type depends on
  an expression containing `Error`. This check includes initializers of
  referenced immutable locals with inferred types. When the only
  arity-compatible candidate is generic, inference handles contradictory
  constraints through K10004 or K10005. Candidates of other arities do
  not affect that decision. (REQ-6103)
- Trigger, receiver form: a call through a receiver that no member and
  no extension in scope takes, where two or more extension functions of
  the name in scopes other than the default imports all take other
  receivers (`receiver_miss`, `SPC-1570`).
- Trigger, operator form: several `operator` functions of the name take
  the receiver, and none takes the operands. Functions that take another
  number of arguments don't count beside one that takes this number. One
  extension that takes the receiver and not the operand reports too, and
  one member doesn't. (`operator_selection::report`, `SPC-0560`,
  REQ-6456)
- Message:
  `"None of the candidates for '{0}' is applicable to the given arguments. Adjust the argument types, or call a matching overload."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`, and
  `crates/vlie-infer/src/walk/call.rs` for the receiver form); FIR
  `INAPPLICABLE_CANDIDATE`, `NONE_APPLICABLE`.

### K11004 UnknownNamedArgument

- Trigger: `diagnose_kt_named_arguments` finds a named argument whose
  label matches no declared Kotlin parameter name when exactly one
  candidate exposes a fixed-arity Kotlin parameter list. A library
  extension supplies those names through Kotlin metadata. (REQ-6104)
- Message:
  `"No parameter named '{0}' found on '{1}'. Use the correct parameter name, or a positional argument."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`); FIR
  `NAMED_PARAMETER_NOT_FOUND`.

### K11005 ArgumentPassedTwice

- Trigger: `diagnose_kt_named_arguments` finds a named argument
  targeting a parameter slot already bound by the positional prefix or
  another named argument when exactly one candidate exposes a
  fixed-arity Kotlin parameter list. A library extension supplies the
  list through Kotlin metadata. (REQ-6105)
- Message:
  `"Argument for parameter '{0}' of '{1}' is already assigned. Remove the duplicate argument."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`); FIR
  `ARGUMENT_PASSED_TWICE`.

### K11006 NamedArgumentsNotAllowed

- Trigger: `diagnose_kt_named_arguments` finds a named argument against
  a candidate declared in a Java source file (no parameter list
  required). A Java declaration loaded from bytecode is not covered
  because `kt_candidate_is_java_source`
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`) checks only
  `DeclOrigin::Source` owners. (REQ-6106)
- Message:
  `"Named arguments are not allowed here: '{0}' has no accessible Kotlin parameter names. Use positional arguments instead."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`); FIR
  `NAMED_ARGUMENTS_NOT_ALLOWED`.

### K11007 MixingNamedAndPositionalArguments

- Trigger: `diagnose_kt_named_arguments` finds a positional argument
  inside the parentheses after a named argument that isn't in its own
  parameter's position: `f(a = 1, 2)` binds `2` to the second parameter,
  and `f(b = 1, 2)` is reported. With several candidates it reports only
  an order that each candidate with known parameter names rejects. A
  lambda after the parentheses binds the last parameter and is never
  reported. (REQ-6107)
- Message:
  `"A positional argument cannot follow a named argument in the call to '{0}'. Move it before the named arguments, or name it."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`); FIR
  `MIXING_NAMED_AND_POSITIONAL_ARGUMENTS`.

### K11008 NonVarargSpread

- Trigger: `diagnose_kt_spread_errors`, against a single resolvable
  candidate, finds an `Expr::Spread` argument which maps to a non-vararg
  parameter. The source or metadata parameter shape supplies the vararg
  position, including a non-trailing position. When the shape is
  unavailable, the vararg flag and trailing position determine the
  check. (REQ-6108)
- Message:
  `"The spread operator '*' can only be applied in a vararg position. Remove '*', or call a vararg function."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`); FIR
  `NON_VARARG_SPREAD`.

### K11009 SpreadOfNullableArray

- Trigger: `diagnose_kt_spread_errors`, against a single resolvable
  candidate, finds an `Expr::Spread` targeting the vararg slot whose
  operand has a `Nullable` array type. (REQ-6109)
- Message:
  `"Spread of a nullable array is not allowed here. Assert non-null with '!!', or provide a non-null array."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`); FIR
  `SPREAD_OF_NULLABLE`.

### K11010 TailRecursionInTry

- Trigger: when `K11010` is enabled (`vlie_salsa::check_enabled`,
  counting its own check executions, `REQ-3915`), the inference walk
  records calls resolved to their containing function in
  `InferenceResult::self_recursive_calls`; `flow_diagnostics`
  (`crates/vlie-cfg/src/flow_diagnostics.rs`) walks the CFG of a
  `tailrec` function, inspects blocks where `block.exception.is_some`,
  and scans `block.ops` for `CfgOp::Expr(call_expr)` entries whose
  `call_expr` is in `infer.self_recursive_calls`. (REQ-6110, REQ-9200)
- Level: `Warning` (configurable).
- Message:
  `"Tail recursion is not supported inside a 'try' block. Move the recursive call out of 'try', or drop 'tailrec'."`
- Emission: flow analysis (`crates/vlie-cfg/src/flow_diagnostics.rs`);
  FIR `TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED`.

## Failure paths

- Recovery keeps a resolved callee (even a least-bad or error callable)
  so argument expressions still type and the call's result flows.
- `K11002`: the closest candidate stays resolved and surplus or missing
  argument slots pin to `TypeKind::Error`.
- `K11003`: `KotlinSelection::typed_candidate` supplies the recovery
  candidate.
- `K11004` through `K11007`: the call stays bound and arguments type
  independently.
- `K11008`: the slot types from the parameter type.
- `K11009`: the slot types from the parameter's element type.
- `K11001`: the recursive edge in the inline-expansion graph is cut and
  treated as an ordinary call.
- `K11010`: the call lowers as a normal, non-tail call.
