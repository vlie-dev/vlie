---
id: SPC-1620
artifact: spec
status: live
revised: 2026-12-29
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
    REQ-6111,
  ]
---

# Kotlin call application diagnostics (K11)

## Status

- **Descriptors in `kind.rs`:** 11 (`K11001`–`K11011`), 10 `Error`
  (`K11001`–`K11009`, `K11011`) and 1 `Warning` (`K11010`, `REQ-9200`),
  all actively emitted, all with `Counterpart::Kotlinc`, with gold
  fixtures under `tests/diagnostics/kotlin/11-call-application/`.
- **Emitting crates:**
- `vlie-infer` (`walk/call.rs`, `walk/kotlin_call/diagnostics.rs`):
  `K11001`–`K11009`, `K11011`.
- `vlie-cfg` (`kotlin_flow.rs`): `K11010`.

## Scope

Theme `11` covers applying a Kotlin call to its arguments: wrong
argument count, no applicable overload, named-argument misuse, spread
and vararg shape, trailing lambda placement outside parentheses on a
`vararg` parameter, and the `inline` and `tailrec` call rules. All
eleven descriptors (`K11001` through `K11011`) are implemented and
emitted.

## Boundary

- `K11001` through `K11009` and `K11011` are model by-products of the
  `inference` walk (`vlie-infer`); `K11010` is emitted by flow analysis
  (`vlie-cfg`).
- For Kotlin, scope-resolved calls (implicit-receiver or bare calls,
  extension functions, local or top-level functions) emit `K11002`
  through `K11009` and `K11011` via `diagnose_kt_call_application`,
  reading the argument-mapping and applicability outcomes stored on
  `KotlinSelection`. Direct-receiver calls (`obj.method(...)` on a
  statically known receiver whose supertypes resolve and that do not
  delegate to a Java mapped receiver) and constructor calls
  (`infer_constructor_call`, when no constructor is applicable and none
  is hidden by visibility) emit argument-mapping diagnostics (`K11002`–
  `K11009`, `K11011`) via `diagnose_kt_mapping_errors` when no
  applicable candidate accepts the call's argument shape.
- `KotlinCandidate` runs `vlie_def::map_kotlin_arguments` as part of
  applicability for positional, named, Kotlin 1.4+ mixed
  positional-named, defaulted (including non-trailing defaults and
  defaults inherited from overridden source or bytecode declarations via
  `effective_kotlin_parameters`), `vararg` (including non-trailing
  `vararg` and `*spread`), and trailing-lambda arguments, and rejects
  named arguments to Java source and bytecode callees (`K11006`). Spread
  operands keep their Kotlin array type (normalizing raw JVM arrays) and
  check compatibility against the `vararg` parameter's array type
  (`kotlin_view::vararg_parameter`), rejecting non-array spreads and
  incompatible array element or primitive/boxed array types. A candidate
  whose argument mapping fails is inapplicable; the selected candidate
  carries its mapped call-site-ordered parameter types once into the
  check phase.
- Named-argument faults (`K11004`–`K11007`) and spread faults
  (`K11008`–`K11009`) each carry a dedicated diagnostic code rather than
  grouped cards because each failure mode requires its own diagnostic
  message, detection recipe, and independent suppression, matching Java
  theme `11`'s separation of arity, applicability, and varargs.
- `diagnose_kt_call_application` checks mapped-argument type mismatches
  (`K11003`) when at least one candidate accepts the call's argument
  shape. When no candidate accepts the argument shape,
  `diagnose_kt_mapping_errors` applies short-circuit precedence `K11007`
  -> `K11006` -> `K11004`/`K11005` -> `K11008`/`K11009` -> `K11011` ->
  `K11002` -> `K11003` (for spread of a non-array operand or mixed
  overload mapping failures) and returns after the first finding. When a
  receiver call rejects a Java member due to named arguments and no
  applicable Kotlin extension accepts the call,
  `diagnose_refused_java_named_arguments` reports `K11006`.
- A bare Kotlin call whose name is also a class in scope offers the
  class's constructors at its declaration's scope level. Selection
  compares applicable constructors and functions in the first applicable
  level (`SPC-0550`). A package-qualified call compares the class's
  constructors, including a class named by a type alias, with
  non-extension source and binary top-level functions from that package.
  If none applies, an applicable object or companion `invoke` supplies
  the call before argument-mapping errors are reported.
- Ambiguity between applicable candidates belongs to theme `06`
  (`K06008`).

