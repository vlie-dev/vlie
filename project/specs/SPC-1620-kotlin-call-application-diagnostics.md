---
id: SPC-1620
artifact: spec
status: live
revised: 2027-01-02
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
- `vlie-inference-member-attribution` (`call.rs`),
  `vlie-inference-call-selection` (`kotlin_call_diagnostics.rs`):
  `K11001`–`K11009`, `K11011`.
- `vlie-cfg-queries` (`kotlin_flow.rs`): `K11010`.

## Scope

Theme `11` covers applying a Kotlin call to its arguments: wrong
argument count, no applicable overload, named-argument misuse, spread
and vararg shape, trailing lambda placement outside parentheses on a
`vararg` parameter, and the `inline` and `tailrec` call rules. All
eleven descriptors (`K11001` through `K11011`) are implemented and
emitted.

## Boundary

- `K11001` through `K11009` and `K11011` are model by-products of the
  `inference` walk (`vlie-inference-bodies`); `K11010` is emitted by
  flow analysis (`vlie-cfg-queries`).
- For Kotlin, scope-resolved calls (implicit-receiver or bare calls,
  extension functions, local or top-level functions, and dotted calls of
  lexical receiver-function values) emit `K11002` through `K11009` and
  `K11011` via `diagnose_kt_call_application`, reading the
  argument-mapping and applicability outcomes stored on
  `KotlinSelection`. An explicit or implicit value receiver whose type,
  reachable upper bound, or inheritance hierarchy is incomplete leaves
  extension selection inconclusive (`SPC-0550`). A bare recovery
  extension call also considers incomplete enclosing implicit receivers.
  Recovery extension candidates cannot establish an argument application
  error in these cases. Direct-receiver calls (`obj.method(...)` on a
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
  named arguments to Java source and bytecode callees without Kotlin
  parameter names (`K11006`). A Java method that overrides a Kotlin
  function, a mapped builtin's included, has the parameter names of the
  nearest one and not its own. Where it overrides two functions, neither
  of which overrides the other, a parameter they name differently has no
  name. Thus `ArrayList.add(index = ..., element = ...)` maps the
  parameters of `MutableList.add`, including when reached through a
  Kotlin binary subclass. Spread operands keep their Kotlin array type
  (normalizing raw JVM arrays) and check compatibility against the
  `vararg` parameter's array type (`kotlin_view::vararg_parameter`),
  rejecting non-array spreads and incompatible array element or
  primitive/boxed array types. A candidate whose argument mapping fails
  is inapplicable; the selected candidate carries its mapped
  call-site-ordered parameter types once into the check phase.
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
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`. None of
`K11001`–`K11011` offers a `quickfix` code action, because choosing a
different overload, supplying or removing an argument, correcting a
parameter label, removing a spread, moving a trailing lambda inside
parentheses, or restructuring `inline`/`tailrec` recursion has no single
evident edit.

| Code     | Descriptor                           | Level   | Counterpart                                                                      | Stage         | Status  |
| -------- | ------------------------------------ | ------- | -------------------------------------------------------------------------------- | ------------- | ------- |
| `K11001` | `KRecursionInInline`                 | Error   | `kotlinc["RECURSION_IN_INLINE"]`                                                 | Inference     | Emitted |
| `K11002` | `KInvalidArgumentCount`              | Error   | `kotlinc["TOO_MANY_ARGUMENTS", "NO_VALUE_FOR_PARAMETER"]`                        | Inference     | Emitted |
| `K11003` | `KInapplicableCandidate`             | Error   | `kotlinc["INAPPLICABLE_CANDIDATE", "NONE_APPLICABLE", "ARGUMENT_TYPE_MISMATCH"]` | Inference     | Emitted |
| `K11004` | `KUnknownNamedArgument`              | Error   | `kotlinc["NAMED_PARAMETER_NOT_FOUND"]`                                           | Inference     | Emitted |
| `K11005` | `KArgumentPassedTwice`               | Error   | `kotlinc["ARGUMENT_PASSED_TWICE"]`                                               | Inference     | Emitted |
| `K11006` | `KNamedArgumentsNotAllowed`          | Error   | `kotlinc["NAMED_ARGUMENTS_NOT_ALLOWED"]`                                         | Inference     | Emitted |
| `K11007` | `KMixingNamedAndPositionalArguments` | Error   | `kotlinc["MIXING_NAMED_AND_POSITIONAL_ARGUMENTS"]`                               | Inference     | Emitted |
| `K11008` | `KNonVarargSpread`                   | Error   | `kotlinc["NON_VARARG_SPREAD"]`                                                   | Inference     | Emitted |
| `K11009` | `KSpreadOfNullableArray`             | Error   | `kotlinc["SPREAD_OF_NULLABLE"]`                                                  | Inference     | Emitted |
| `K11010` | `KTailRecursionInTry`                | Warning | `kotlinc["TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED"]`                              | Flow analysis | Emitted |
| `K11011` | `KVarargOutsideParentheses`          | Error   | `kotlinc["VARARG_OUTSIDE_PARENTHESES"]`                                          | Inference     | Emitted |

### K11001 RecursionInInline

- Trigger: a resolved call inside an `inline` function targets that same
  enclosing top-level function or class method; emitted at the call,
  including an extension called through a lambda receiver. This check
  detects direct self-recursion only and does not trace mutual recursion
  across multiple inline functions. (REQ-6101)
- Message:
  `"An 'inline' function cannot call itself recursively. Remove 'inline', or restructure the recursion."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`);
  FIR `RECURSION_IN_INLINE`.

### K11002 InvalidArgumentCount

- Trigger: `diagnose_kt_mapping_errors` finds that every candidate in
  `KotlinSelection` fails argument mapping with `TooManyArguments` or
  `NoValueForParameter` — covering fixed-arity, defaulted (including
  non-trailing and inherited defaulted parameters), and `vararg`
  (including non-trailing `vararg` parameters) calls. Scope-resolved
  receiver calls require conclusive extension selection. A named
  argument counts as the argument it is, and a trailing lambda binds the
  call's last parameter, after parenthesized arguments as without any.
  An unclosed list that ends right after its `(` or a `,` counts an
  argument there (`SPC-0440`). (REQ-6102) A function value supplies its
  built-in invoke signature, including its explicit or implicit receiver
  parameter. If no callable or extension candidate applies, the function
  value's signature owns the arity diagnostic before JVM FunctionN
  member recovery.
- Message:
  `"'{0}' expects {1}, but {2} supplied. Add or remove arguments to match '{0}'."`
  where `{1}` names the missing required parameter
  (`a value for parameter '<name>'`) or expected argument bound
  (`1 argument`, `at least N arguments`, `at most N arguments`) and
  `{2}` states the supplied count (`none was`, `N was`, or `N were`).
- Emission: inference
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`);
  FIR `TOO_MANY_ARGUMENTS`, `NO_VALUE_FOR_PARAMETER`.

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
  as unknown rather than committing prematurely. A singleton object or
  explicit companion qualifier binds instance members and extensions
  while retaining static members and nested constructors in its
  classifier scope. A nullable singleton qualifier is an unbound type
  qualifier. Skipped for unresolved or incomplete callable-reference
  arguments, lambda or anonymous-function arguments whose input shape is
  compatible or unknown, compound arguments whose type arguments contain
  a function type (such as a `Pair` of a callable reference),
  static-type-reference arguments, and any argument whose type depends
  on an expression containing `Error`, except that a partially completed
  nested Kotlin call recorded in `ctx.nested_calls` or a direct
  judgeable `Expr::MethodRef` is still judged unless one of its own
  child expressions contains an `Error` expression. This check includes
  initializers of referenced immutable locals with inferred types. When
  the only mapping-compatible candidate is a generic declaration needing
  inference, contradictory constraints are handled through `K10004` or
  `K10005`. If the call writes resolved type arguments matching the
  declaration's type-parameter count, its effective parameter types
  already carry those arguments and applicability reports `K11003` for
  incompatible value arguments. Invocation inference checks the written
  type arguments against their declared bounds. Candidates rejected by
  argument mapping do not affect that decision. After explicit receiver
  fixation in a builder body, a later argument incompatible with the
  fixed parameter is rejected by ordinary applicability (SPC-0560).
  Generic candidates with platform type parameter occurrences use
  flexible bounds (SPC-0570), so a nullable fallback does not make an
  otherwise compatible Java overload inapplicable. Receiver type
  arguments substituted into unannotated Java member parameter
  occurrences retain the flexible bounds (SPC-0510), including nested
  invariant arguments. Where the substituted occurrence is flexible,
  both nullable and non-null forms of the matching type can satisfy it.
  Java members that override a Kotlin member or carry predefined JDK
  qualifiers use their enhanced signature before receiver substitution.
  Inherited qualifiers follow the overriding owner's supertype arguments
  and are merged across declarations (SPC-0530). For a single mapped
  recovery candidate, a null literal rejected by a non-null effective
  parameter or vararg element is diagnosed as `K12002`
  (`NULL_FOR_NONNULL_TYPE`) at the literal (SPC-1630). (REQ-6103)
- A selected value argument in a builder body may contribute an upper
  bound while its type is open. If completion settles that variable from
  incompatible lower bounds, replay its deferred assignability check and
  report `K11003` at the argument's owning call.
- If an ordinary candidate's proper argument constraint contradicts the
  body's existing consistent component, the candidate is inapplicable.
  Recovery reports `K11003` at that call and leaves its new argument
  bounds out of the body's component. An unresolved formal's placeholder
  nullability does not establish a separate nullability diagnostic.
- The applicability diagnostic covers the call. Several incompatible
  arguments to one candidate, including multiple `vararg` elements,
  produce one `K11003` at that call.
- A written receiver call whose member lookup falls back after no
  applicable member or extension uses this same applicability diagnosis
  on its selected type's candidates. The receiver hierarchy must resolve
  in full, and a mapped Java receiver is checked through its own view.
- Trigger, receiver form: an access through a receiver that no member
  and no extension in scope takes, where two or more candidates of the
  name all take other receivers: extensions in scopes other than the
  default imports or among the members of an implicit receiver, and,
  counted as one, the values of a function type with a receiver that an
  implicit receiver's property or the scope gives (`receiver_miss`,
  `SPC-1570`). A call counts the extension functions and those values; a
  property read or write counts the extension properties and functions.