## Behaviour

`K11001`–`K11009` and `K11011` have severity `Error`, and `K11010` has
severity `Warning` (`REQ-9200`, configurable and gated by
`vlie_salsa::check_enabled`, `REQ-3915`). Every descriptor in this theme
carries `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`. None of `K11001`–`K11011`
offers a quick fix, because choosing a different overload, supplying or
removing an argument, correcting a parameter label, removing a spread,
moving a trailing lambda inside parentheses, or restructuring
`inline`/`tailrec` recursion has no single evident edit.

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
| `K11011` | `KVarargOutsideParentheses`          | Error   | `kotlinc["VARARG_OUTSIDE_PARENTHESES"]`                   | Inference     | Emitted |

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

- Trigger: `diagnose_kt_mapping_errors` finds that every candidate in
  `KotlinSelection` fails argument mapping with `TooManyArguments` or
  `NoValueForParameter` — covering fixed-arity, defaulted (including
  non-trailing and inherited defaulted parameters), and `vararg`
  (including non-trailing `vararg` parameters) calls. A named argument
  counts as the argument it is, and a trailing lambda binds the call's
  last parameter, after parenthesized arguments as without any. An
  unclosed list that ends right after its `(` or a `,` counts an
  argument there (`SPC-0440`). (REQ-6102)
- Message:
  `"'{0}' expects {1}, but {2} supplied. Add or remove arguments to match '{0}'."`
  where `{1}` names the missing required parameter
  (`a value for parameter '<name>'`) or expected argument bound
  (`1 argument`, `at least N arguments`, `at most N arguments`) and
  `{2}` states the supplied count (`none was`, `N was`, or `N were`).
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`); FIR
  `TOO_MANY_ARGUMENTS`, `NO_VALUE_FOR_PARAMETER`.

### K11003 InapplicableCandidate

- Trigger: `diagnose_kt_call_application` reads the same
  `KotlinSelection` as inference. At least one candidate accepts the
  call's argument mapping (`CandidateMapping::Mapped` or `Unmapped`) and
  none is applicable, or `diagnose_kt_mapping_errors` finds that every
  candidate fails mapping for a non-array spread
  (`CandidateMapping::SpreadOfNonArray`) or mixed overload mapping
  errors that do not agree on a single mapping code. For a Kotlin
  candidate with known parameter shapes,
  `vlie_def::map_kotlin_arguments` maps the supplied positional, named,
  mixed positional-named, `vararg`, and trailing-lambda arguments to
  their value parameters using source declarations (including defaults
  inherited from overridden declarations) or library metadata. A
  defaulted parameter or `vararg` parameter can remain unbound.
  Applicability checks supplied arguments against their mapped types,
  with a Kotlin array type (`kotlin_view::vararg_parameter`) for a named
  or `*spread` `vararg` argument and the element type for a positional
  `vararg` argument. Direct callable-reference arguments whose
  qualifier, enclosing supertypes, and candidate set resolved cleanly
  participate in applicability diagnosis (including single-candidate
  classpath generic calls, overloaded callable-reference arguments whose
  provisional type is `Error` due to disagreeing call targets, and
  overloaded callable references whose complete concrete candidates fit
  no overload of a concrete expected callable type in
  `walk/callable_ref.rs`). On a generic call, callable-reference
  arguments whose formal parameter mentions the callee's type parameters
  are postponed until receiver and non-reference argument constraints
  settle those input types, substituting partially solved types only
  into callable-reference input positions so return-type variables
  remain open for the joint solve; when multiple overloads still match
  an unsolved input type parameter, applicability treats the reference
  as unknown rather than committing prematurely. An `object` or
  companion object qualifier in `Obj::member` is treated as a bound
  callable reference to its singleton instance. Skipped for unresolved
  or incomplete callable-reference arguments, lambda or
  anonymous-function arguments, compound arguments whose type arguments
  contain a function type (such as a `Pair` of a callable reference),
  static-type-reference arguments, and any argument whose type depends
  on an expression containing `Error`, except that a partially completed
  nested Kotlin call recorded in `ctx.nested_calls` or a direct
  judgeable `Expr::MethodRef` is still judged unless one of its own
  child expressions contains an `Error` expression. This check includes
  initializers of referenced immutable locals with inferred types. When
  the only mapping-compatible candidate is a source generic declaration,
  inference handles contradictory constraints through `K10004` or
  `K10005`. Candidates rejected by argument mapping do not affect that
  decision. Generic candidates with platform type parameter occurrences
  use flexible bounds (SPC-0570), so a nullable fallback does not make
  an otherwise compatible Java overload inapplicable. (REQ-6103)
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
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/callable_ref.rs`, and
  `crates/vlie-infer/src/walk/call.rs` for the receiver form); FIR
  `INAPPLICABLE_CANDIDATE`, `NONE_APPLICABLE`.