- Trigger, operator form: several `operator` functions of the name take
  the receiver, and none takes the operands. Functions that take another
  number of arguments don't count beside one that takes this number. One
  extension that takes the receiver and not the operand reports too, and
  one member doesn't. (`operator_selection::report`, `SPC-0560`,
  REQ-6456)
- Message:
  `"None of the candidates for '{0}' is applicable to the given arguments. Adjust the argument types, or call a matching overload."`
- Emission: inference
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-expression-disambiguation/src/callable_ref_mod.rs`,
  and for the receiver form
  `crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`
  for a call and
  `crates/infer/vlie-inference-receiver-lookup/src/lib.rs` for a
  property access); FIR `INAPPLICABLE_CANDIDATE`, `NONE_APPLICABLE`.

A direct Kotlin lambda argument takes its extension receiver from its
expected function type. A mismatched written input count can establish
inapplicability independently of the body's type, including an explicit
empty parameter list for a nonzero-parameter target. After the
applicable constructor, receiver and invoke searches, a sole mapped
declaration supplies the receiver and result context for the rejected
literal. A branching call argument can produce a function value whose
first positional parameter represents the contextual receiver.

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
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`);
  FIR `NAMED_PARAMETER_NOT_FOUND`.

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
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`);
  FIR `ARGUMENT_PASSED_TWICE`.

### K11006 NamedArgumentsNotAllowed

- Trigger: `diagnose_kt_mapping_errors` finds a named argument against a
  candidate declared in Java — either a Java source file or a Java
  bytecode class without `@kotlin.Metadata` (`candidate_is_java` in
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`)
  — without accessible Kotlin parameter names, when no candidate in
  `KotlinSelection` maps cleanly (`Mapped` or `Unmapped`). On
  direct-receiver calls where a Java member rejected named arguments and
  no applicable Kotlin extension matched,
  `diagnose_refused_java_named_arguments` emits `K11006` at the first
  named argument. Because `KotlinCandidate` marks Java candidates
  without Kotlin parameter names receiving named arguments as
  inapplicable, an applicable Kotlin extension in scope still answers a
  receiver call without firing `K11006`. (REQ-6106)
- Message:
  `"Named arguments are not allowed here: '{0}' has no accessible Kotlin parameter names. Use positional arguments instead."`
- Emission: inference
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`);
  FIR `NAMED_ARGUMENTS_NOT_ALLOWED`.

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
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`);
  FIR `MIXING_NAMED_AND_POSITIONAL_ARGUMENTS`.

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
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`);
  FIR `NON_VARARG_SPREAD`.

### K11009 SpreadOfNullableArray

- Trigger: `diagnose_kt_mapping_errors` finds an `Expr::Spread` argument
  targeting a `vararg` parameter whose operand has a `Nullable` array
  type (`CandidateMapping::SpreadOfNullableArray`) when there is a
  single candidate or every candidate fails with
  `SpreadOfNullableArray`. (REQ-6109)
- Message:
  `"Spread of a nullable array is not allowed here. Assert non-null with '!!', or provide a non-null array."`
- Emission: inference
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`);
  FIR `SPREAD_OF_NULLABLE`.

### K11010 TailRecursionInTry

- Trigger: when `K11010` is enabled (`vlie_salsa::check_enabled`,
  counting its own check executions, `REQ-3915`), the inference walk
  records calls resolved to their containing function in
  `InferenceResult::self_recursive_calls`; `flow_diagnostics`
  (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`) walks the CFG
  of a `tailrec` function, inspects blocks where
  `block.exception.is_some`, and scans `block.ops` for
  `CfgOp::Expr(call_expr)` entries whose `call_expr` is in
  `infer.self_recursive_calls`. (REQ-6110, REQ-9200)
- Level: `Warning` (configurable).
- Message:
  `"Tail recursion is not supported inside a 'try' block. Move the recursive call out of 'try', or drop 'tailrec'."`
- Emission: flow analysis
  (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`); FIR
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
  (`crates/infer/vlie-inference-call-selection/src/kotlin_call_diagnostics.rs`,
  `crates/infer/vlie-inference-candidate-preparation/src/kotlin_call_mapping.rs`);
  FIR `VARARG_OUTSIDE_PARENTHESES`.

### Conditions

The conditions below identify the diagnostic rule and its fixture
coverage (`REQ-9433`).