### K11004 UnknownNamedArgument

- Trigger: `diagnose_kt_mapping_errors` finds that the single candidate
  (or every candidate in `KotlinSelection` at the same argument index
  and label) fails argument mapping with `UnknownNamedArgument`.
  Candidates with defaulted or `vararg` parameters participate, and
  library declarations supply parameter names through Kotlin metadata.
  (REQ-6104)
- Message:
  `"No parameter named '{0}' found on '{1}'. Use the correct parameter name, or a positional argument."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`); FIR
  `NAMED_PARAMETER_NOT_FOUND`.

### K11005 ArgumentPassedTwice

- Trigger: `diagnose_kt_mapping_errors` finds that the single candidate
  (or every candidate in `KotlinSelection` at the same argument index
  and label) fails argument mapping with `ArgumentPassedTwice` or
  `TrailingLambdaAlreadyBound`, including binding a `vararg` parameter
  both positionally and by name or binding the last parameter both
  inside `(...)` and via a trailing lambda. Candidates with defaulted or
  `vararg` parameters participate, and library declarations supply
  parameter names through Kotlin metadata. (REQ-6105)
- Message:
  `"Argument for parameter '{0}' of '{1}' is already assigned. Remove the duplicate argument."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`); FIR
  `ARGUMENT_PASSED_TWICE`.

### K11006 NamedArgumentsNotAllowed