| Code     | Condition                                                     | Kind        | What the fixture shows                                                                                                                                                            |
| -------- | ------------------------------------------------------------- | ----------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K11001` | -                                                             | binary      | Inline recursion requires the source call graph; a binary body is not inspected.                                                                                                  |
| `K11001` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11001` | `call-tower-review-diagnostics`                               | fires       | Call Tower Review Diagnostics.                                                                                                                                                    |
| `K11001` | `inline-calling-other`                                        | near-miss   | Inline Calling Other.                                                                                                                                                             |
| `K11001` | `inline-method-self-recursion`                                | fires       | Inline Method Self Recursion.                                                                                                                                                     |
| `K11001` | `inline-self-recursion`                                       | fires       | Inline Self Recursion.                                                                                                                                                            |
| `K11001` | `non-inline-recursion`                                        | near-miss   | Non Inline Recursion.                                                                                                                                                             |
| `K11001` | `recovery`                                                    | recovery    | A later independent initializer is checked after the reported error.                                                                                                              |
| `K11001` | `unknown-callee`                                              | unknown     | An unresolved callee cannot establish an inline recursion edge.                                                                                                                   |
| `K11001` | `property-not-invoked`                                        | near-miss   | A property read adds no recursive call edge.                                                                                                                                      |
| `K11002` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11002` | `constructor-argument-mapping`                                | near-miss   | Constructor Argument Mapping.                                                                                                                                                     |
| `K11002` | `constructor-beside-factory-function`                         | near-miss   | Constructor Beside Factory Function.                                                                                                                                              |
| `K11002` | `constructor-comes-before-companion-invoke`                   | near-miss   | Constructor Comes Before Companion Invoke.                                                                                                                                        |
| `K11002` | `constructor-too-many-args`                                   | fires       | a constructor call passing more arguments than the constructor declares                                                                                                           |
| `K11002` | `correct-arity`                                               | near-miss   | Correct Arity.                                                                                                                                                                    |
| `K11002` | `default-call-with-unknown-initializer`                       | unknown     | Default Call With Unknown Initializer.                                                                                                                                            |
| `K11002` | `default-param-omitted`                                       | near-miss   | Default Param Omitted.                                                                                                                                                            |
| `K11002` | `default-parameter-changes-are`                               | near-miss   | Default Parameter Changes Are.                                                                                                                                                    |
| `K11002` | `explicit-type-argument-recovery-and-mapping`                 | recovery    | Recovery keeps the candidate with the matching type-parameter count and diagnoses its incompatible value arguments or wrong arity.                                                |
| `K11002` | `extension-over-member-of-another-arity`                      | near-miss   | Extension Over Member Of Another Arity.                                                                                                                                           |
| `K11002` | `factory-function-beside-interface-arity`                     | fires       | Factory Function Beside Interface Arity.                                                                                                                                          |
| `K11002` | `function-value-invoke-over-unfit-extension`                  | fires       | A function value refuses the argument count despite an unrelated extension `invoke`; a malformed receiver call has one argument-mapping report.                                   |
| `K11002` | `generic-companion-call-overloaded-reference`                 | near-miss   | A generic companion invoke accepts mapped callback arguments with explicit type arguments.                                                                                        |
| `K11002` | `generic-constructor-infers-arguments`                        | near-miss   | Generic Constructor Infers Arguments.                                                                                                                                             |
| `K11002` | `generic-library-call-with-one-arity-match`                   | binary      | An explicitly instantiated library vararg accepts the argument count; incompatible element types are a call-application error.                                                    |
| `K11002` | `hidden-receiver-property-getter-near-miss`                   | fires       | Hidden Receiver Property Getter Near Miss.                                                                                                                                        |
| `K11002` | `hidden-receiver-property-getter-sibling-near-miss`           | fires       | Hidden Receiver Property Getter Sibling Near Miss.                                                                                                                                |
| `K11002` | `implicit-and-local-constructors-are`                         | near-miss   | Implicit And Local Constructors Are.                                                                                                                                              |
| `K11002` | `implicit-project-configurations-near-miss`                   | fires       | Implicit Project Configurations Near Miss.                                                                                                                                        |
| `K11002` | `implicit-receiver-getter-over-static-field`                  | near-miss   | Implicit Receiver Getter Over Static Field.                                                                                                                                       |
| `K11002` | `implicit-receiver-method-does-not-shadow-extension-property` | fires       | Implicit Receiver Method Does Not Shadow Extension Property.                                                                                                                      |
| `K11002` | `inherited-default-override`                                  | near-miss   | near miss: omitting defaulted arguments inherited from an overridden open or interface method                                                                                     |
| `K11002` | `inherited-invoke-of-implicit-factory-result`                 | near-miss   | A companion extension factory with an omitted return type produces a function interface whose inherited zero-argument invoke is applicable.                                       |
| `K11002` | `instance-overload-not-imported`                              | fires       | a named static import excludes an instance overload of matching arity                                                                                                             |
| `K11002` | `java-interface-constructor`                                  | near-miss   | Java Interface Constructor.                                                                                                                                                       |
| `K11002` | `local-and-invoke-mapping`                                    | near-miss   | Local And Invoke Mapping.                                                                                                                                                         |
| `K11002` | `missing-required-after-default`                              | fires       | omitting a required parameter declared after a defaulted parameter                                                                                                                |
| `K11002` | `missing-required-after-vararg`                               | fires       | omitting a required parameter declared after a `vararg` parameter                                                                                                                 |
| `K11002` | `missing-required-before-default`                             | fires       | omitting a required parameter declared before a defaulted parameter                                                                                                               |
| `K11002` | `missing-required-before-vararg`                              | fires       | omitting a required parameter declared before a `vararg` parameter                                                                                                                |
| `K11002` | `package-qualified-binary-alias-constructor`                  | binary      | Package Qualified Binary Alias Constructor.                                                                                                                                       |
| `K11002` | `package-qualified-constructor-beside-function`               | near-miss   | Package Qualified Constructor Beside Function.                                                                                                                                    |
| `K11002` | `receiver-named-and-default-overload-selection`               | near-miss   | Receiver Named And Default Overload Selection.                                                                                                                                    |
| `K11002` | `source-overloads-with-defaults-are`                          | near-miss   | Source Overloads With Defaults Are.                                                                                                                                               |
| `K11002` | `static-argument-beside-companion`                            | fires       | omitting the argument of a static function called through the name of a class with a companion object                                                                             |
| `K11002` | `stdlib-replace-char-default`                                 | near-miss   | Stdlib Replace Char Default.                                                                                                                                                      |
| `K11002` | `stdlib-replace-explicit-argument`                            | near-miss   | Stdlib Replace Explicit Argument.                                                                                                                                                 |
| `K11002` | `stdlib-replace-first-default`                                | near-miss   | Stdlib Replace First Default.                                                                                                                                                     |
| `K11002` | `stdlib-replace-string-default`                               | near-miss   | Stdlib Replace String Default.                                                                                                                                                    |
| `K11002` | `stdlib-split-vararg-defaults-are`                            | near-miss   | Stdlib Split Vararg Defaults Are.                                                                                                                                                 |
| `K11002` | `string-replace-char-default`                                 | near-miss   | String Replace Char Default.                                                                                                                                                      |
| `K11002` | `string-replace-explicit`                                     | near-miss   | String Replace Explicit.                                                                                                                                                          |
| `K11002` | `string-replace-first-default`                                | near-miss   | String Replace First Default.                                                                                                                                                     |
| `K11002` | `string-replace-text-default`                                 | near-miss   | String Replace Text Default.                                                                                                                                                      |
| `K11002` | `suspend-extension-with-default-and-vararg`                   | near-miss   | Suspend Extension With Default And Vararg.                                                                                                                                        |
| `K11002` | `syntax-recovery`                                             | recovery    | Syntax errors in an argument list leave arity checking available.                                                                                                                 |
| `K11002` | `too-few-arguments`                                           | fires       | Too Few Arguments.                                                                                                                                                                |
| `K11002` | `too-many-arguments`                                          | fires       | Too Many Arguments.                                                                                                                                                               |
| `K11002` | `too-many-with-default`                                       | fires       | passing more arguments than a function with defaults declares                                                                                                                     |
| `K11002` | `top-level-default-param`                                     | near-miss   | Top Level Default Param.                                                                                                                                                          |
| `K11002` | `top-level-too-few-arguments`                                 | fires       | Top Level Too Few Arguments.                                                                                                                                                      |
| `K11002` | `unclosed-list-too-few-in-block`                              | fires       | an unclosed list that ends after an argument, at the end of a block                                                                                                               |
| `K11002` | `unclosed-list-too-few`                                       | fires       | an unclosed list whose arguments and last open place are too few                                                                                                                  |
| `K11002` | `unclosed-list-too-many`                                      | fires       | an unclosed list whose last open place is one argument too many                                                                                                                   |
| `K11002` | `unknown-receiver-ignores-plain-function`                     | unknown     | Unknown Receiver Ignores Plain Function.                                                                                                                                          |
| `K11002` | `unknown-receiver-member-call`                                | unknown     | Unknown Receiver Member Call.                                                                                                                                                     |
| `K11002` | `unknown-receiver`                                            | fires       | Recovery when an explicit or implicit receiver has an unresolved bound or incomplete class hierarchy                                                                              |
| `K11002` | `inherited-provider-setter-arity`                             | fires       | An inherited overloaded Java provider setter receives two arguments where every overload accepts one.                                                                             |
| `K11002` | `captured-list-function-invoke-arity`                         | fires       | A captured zero-argument function has a known invoke signature and rejects a supplied argument.                                                                                   |
| `K11002` | `inherited-provider-setter-valid`                             | near-miss   | The one-argument provider and value overloads resolve through an inherited Java property interface.                                                                               |
| `K11002` | `aliased-generic-provider-safe-call`                          | fires       | An aliased Java provider takes no argument to its getter, even through a safe call.                                                                                               |
| `K11002` | `inherited-executor-invoke-all`                               | fires       | The generic inherited executor method requires its callable collection.                                                                                                           |
| `K11002` | `inherited-provider-property-setter`                          | fires       | The setter of an inherited generic property requires one value or provider argument.                                                                                              |
| `K11002` | `binary-compiler-companion-registration-arity`                | near-miss   | A single-argument generic member extension on a binary companion remains applicable beside an inherited instance method taking an additional argument.                            |
| `K11002` | `java-arrays-nullable-object-element`                         | fires       | An object-array hash call omits its array argument. Java array equality and hashing accept Kotlin arrays with nullable reference elements.                                        |
| `K11002` | `missing-transaction-callback`                                | fires       | An overriding generic method requires its transaction callback argument.                                                                                                          |
| `K11002` | `reflective-vararg-invocation-on-smart-cast-receiver`         | fires       | A reflective invocation omits its required instance argument. Calls on a smart-cast reflective method receiver with the instance and spread or ordinary vararg arguments succeed. |
| `K11002` | `inherited-javaexec-main-class-setter`                        | near-miss   | A Java generic property inherited through a task superclass accepts its value setter overload.                                                                                    |
| `K11003` | `anonymous-function-receiver-overload`                        | `near-miss` | Anonymous functions have compatible total inputs for ordinary, extension-function and SAM targets.                                                                                |
| `K11003` | `lambda-receiver-extra-parameter`                             | fires       | A lambda literal declares an extra value parameter where the expected function type supplies an extension receiver.                                                               |
| `K11003` | `constructor-function-callback-recovery`                      | near-miss   | The applicable constructor supplies a receiver callback when a same-named function rejects its written parameter count.                                                           |
| `K11003` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11003` | `alias-carries-condition`                                     | fires       | A condition on a typed mutable copy or unstable alias does not narrow the argument to the required type.                                                                          |
| `K11003` | `alias-in-closure`                                            | fires       | An alias whose identity can change at a closure read does not establish the smart cast required by a call.                                                                        |
| `K11003` | `alias-written-by-closure`                                    | fires       | The guarded alias remains nullable because a capturing assignment can change its identity.                                                                                        |
| `K11003` | `argument-type-mismatch`                                      | fires       | Argument Type Mismatch.                                                                                                                                                           |
| `K11003` | `builtins-are-java-serializable`                              | fires       | Builtins Are Java Serializable.                                                                                                                                                   |
| `K11003` | `byte-literal-out-of-range`                                   | fires       | an integer literal out of `Byte` range passed to a `Byte` parameter                                                                                                               |
| `K11003` | `call-on-primitive-receiver`                                  | near-miss   | Call On Primitive Receiver.                                                                                                                                                       |
| `K11003` | `callable-ref-arity-mismatch`                                 | fires       | a callable reference whose parameter count does not match the callee's function parameter                                                                                         |
| `K11003` | `callable-ref-bound-mismatch`                                 | fires       | a bound callable reference whose parameter type does not fit a generic extension call                                                                                             |
| `K11003` | `callable-ref-inapplicable`                                   | fires       | a callable reference whose parameter type does not match a single callee overload                                                                                                 |
| `K11003` | `callable-ref-none-applicable`                                | fires       | a callable reference that fits none of several competing callee overloads                                                                                                         |
| `K11003` | `callable-ref-of-class-name`                                  | fires       | an unbound reference through a class name where a bound one fits; near miss: an `object` name binds it                                                                            |
| `K11003` | `callable-ref-overloaded-arg-mismatch`                        | fires       | an overloaded callable reference passed to an overloaded call where no overload fits                                                                                              |
| `K11003` | `callable-ref-overloaded-mismatch`                            | fires       | an overloaded callable reference whose candidates fit none of the expected function type                                                                                          |
| `K11003` | `callable-ref-property-mismatch`                              | fires       | an unbound property reference whose receiver type does not match the expected parameter type                                                                                      |
| `K11003` | `callable-ref-recovery`                                       | recovery    | recovery: a valid inapplicable callable-reference call still reports after earlier unresolved errors                                                                              |
| `K11003` | `callable-ref-reflection-invariance-mismatch`                 | fires       | a mutable property reference whose value type violates `KMutableProperty1` invariance                                                                                             |
| `K11003` | `callable-ref-reflection-kind-mismatch`                       | fires       | a function passed for `KProperty1` or a property passed for `KFunction1`                                                                                                          |
| `K11003` | `callable-ref-reflection-mutability-mismatch`                 | fires       | a read-only `val` property reference passed for `KMutableProperty1`                                                                                                               |
| `K11003` | `callable-ref-unbound-mismatch`                               | fires       | an unbound member callable reference whose receiver type does not fit a generic extension call                                                                                    |
| `K11003` | `callable-ref-unknown-input`                                  | unknown     | unknown: a generic call with an unresolved type argument suppresses `K11003` on its callable reference                                                                            |
| `K11003` | `callable-ref-unknown-qualifier`                              | unknown     | unknown: an unresolved callable-reference qualifier or receiver suppresses `K11003`                                                                                               |
| `K11003` | `callable-ref-unknown-supertype`                              | unknown     | unknown: an enclosing class with an unresolved supertype suppresses `K11003` on an unqualified reference                                                                          |
| `K11003` | `capture-without-smart-cast`                                  | fires       | an object expression capturing a nullable local without preserving the outer smart cast                                                                                           |
| `K11003` | `check-after-the-object-expression`                           | fires       | a smart cast checked after an object expression does not reach inside it                                                                                                          |
| `K11003` | `common-inherited-call-in-platform-view`                      | fires       | Common Inherited Call In Platform View.                                                                                                                                           |
| `K11003` | `companion-invoke-of-a-class-name`                            | near-miss   | Companion Invoke Of A Class Name.                                                                                                                                                 |
| `K11003` | `compare-to`                                                  | fires       | an inapplicable `compareTo` operator operand type                                                                                                                                 |
| `K11003` | `constructor-spread-of-non-array`                             | fires       | spreading a non-array expression into a `vararg` constructor parameter                                                                                                            |
| `K11003` | `contains`                                                    | fires       | an inapplicable `contains` operator in an `in` check                                                                                                                              |
| `K11003` | `explicit-empty-parameter-list-takes-no-parameter`            | fires       | An explicit empty parameter list rejects a one-parameter callback even when its body has an unresolved reference.                                                                 |
| `K11003` | `explicit-library-type-argument-mismatch`                     | binary      | A library vararg candidate accepts the argument count, but its written type argument excludes the supplied element types.                                                         |
| `K11003` | `explicit-member-type-argument-mismatch`                      | fires       | A source member's written type argument fixes the formal type before its supplied argument is checked.                                                                            |
| `K11003` | `explicit-receiver`                                           | fires       | A written member call through an explicit receiver or super has an incompatible argument type.                                                                                    |
| `K11003` | `explicit-type-argument-callback-targeting`                   | near-miss   | Explicit Type Argument Callback Targeting.                                                                                                                                        |
| `K11003` | `explicit-type-argument-recovery`                             | recovery    | An overloaded call recovers through the declaration whose type-parameter count fits, reporting its incompatible value argument.                                                   |
| `K11003` | `explicit-type-argument-selects-generic-overload`             | near-miss   | Explicit Type Argument Selects Generic Overload.                                                                                                                                  |
| `K11003` | `explicit-type-arguments-type-a-lambda`                       | near-miss   | Explicit Type Arguments Type A Lambda.                                                                                                                                            |
| `K11003` | `extension-invoke-of-a-function-value`                        | fires       | an extension `invoke` takes the function value and not the arguments, whose number the value refuses                                                                              |
| `K11003` | `extensions-of-other-receivers`                               | fires       | A receiver call or property access where visible extensions all require other receiver types                                                                                      |
| `K11003` | `factory-function-takes-leading-vararg`                       | near-miss   | Factory Function Takes Leading Vararg.                                                                                                                                            |
| `K11003` | `factory-function-takes-trailing-lambda`                      | near-miss   | Factory Function Takes Trailing Lambda.                                                                                                                                           |
| `K11003` | `failed-overload-navigation`                                  | fires       | Failed Overload Navigation.                                                                                                                                                       |
| `K11003` | `function-type-supertype-argument`                            | near-miss   | Function Type Supertype Argument.                                                                                                                                                 |
| `K11003` | `generated-companion-serializer-local-meta`                   | near-miss   | Generated Companion Serializer Local Meta.                                                                                                                                        |
| `K11003` | `generated-companion-serializer-review`                       | near-miss   | Generated Companion Serializer Review.                                                                                                                                            |
| `K11003` | `generated-companion-serializer-siblings`                     | near-miss   | Generated Companion Serializer Siblings.                                                                                                                                          |
| `K11003` | `generated-companion-serializer`                              | near-miss   | Generated Companion Serializer.                                                                                                                                                   |
| `K11003` | `generic-overloaded-index-get`                                | fires       | indexed access `box[u]` on overloaded generic `operator fun get` methods where no overload's bound accepts the index                                                              |
| `K11003` | `generic-overloaded-get-bound`                                | fires       | a direct call to overloaded generic `operator fun get` methods where no overload's bound accepts the argument                                                                     |
| `K11003` | `hidden-receiver-property-getter-sibling`                     | near-miss   | Hidden Receiver Property Getter Sibling.                                                                                                                                          |
| `K11003` | `hidden-receiver-property-getter`                             | near-miss   | Hidden Receiver Property Getter.                                                                                                                                                  |
| `K11003` | `implicit-project-configurations-calls`                       | near-miss   | Implicit Project Configurations Calls.                                                                                                                                            |
| `K11003` | `inapplicable-explicit-and-default-import`                    | fires       | a receiver call whose arguments match neither an explicitly imported extension nor a default-imported one                                                                         |
| `K11003` | `inherited-more-specific-member-is-selected`                  | near-miss   | Inherited More Specific Member Is Selected.                                                                                                                                       |
| `K11003` | `inline-only-stdlib-member-result-is-accepted`                | near-miss   | Inline Only Stdlib Member Result Is Accepted.                                                                                                                                     |
| `K11003` | `integer-literal-takes-integral-parameter-type`               | near-miss   | Integer Literal Takes Integral Parameter Type.                                                                                                                                    |
| `K11003` | `interpolated-literal`                                        | fires       | a nullable-bounded type parameter passed to `Any` after equality with a literal interpolation, below 2.5                                                                          |
| `K11003` | `java-call-of-bounded-kotlin-generic-violates-bound`          | near-miss   | Java Call Of Bounded Kotlin Generic Violates Bound.                                                                                                                               |
| `K11003` | `java-collection-of-collections-fits-kotlin-parameter`        | fires       | Java Collection Of Collections Fits Kotlin Parameter.                                                                                                                             |
| `K11003` | `java-implicit-lambda-against-kotlin-overloads-is-ambiguous`  | near-miss   | Java Implicit Lambda Against Kotlin Overloads Is Ambiguous.                                                                                                                       |
| `K11003` | `java-inner-class-member-type-arguments`                      | near-miss   | Java Inner Class Member Type Arguments.                                                                                                                                           |
| `K11003` | `java-lambda-result-against-kotlin-generic-target`            | near-miss   | Java Lambda Result Against Kotlin Generic Target.                                                                                                                                 |
| `K11003` | `lambda-for-an-inherited-function-type-parameter`             | near-miss   | Lambda For An Inherited Function Type Parameter.                                                                                                                                  |
| `K11003` | `library-overloads`                                           | fires       | an inapplicable operand against library `compareTo` overloads                                                                                                                     |
| `K11003` | `literal-and-mapped-arguments`                                | near-miss   | Literal And Mapped Arguments.                                                                                                                                                     |
| `K11003` | `matching-argument-type`                                      | near-miss   | Matching Argument Type.                                                                                                                                                           |
| `K11003` | `member-argument-type-mismatch`                               | fires       | Member Argument Type Mismatch.                                                                                                                                                    |
| `K11003` | `metadata-only-property-of-other-type`                        | fires       | calling a metadata-only property extension with an incompatible argument                                                                                                          |
| `K11003` | `metadata-only-property-read-is-typed-by-its-metadata`        | near-miss   | Metadata Only Property Read Is Typed By Its Metadata.                                                                                                                             |
| `K11003` | `mixed-java-mapped-kotlin-type-mismatch`                      | fires       | a named call matching a Kotlin overload's parameter name with an incompatible argument type                                                                                       |
| `K11003` | `nested-partial-call-match`                                   | near-miss   | near miss: a partially completed nested generic call selects a matching overload                                                                                                  |
| `K11003` | `generic-callback-labeled-return`                             | near-miss   | Labeled returns in a generic callback take a covariant result type fixed by a callable reference and the body tail.                                                               |
| `K11003` | `nested-partial-call-mismatch`                                | fires       | a partially completed nested generic call passed to overloads where no candidate is applicable                                                                                    |
| `K11003` | `nested-partial-call-unknown-child`                           | near-miss   | near miss: a partially completed nested generic call whose own argument carries `Error` skips `K11003`                                                                            |
| `K11003` | `not-contains`                                                | fires       | an inapplicable `contains` operator in a `!in` check                                                                                                                              |
| `K11003` | `nullable-comparison`                                         | fires       | a nullable argument after equality with a safe call of an unstable platform selector                                                                                              |
| `K11003` | `nullable-entry`                                              | fires       | a nullable `when` subject matched against a safe call of an unstable platform selector                                                                                            |
| `K11003` | `nullable-lambda-result`                                      | fires       | a nullable lambda result of a nested call passed for a non-null element; near miss: `(T) -> R?` drops the null                                                                    |
| `K11003` | `number-of-indices`                                           | fires       | an indexed access whose index count matches no `get` operator                                                                                                                     |
| `K11003` | `outer-property-behind-nearer-method-and-local-function`      | near-miss   | Outer Property Behind Nearer Method And Local Function.                                                                                                                           |
| `K11003` | `package-qualified-binary-factory`                            | binary      | Package Qualified Binary Factory.                                                                                                                                                 |
| `K11003` | `package-qualified-binary-functions-are`                      | binary      | Package Qualified Binary Functions Are.                                                                                                                                           |
| `K11003` | `package-qualified-shadowed-by-implicit-receiver`             | near-miss   | Package Qualified Shadowed By Implicit Receiver.                                                                                                                                  |
| `K11003` | `platform-generic-fallback`                                   | near-miss   | near miss: a class-file Java generic overload accepts null with an invariant key                                                                                                  |
| `K11003` | `plus`                                                        | fires       | an inapplicable `plus` operator operand type                                                                                                                                      |
| `K11003` | `receiver-spread-of-non-array`                                | fires       | spreading a non-array expression into a direct-receiver `vararg` method                                                                                                           |
| `K11003` | `rigid-type-variable-argument-skips-function-typed-overload`  | near-miss   | Rigid Type Variable Argument Skips Function Typed Overload.                                                                                                                       |
| `K11003` | `spread-boxed-array-for-primitive-vararg`                     | fires       | spreading `Array<Int>` into a primitive `vararg Int` parameter                                                                                                                    |
| `K11003` | `spread-of-non-array`                                         | fires       | spreading a non-array expression into a `vararg` function parameter                                                                                                               |
| `K11003` | `spread-star-array-mismatch`                                  | fires       | spreading `Array<*>` into a `vararg String` parameter                                                                                                                             |
| `K11003` | `spread-star-array-to-any`                                    | near-miss   | near miss: spreading `Array<*>` into a `vararg Any?` parameter                                                                                                                    |
| `K11003` | `stdlib-default-with-wrong-type`                              | binary      | Stdlib Default With Wrong Type.                                                                                                                                                   |
| `K11003` | `sum-of-callback-inputs`                                      | near-miss   | Sum Of Callback Inputs.                                                                                                                                                           |
| `K11003` | `template-entry`                                              | fires       | a nullable-bounded `when` subject passed to `Any` after matching a string template, below 2.5                                                                                     |
| `K11003` | `template`                                                    | fires       | a nullable-bounded type parameter passed to `Any` after equality with a string template, below 2.5                                                                                |
| `K11003` | `trailing-lambda-after-arguments`                             | near-miss   | Trailing Lambda After Arguments.                                                                                                                                                  |
| `K11003` | `trailing-lambda`                                             | near-miss   | Trailing Lambda.                                                                                                                                                                  |
| `K11003` | `two-overloads-none-applicable`                               | fires       | Two Overloads None Applicable.                                                                                                                                                    |
| `K11003` | `unknown-callable-input`                                      | unknown     | An unresolved callable reference qualifier prevents an applicability verdict.                                                                                                     |
| `K11003` | `unrelated-types`                                             | fires       | alternative smart-cast paths whose common type is inapplicable to the parameter                                                                                                   |
| `K11003` | `vararg-competes-by-element-type`                             | near-miss   | Vararg Competes By Element Type.                                                                                                                                                  |
| `K11003` | `when-condition`                                              | fires       | an inapplicable `contains` operator in a `when` `in` branch                                                                                                                       |
| `K11003` | `wrong-type-named-after-default`                              | fires       | a named argument after an omitted default whose type does not match the named parameter                                                                                           |
| `K11003` | `argument-of-it`                                              | fires       | An argument does not fit the extension function held by the implicit lambda parameter `it`.                                                                                       |
| `K11003` | `generic-call-callable-ref-joint-output-solve`                | near-miss   | A generic call's callable-reference output participates in the joint solve without early fixation                                                                                 |
| `K11003` | `generic-call-extension-bound-callable-ref`                   | near-miss   | A bound callable reference selects an extension overload after the generic receiver solves its input type                                                                         |
| `K11003` | `generic-call-inapplicable-overloaded-callable-ref`           | fires       | An overloaded bound callable reference on a generic call whose candidates all reject the solved input type                                                                        |
| `K11003` | `generic-call-overloaded-bound-callable-ref`                  | near-miss   | An overloaded bound or `object` callable reference resolves cleanly against a generic call's solved input                                                                         |
| `K11003` | `assignment-plugin-argument`                                  | fires       | an `=` that the assignment plugin turns into a call of a member `assign` with an argument that doesn't fit                                                                        |
| `K11003` | `alternative-type-join`                                       | near-miss   | alternative `is` checks join to a common type the parameter accepts                                                                                                               |
| `K11003` | `object-init-write`                                           | fires       | An anonymous object writes a nullable captured value, or fails to prove it non-null on every creation path, before a call requiring a non-null argument.                          |
| `K11003` | `captured-value-in-nested-class`                              | near-miss   | an object or local class reads a captured stable value with its outer smart cast                                                                                                  |
| `K11003` | `classpath-getter-contract`                                   | near-miss   | the contract of a class-file property getter narrows an argument                                                                                                                  |
| `K11003` | `extension-getter-contract-else`                              | fires       | the contract of an extension property's getter narrows nothing in the other branch                                                                                                |
| `K11003` | `member-getter-contract`                                      | near-miss   | the contract of a member property getter narrows an argument                                                                                                                      |
| `K11003` | `stable-capture-in-object-member`                             | near-miss   | a member of an object expression passes a captured stable value under the outer smart cast                                                                                        |
| `K11003` | `bound-names-type-parameter`                                  | near-miss   | a type parameter whose bound names another one, behind a contravariant receiver                                                                                                   |
| `K11003` | `bound-object-reference-predicate`                            | near-miss   | Bound object and companion callable references are applicable as predicates.                                                                                                      |
| `K11003` | `implicit-receiver-function-property-bounds`                  | near-miss   | Receiver function property bounds determine applicable calls.                                                                                                                     |
| `K11003` | `implicit-receiver-function-property-fallback`                | near-miss   | An inapplicable receiver function property leaves an applicable extension available.                                                                                              |
| `K11003` | `implicit-receiver-function-property-refused`                 | unknown     | A function property with no accessible matching receiver leaves resolution to report the failure.                                                                                 |
| `K11003` | `implicit-receiver-function-property-tower`                   | near-miss   | An applicable receiver function property is selected at its tower level.                                                                                                          |
| `K11003` | `implicit-receiver-function-value-errors`                     | fires       | Invocations of receiver function values report incompatible arguments.                                                                                                            |
| `K11003` | `implicit-receiver-function-value-tower`                      | near-miss   | The tower selects the applicable receiver function value.                                                                                                                         |
| `K11003` | `java-generic-member-platform-arguments`                      | near-miss   | Flexible Java generic member argument types accept compatible Kotlin values.                                                                                                      |
| `K11003` | `java-generic-setter-flexible-listener`                       | near-miss   | A flexible Java generic listener accepts a compatible implementation.                                                                                                             |
| `K11003` | `java-generic-setter-incompatible-listener`                   | fires       | A Java generic setter rejects an incompatible listener specialization.                                                                                                            |
| `K11003` | `java-override-nullability-merge`                             | near-miss   | Merged Java override signatures accept compatible arguments.                                                                                                                      |
| `K11003` | `java-override-specialized-nullability`                       | fires       | A Java fixed-array override rejects an incompatible scalar argument.                                                                                                              |
| `K11003` | `local-receiver-function-values`                              | near-miss   | Local receiver function values accept applicable invocations.                                                                                                                     |
| `K11003` | `member-receiver-function-property`                           | near-miss   | An applicable member function property wins over an unfit extension.                                                                                                              |
| `K11003` | `member-receiver-function-property-errors`                    | fires       | The selected member function property retains argument compatibility errors.                                                                                                      |
| `K11003` | `incompatible-criteria-argument`                              | fires       | An explicit comparison type parameter cannot accept an incompatible argument.                                                                                                     |
| `K11003` | `nullable-let-member-extension-argument`                      | fires       | Passing a nullable property outside its guarded scope fails the receiver extension taking a non-null parameter.                                                                   |
| `K11003` | `binary-descriptor-extension-smart-cast`                      | fires       | An uncast extension receiver does not satisfy a substituted binary descriptor parameter. A branch that narrows the receiver to the parameter type accepts the call.               |
| `K11003` | `local-extension-phase-dispatch`                              | fires       | An uncast phase value cannot select a registration overload. The smart-cast receiver of a local extension inside nested lambdas reaches the overload for its selected phase.      |
| `K11003` | `local-class-receiver-write`                                  | fires       | Reassigning the receiver of a local-class property invalidates its guarded non-null type.                                                                                         |
| `K11003` | `null-only-argument`                                          | fires       | A null-only value cannot satisfy a non-null parameter unless a further non-null guard makes the value bottom.                                                                     |
| `K11003` | `forkhandles-fold`                                            | near-miss   | A generic fold of a covariant result type accepts a callable reference and a lambda appending to the smart-cast successful value.                                                 |
| `K11003` | `generic-java-callable-map-result`                            | near-miss   | A Java generic Callable built from a Kotlin callback preserves its result type through a mapped Future read.                                                                      |
| `K11003` | `nullable-takeif-list-concatenation`                          | near-miss   | A nullable takeIf result passed to listOfNotNull and mapped non-null elements give compatible list concatenation.                                                                 |
| `K11003` | `pcla-value-parameter-receiver-fixed`                         | fires       | A later call passes an incompatible argument after the builder variable is fixed by an operator receiver.                                                                         |
| `K11003` | `pcla-nested-callback-input-fixed`                            | fires       | A later incompatible argument follows fixation of an enclosing builder variable during nested callback input attribution.                                                         |
| `K11003` | `pcla-nested-collection-argument`                             | fires       | A nested collection callback fixes the receiver input, and the independently inferred incompatible collection result is rejected.                                                 |
| `K11003` | `pcla-labeled-outer-receiver`                                 | fires       | A nested builder passes a value from the explicitly labeled outer receiver to an incompatible parameter.                                                                          |
| `K11003` | `pcla-operator-receiver-fixed`                                | fires       | A later incompatible argument follows fixation through indexing, invoke or compound assignment.                                                                                   |
| `K11003` | `pcla-value-parameter-receiver-compatible`                    | near-miss   | The later argument is compatible with the fixed type.                                                                                                                             |
| `K11003` | `untrusted-equals`                                            | fires       | Equality with a left operand whose `equals` a class can replace gives no smart cast.                                                                                              |
| `K11003` | `fun-interface-without-function-supertype`                    | fires       | A value of a functional interface without a function supertype cannot convert to a suspend SAM.                                                                                   |
| `K11003` | `inherited-function-parameter-mismatch`                       | fires       | An inherited function value with an incompatible parameter cannot convert to a suspend SAM.                                                                                       |
| `K11003` | `inherited-function-value-to-suspend-sam`                     | near-miss   | Compatible function values, including those inheriting a function type, convert to a suspend SAM.                                                                                 |
| `K11003` | `shared-callable-input-with-revisable-result`                 | near-miss   | Overloaded references with a shared input type jointly widen an initially open generic result type.                                                                               |
| `K11004` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11004` | `constructor-unknown-named-arg`                               | unknown     | a constructor call with a named argument matching no parameter                                                                                                                    |
| `K11004` | `java-override-of-kotlin-function`                            | fires       | A Java override takes the parameter names of the Kotlin function that it overrides, and no other.                                                                                 |
| `K11004` | `known-named-argument`                                        | near-miss   | Known Named Argument.                                                                                                                                                             |
| `K11004` | `library-extension-named-arguments-are`                       | binary      | Library Extension Named Arguments Are.                                                                                                                                            |
| `K11004` | `library-extension-unknown-named-argument`                    | binary      | Library Extension Unknown Named Argument.                                                                                                                                         |
| `K11004` | `on-member`                                                   | fires       | Unknown Named Argument On Member.                                                                                                                                                 |
| `K11004` | `recovery`                                                    | recovery    | A later independent initializer is checked after the reported error.                                                                                                              |
| `K11004` | `second-arg`                                                  | fires       | Unknown Named Argument Second Arg.                                                                                                                                                |
| `K11004` | `unknown-callee`                                              | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                              |
| `K11004` | `unknown-function-parameter`                                  | fires       | A named argument names no parameter of the function.                                                                                                                              |
| `K11004` | `unknown-named-with-vararg`                                   | unknown     | an unknown named argument on a `vararg` function                                                                                                                                  |
| `K11005` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11005` | `by-name`                                                     | fires       | Argument Passed Twice By Name.                                                                                                                                                    |
| `K11005` | `constructor-duplicate-named-arg`                             | fires       | a constructor call binding the same parameter twice by name                                                                                                                       |
| `K11005` | `duplicate-named-with-vararg`                                 | fires       | binding a parameter twice by name on a `vararg` function                                                                                                                          |
| `K11005` | `duplicate-trailing-lambda`                                   | fires       | a trailing lambda targeting a parameter already bound inside `(...)`                                                                                                              |
| `K11005` | `library-extension-repeated-named-argument`                   | binary      | Library Extension Repeated Named Argument.                                                                                                                                        |
| `K11005` | `named-argument-no-duplicate`                                 | near-miss   | Named Argument No Duplicate.                                                                                                                                                      |
| `K11005` | `on-member`                                                   | fires       | Argument Passed Twice On Member.                                                                                                                                                  |
| `K11005` | `positional-and-named-vararg`                                 | fires       | binding a `vararg` parameter both positionally and by name                                                                                                                        |
| `K11005` | `positional-then-named`                                       | fires       | Argument Passed Twice Positional Then Named.                                                                                                                                      |
| `K11005` | `recovery`                                                    | recovery    | A later independent initializer is checked after the reported error.                                                                                                              |
| `K11005` | `unknown-callee`                                              | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                              |
| `K11006` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11006` | `constructor-java-bytecode-named-arg`                         | binary      | passing a named argument to a Java bytecode constructor                                                                                                                           |
| `K11006` | `inherited-java-bytecode`                                     | binary      | passing a named argument to an inherited Java bytecode method                                                                                                                     |
| `K11006` | `java-bytecode-named-arg-falls-back-to-kotlin-extension`      | binary      | Java Bytecode Named Arg Falls Back To Kotlin Extension.                                                                                                                           |
| `K11006` | `java-method-call-positional`                                 | near-miss   | Java Method Call Positional.                                                                                                                                                      |
| `K11006` | `mixed-java-inapplicable-kotlin-named-arg`                    | fires       | passing a named argument matching a Java method beside an inapplicable Kotlin overload                                                                                            |
| `K11006` | `on-java-method-second-arg`                                   | fires       | Named Arguments Not Allowed On Java Method Second Arg.                                                                                                                            |
| `K11006` | `on-java-method-via-interface`                                | fires       | Named Arguments Not Allowed On Java Method Via Interface.                                                                                                                         |
| `K11006` | `on-java-method`                                              | fires       | Named Arguments Not Allowed On Java Method.                                                                                                                                       |
| `K11006` | `receiver-java-bytecode-println`                              | binary      | passing a named argument to a Java bytecode method (`PrintStream.println`)                                                                                                        |
| `K11006` | `receiver-java-bytecode-set-length`                           | binary      | passing a named argument to a Java bytecode method (`StringBuilder.setLength`)                                                                                                    |
| `K11006` | `receiver-java-refused-unrelated-kotlin-extension`            | fires       | a named call to a Java member where an unrelated Kotlin extension does not apply                                                                                                  |
| `K11006` | `recovery`                                                    | recovery    | A later independent initializer is checked after the reported error.                                                                                                              |
| `K11006` | `static-import-java-bytecode-max`                             | binary      | passing a named argument to a statically imported Java bytecode method (`Math.max`)                                                                                               |
| `K11006` | `static-java-bytecode-abs`                                    | binary      | passing a named argument to a static Java bytecode method (`Math.abs`)                                                                                                            |
| `K11006` | `unknown-callee`                                              | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                              |
| `K11006` | `native-java-method`                                          | fires       | A Java method with no mapped Kotlin parameter names rejects a named argument.                                                                                                     |
| `K11007` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11007` | `all-positional-then-all-named`                               | near-miss   | All Positional Then All Named.                                                                                                                                                    |
| `K11007` | `binary-arguments`                                            | binary      | A binary Kotlin function supplies its named parameter mapping.                                                                                                                    |
| `K11007` | `leading-vararg-then-named`                                   | near-miss   | Leading Vararg Then Named.                                                                                                                                                        |
| `K11007` | `mixing-named-and-positional-on-member`                       | fires       | Mixing Named And Positional On Member.                                                                                                                                            |
| `K11007` | `mixing-named-and-positional-three-args`                      | fires       | Mixing Named And Positional Three Args.                                                                                                                                           |
| `K11007` | `mixing-named-and-positional`                                 | fires       | Mixing Named And Positional.                                                                                                                                                      |
| `K11007` | `named-after-default-and-trailing-lambda`                     | near-miss   | Named After Default And Trailing Lambda.                                                                                                                                          |
| `K11007` | `out-of-position`                                             | fires       | a positional argument following a named argument not in its own position                                                                                                          |
| `K11007` | `positional-after-reordered-named-past-default`               | fires       | a positional argument after a reordered named argument that skipped a defaulted parameter                                                                                         |
| `K11007` | `positional-in-the-parentheses`                               | fires       | a positional argument inside `(...)` after a named argument alongside a trailing lambda                                                                                           |
| `K11007` | `recovery`                                                    | recovery    | A later independent initializer is checked after the reported error.                                                                                                              |
| `K11007` | `stdlib-reordered-arguments-are`                              | near-miss   | Stdlib Reordered Arguments Are.                                                                                                                                                   |
| `K11007` | `trailing-lambda-after-named-arguments`                       | near-miss   | Trailing Lambda After Named Arguments.                                                                                                                                            |
| `K11007` | `unknown-callee`                                              | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                              |
| `K11008` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11008` | `binary-arguments`                                            | binary      | A binary function declares a fixed, non-vararg parameter.                                                                                                                         |
| `K11008` | `call-tower-review-diagnostics`                               | fires       | Call Tower Review Diagnostics.                                                                                                                                                    |
| `K11008` | `constructor-non-vararg-spread`                               | fires       | spreading an array into a non-`vararg` constructor parameter                                                                                                                      |
| `K11008` | `fixed-param`                                                 | fires       | Non Vararg Spread Fixed Param.                                                                                                                                                    |
| `K11008` | `fixed-parameter`                                             | fires       | An array spread targets a fixed parameter.                                                                                                                                        |
| `K11008` | `non-trailing-vararg-and-spread`                              | near-miss   | Non Trailing Vararg And Spread.                                                                                                                                                   |
| `K11008` | `non-vararg-spread-after-vararg`                              | fires       | spreading an array into a named non-`vararg` parameter declared after a `vararg` parameter                                                                                        |
| `K11008` | `on-member`                                                   | fires       | Non Vararg Spread On Member.                                                                                                                                                      |
| `K11008` | `recovery`                                                    | recovery    | A later independent initializer is checked after the reported error.                                                                                                              |
| `K11008` | `unknown-callee`                                              | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                              |
| `K11008` | `vararg-spread`                                               | near-miss   | Vararg Spread.                                                                                                                                                                    |
| `K11009` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11009` | `binary-arguments`                                            | binary      | A binary function declares a vararg parameter.                                                                                                                                    |
| `K11009` | `constructor-spread-of-nullable`                              | fires       | spreading a nullable array into a `vararg` constructor parameter                                                                                                                  |
| `K11009` | `fixed-then-vararg`                                           | fires       | Spread Of Nullable Array Fixed Then Vararg.                                                                                                                                       |
| `K11009` | `nullable-array`                                              | fires       | A nullable primitive array is spread into a vararg parameter.                                                                                                                     |
| `K11009` | `on-member`                                                   | fires       | Spread Of Nullable Array On Member.                                                                                                                                               |
| `K11009` | `recovery`                                                    | recovery    | A later independent initializer is checked after the reported error.                                                                                                              |
| `K11009` | `spread-of-non-null-array`                                    | near-miss   | Spread Of Non Null Array.                                                                                                                                                         |
| `K11009` | `spread-of-nullable-non-trailing-vararg`                      | fires       | spreading a nullable array into a non-trailing `vararg` parameter                                                                                                                 |
| `K11009` | `unknown-callee`                                              | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                              |
| `K11010` | -                                                             | binary      | The recursive call and its enclosing try block are written in source.                                                                                                             |
| `K11010` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11010` | `different-callee`                                            | near-miss   | Tail Recursion In Try Different Callee.                                                                                                                                           |
| `K11010` | `member-function`                                             | fires       | Tail Recursion In Try Member Function.                                                                                                                                            |
| `K11010` | `no-return`                                                   | fires       | Tail Recursion In Try No Return.                                                                                                                                                  |
| `K11010` | `non-tailrec-call-in-try`                                     | near-miss   | Non Tailrec Call In Try.                                                                                                                                                          |
| `K11010` | `nowarn`                                                      | configured  | The compiler warning is disabled by the nowarn option.                                                                                                                            |
| `K11010` | `recursive-try-return`                                        | fires       | A tail-recursive call occurs in a try block.                                                                                                                                      |
| `K11010` | `suppressed`                                                  | suppressed  | The compiler warning is suppressed by its diagnostic name.                                                                                                                        |
| `K11010` | `tail-recursion-outside-try`                                  | near-miss   | Tail Recursion Outside Try.                                                                                                                                                       |
| `K11010` | `unknown-callee`                                              | unknown     | An unresolved call cannot establish a recursive tail call.                                                                                                                        |
| `K11011` | -                                                             | gate        | The rule has no language-level gate in the supported Kotlin versions.                                                                                                             |
| `K11011` | `binary-arguments`                                            | binary      | A binary function declares a vararg of function types.                                                                                                                            |
| `K11011` | `java-varargs-call-of-kotlin-vararg-mismatch`                 | near-miss   | Java Varargs Call Of Kotlin Vararg Mismatch.                                                                                                                                      |
| `K11011` | `recovery`                                                    | recovery    | A later independent initializer is checked after the reported error.                                                                                                              |
| `K11011` | `unknown-callee`                                              | unknown     | An unresolved input prevents the rule from establishing a violation.                                                                                                              |
| `K11011` | `vararg-call`                                                 | near-miss   | Vararg Call.                                                                                                                                                                      |
| `K11011` | `vararg-trailing-lambda`                                      | fires       | passing a trailing lambda outside `(...)` to a `vararg` parameter                                                                                                                 |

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