- Trigger: `diagnose_kt_mapping_errors` finds a named argument against a
  candidate declared in Java — either a Java source file or a Java
  bytecode class without `@kotlin.Metadata` (`candidate_is_java` in
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`) — when no
  candidate in `KotlinSelection` maps cleanly (`Mapped` or `Unmapped`).
  On direct-receiver calls where a Java member rejected named arguments
  and no applicable Kotlin extension matched,
  `diagnose_refused_java_named_arguments` emits `K11006` at the first
  named argument. Because `KotlinCandidate` marks Java candidates
  receiving named arguments as inapplicable, an applicable Kotlin
  extension in scope still answers a receiver call without firing
  `K11006`. (REQ-6106)
- Message:
  `"Named arguments are not allowed here: '{0}' has no accessible Kotlin parameter names. Use positional arguments instead."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`); FIR
  `NAMED_ARGUMENTS_NOT_ALLOWED`.

### K11007 MixingNamedAndPositionalArguments

- Trigger: `diagnose_kt_mapping_errors` finds a positional argument
  inside the parentheses after a named argument that isn't in its own
  parameter's position: `f(a = 1, 2)` binds `2` to the second parameter,
  and `f(b = 1, 2)` is reported. With several candidates it reports only
  when every candidate rejects the call with `MixingNamedAndPositional`
  or `UnknownNamedArgument`. A lambda after the parentheses binds the
  last parameter and is never reported. (REQ-6107)
- Message:
  `"A positional argument cannot follow a named argument in the call to '{0}'. Move it before the named arguments, or name it."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`); FIR
  `MIXING_NAMED_AND_POSITIONAL_ARGUMENTS`.

### K11008 NonVarargSpread

- Trigger: `diagnose_kt_mapping_errors` finds an `Expr::Spread` argument
  mapped to a non-`vararg` parameter
  (`CandidateMapping::NonVarargSpread`) when there is a single
  candidate, no candidate declares a `vararg` parameter, or every
  candidate fails with `NonVarargSpread`. The source or metadata
  parameter shape supplies the `vararg` position, including a
  non-trailing position; when Kotlin metadata is unavailable, the
  `vararg` flag and trailing position determine the check. (REQ-6108)
- Message:
  `"The spread operator '*' can only be applied in a vararg position. Remove '*', or call a vararg function."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`); FIR
  `NON_VARARG_SPREAD`.

### K11009 SpreadOfNullableArray

- Trigger: `diagnose_kt_mapping_errors` finds an `Expr::Spread` argument
  targeting a `vararg` parameter whose operand has a `Nullable` array
  type (`CandidateMapping::SpreadOfNullableArray`) when there is a
  single candidate or every candidate fails with
  `SpreadOfNullableArray`. (REQ-6109)
- Message:
  `"Spread of a nullable array is not allowed here. Assert non-null with '!!', or provide a non-null array."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`); FIR
  `SPREAD_OF_NULLABLE`.

### K11010 TailRecursionInTry

- Trigger: when `K11010` is enabled (`vlie_salsa::check_enabled`,
  counting its own check executions, `REQ-3915`), the inference walk
  records calls resolved to their containing function in
  `InferenceResult::self_recursive_calls`; `flow_diagnostics`
  (`crates/vlie-cfg/src/kotlin_flow.rs`) walks the CFG of a `tailrec`
  function, inspects blocks where `block.exception.is_some`, and scans
  `block.ops` for `CfgOp::Expr(call_expr)` entries whose `call_expr` is
  in `infer.self_recursive_calls`. (REQ-6110, REQ-9200)
- Level: `Warning` (configurable).
- Message:
  `"Tail recursion is not supported inside a 'try' block. Move the recursive call out of 'try', or drop 'tailrec'."`
- Emission: flow analysis (`crates/vlie-cfg/src/kotlin_flow.rs`); FIR
  `TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED`.

### K11011 VarargOutsideParentheses

- Trigger: `diagnose_kt_mapping_errors` finds that every candidate in
  `KotlinSelection` fails argument mapping with
  `VarargOutsideParentheses` at the same trailing-lambda argument index
  — a trailing lambda outside `(...)` targeting a `vararg` parameter.
  (REQ-6111)
- Message:
  `"Vararg parameter '{0}' of '{1}' cannot receive a trailing lambda outside parentheses. Move the lambda inside '(...)'."`
- Emission: inference
  (`crates/vlie-infer/src/walk/kotlin_call/diagnostics.rs`,
  `crates/vlie-infer/src/walk/kotlin_call/mapping.rs`); FIR
  `VARARG_OUTSIDE_PARENTHESES`.

### Conditions

Each condition tested for the argument-mapping and applicability codes
(`REQ-9433`). A near miss is a condition `kotlinc` accepts, targeted via
`//! tests:` in a clean fixture.

| Code     | Condition                                           | What the fixture shows                                                                                               |
| -------- | --------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `K11002` | `constructor-too-many-args`                         | a constructor call passing more arguments than the constructor declares                                              |
| `K11002` | `inherited-default-override`                        | near miss: omitting defaulted arguments inherited from an overridden open or interface method                        |
| `K11002` | `instance-overload-not-imported`                    | a named static import excludes an instance overload of matching arity                                                |
| `K11002` | `missing-required-after-default`                    | omitting a required parameter declared after a defaulted parameter                                                   |
| `K11002` | `missing-required-after-vararg`                     | omitting a required parameter declared after a `vararg` parameter                                                    |
| `K11002` | `missing-required-before-default`                   | omitting a required parameter declared before a defaulted parameter                                                  |
| `K11002` | `missing-required-before-vararg`                    | omitting a required parameter declared before a `vararg` parameter                                                   |
| `K11002` | `static-argument-beside-companion`                  | omitting the argument of a static function called through the name of a class with a companion object                |
| `K11002` | `too-many-with-default`                             | passing more arguments than a function with defaults declares                                                        |
| `K11002` | `unclosed-list-too-few`                             | an unclosed list whose arguments and last open place are too few                                                     |
| `K11002` | `unclosed-list-too-few-in-block`                    | an unclosed list that ends after an argument, at the end of a block                                                  |
| `K11002` | `unclosed-list-too-many`                            | an unclosed list whose last open place is one argument too many                                                      |
| `K11003` | `byte-literal-out-of-range`                         | an integer literal out of `Byte` range passed to a `Byte` parameter                                                  |
| `K11003` | `callable-ref-arity-mismatch`                       | a callable reference whose parameter count does not match the callee's function parameter                            |
| `K11003` | `callable-ref-bound-mismatch`                       | a bound callable reference whose parameter type does not fit a generic extension call                                |
| `K11003` | `callable-ref-inapplicable`                         | a callable reference whose parameter type does not match a single callee overload                                    |
| `K11003` | `callable-ref-none-applicable`                      | a callable reference that fits none of several competing callee overloads                                            |
| `K11003` | `callable-ref-overloaded-arg-mismatch`              | an overloaded callable reference passed to an overloaded call where no overload fits                                 |
| `K11003` | `callable-ref-overloaded-mismatch`                  | an overloaded callable reference whose candidates fit none of the expected function type                             |
| `K11003` | `callable-ref-property-mismatch`                    | an unbound property reference whose receiver type does not match the expected parameter type                         |
| `K11003` | `callable-ref-recovery`                             | recovery: a valid inapplicable callable-reference call still reports after earlier unresolved errors                 |
| `K11003` | `callable-ref-reflection-invariance-mismatch`       | a mutable property reference whose value type violates `KMutableProperty1` invariance                                |
| `K11003` | `callable-ref-reflection-kind-mismatch`             | a function passed for `KProperty1` or a property passed for `KFunction1`                                             |
| `K11003` | `callable-ref-reflection-mutability-mismatch`       | a read-only `val` property reference passed for `KMutableProperty1`                                                  |
| `K11003` | `callable-ref-unbound-mismatch`                     | an unbound member callable reference whose receiver type does not fit a generic extension call                       |
| `K11003` | `callable-ref-unknown-input`                        | unknown: a generic call with an unresolved type argument suppresses `K11003` on its callable reference               |
| `K11003` | `callable-ref-unknown-qualifier`                    | unknown: an unresolved callable-reference qualifier or receiver suppresses `K11003`                                  |
| `K11003` | `callable-ref-unknown-supertype`                    | unknown: an enclosing class with an unresolved supertype suppresses `K11003` on an unqualified reference             |
| `K11003` | `capture-without-smart-cast`                        | an object expression capturing a nullable local without preserving the outer smart cast                              |
| `K11003` | `check-after-the-object-expression`                 | a smart cast checked after an object expression does not reach inside it                                             |
| `K11003` | `compare-to`                                        | an inapplicable `compareTo` operator operand type                                                                    |
| `K11003` | `constructor-spread-of-non-array`                   | spreading a non-array expression into a `vararg` constructor parameter                                               |
| `K11003` | `contains`                                          | an inapplicable `contains` operator in an `in` check                                                                 |
| `K11003` | `extensions-of-other-receivers`                     | a receiver call where visible extensions all require other receiver types                                            |
| `K11003` | `generic-call-callable-ref-joint-output-solve`      | near miss: a generic call's callable-reference output participates in the joint solve without early fixation         |
| `K11003` | `generic-call-extension-bound-callable-ref`         | near miss: a bound callable reference selects an extension overload after the generic receiver solves its input type |
| `K11003` | `generic-call-inapplicable-overloaded-callable-ref` | an overloaded bound callable reference on a generic call whose candidates all reject the solved input type           |
| `K11003` | `generic-call-overloaded-bound-callable-ref`        | near miss: an overloaded bound or `object` callable reference resolves cleanly against a generic call's solved input |
| `K11003` | `generic-overloaded-index-get`                      | indexed access `box[u]` on overloaded generic `operator fun get` methods where no overload's bound accepts the index |
| `K11003` | `inapplicable-explicit-and-default-import`          | a receiver call whose arguments match neither an explicitly imported extension nor a default-imported one            |
| `K11003` | `interpolated-literal`                              | a nullable-bounded type parameter passed to `Any` after equality with a literal interpolation                        |
| `K11003` | `library-overloads`                                 | an inapplicable operand against library `compareTo` overloads                                                        |
| `K11003` | `metadata-only-property-of-other-type`              | calling a metadata-only property extension with an incompatible argument                                             |
| `K11003` | `mixed-java-mapped-kotlin-type-mismatch`            | a named call matching a Kotlin overload's parameter name with an incompatible argument type                          |
| `K11003` | `nested-partial-call-match`                         | near miss: a partially completed nested generic call selects a matching overload                                     |
| `K11003` | `nested-partial-call-mismatch`                      | a partially completed nested generic call passed to overloads where no candidate is applicable                       |
| `K11003` | `nested-partial-call-unknown-child`                 | near miss: a partially completed nested generic call whose own argument carries `Error` skips `K11003`               |
| `K11003` | `not-contains`                                      | an inapplicable `contains` operator in a `!in` check                                                                 |
| `K11003` | `nullable-comparison`                               | a nullable argument after equality with a safe call of an unstable platform selector                                 |
| `K11003` | `nullable-entry`                                    | a nullable `when` subject matched against a safe call of an unstable platform selector                               |
| `K11003` | `number-of-indices`                                 | an indexed access whose index count matches no `get` operator                                                        |
| `K11003` | `platform-generic-fallback`                         | near miss: a class-file Java generic overload accepts null with an invariant key                                     |
| `K11003` | `plus`                                              | an inapplicable `plus` operator operand type                                                                         |
| `K11003` | `receiver-spread-of-non-array`                      | spreading a non-array expression into a direct-receiver `vararg` method                                              |
| `K11003` | `spread-boxed-array-for-primitive-vararg`           | spreading `Array<Int>` into a primitive `vararg Int` parameter                                                       |
| `K11003` | `spread-of-non-array`                               | spreading a non-array expression into a `vararg` function parameter                                                  |
| `K11003` | `spread-star-array-mismatch`                        | spreading `Array<*>` into a `vararg String` parameter                                                                |
| `K11003` | `spread-star-array-to-any`                          | near miss: spreading `Array<*>` into a `vararg Any?` parameter                                                       |
| `K11003` | `template`                                          | a nullable-bounded type parameter passed to `Any` after equality with a string template                              |
| `K11003` | `template-entry`                                    | a nullable-bounded `when` subject passed to `Any` after matching a string template                                   |
| `K11003` | `unrelated-types`                                   | alternative smart-cast paths whose common type is inapplicable to the parameter                                      |
| `K11003` | `when-condition`                                    | an inapplicable `contains` operator in a `when` `in` branch                                                          |
| `K11003` | `wrong-type-named-after-default`                    | a named argument after an omitted default whose type does not match the named parameter                              |
| `K11004` | `constructor-unknown-named-arg`                     | a constructor call with a named argument matching no parameter                                                       |
| `K11004` | `unknown-named-with-vararg`                         | an unknown named argument on a `vararg` function                                                                     |
| `K11005` | `constructor-duplicate-named-arg`                   | a constructor call binding the same parameter twice by name                                                          |
| `K11005` | `duplicate-named-with-vararg`                       | binding a parameter twice by name on a `vararg` function                                                             |
| `K11005` | `duplicate-trailing-lambda`                         | a trailing lambda targeting a parameter already bound inside `(...)`                                                 |
| `K11005` | `positional-and-named-vararg`                       | binding a `vararg` parameter both positionally and by name                                                           |
| `K11006` | `constructor-java-bytecode-named-arg`               | passing a named argument to a Java bytecode constructor                                                              |
| `K11006` | `inherited-java-bytecode`                           | passing a named argument to an inherited Java bytecode method                                                        |
| `K11006` | `mixed-java-inapplicable-kotlin-named-arg`          | passing a named argument matching a Java method beside an inapplicable Kotlin overload                               |
| `K11006` | `receiver-java-bytecode-println`                    | passing a named argument to a Java bytecode method (`PrintStream.println`)                                           |
| `K11006` | `receiver-java-bytecode-set-length`                 | passing a named argument to a Java bytecode method (`StringBuilder.setLength`)                                       |
| `K11006` | `receiver-java-refused-unrelated-kotlin-extension`  | a named call to a Java member where an unrelated Kotlin extension does not apply                                     |
| `K11006` | `static-import-java-bytecode-max`                   | passing a named argument to a statically imported Java bytecode method (`Math.max`)                                  |
| `K11006` | `static-java-bytecode-abs`                          | passing a named argument to a static Java bytecode method (`Math.abs`)                                               |
| `K11007` | `out-of-position`                                   | a positional argument following a named argument not in its own position                                             |
| `K11007` | `positional-after-reordered-named-past-default`     | a positional argument after a reordered named argument that skipped a defaulted parameter                            |
| `K11007` | `positional-in-the-parentheses`                     | a positional argument inside `(...)` after a named argument alongside a trailing lambda                              |
| `K11008` | `constructor-non-vararg-spread`                     | spreading an array into a non-`vararg` constructor parameter                                                         |
| `K11008` | `non-vararg-spread-after-vararg`                    | spreading an array into a named non-`vararg` parameter declared after a `vararg` parameter                           |
| `K11009` | `constructor-spread-of-nullable`                    | spreading a nullable array into a `vararg` constructor parameter                                                     |
| `K11009` | `spread-of-nullable-non-trailing-vararg`            | spreading a nullable array into a non-trailing `vararg` parameter                                                    |
| `K11011` | `vararg-trailing-lambda`                            | passing a trailing lambda outside `(...)` to a `vararg` parameter                                                    |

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
- `K11011`: the trailing lambda types against the `vararg` element type
  and the call stays bound.
