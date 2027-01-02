---
id: SPC-1630
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-6151,
    REQ-6152,
    REQ-6153,
    REQ-6154,
    REQ-6155,
    REQ-6156,
    REQ-6158,
    REQ-6159,
    REQ-6160,
    REQ-6161,
    REQ-6191,
    REQ-7709,
    REQ-8911,
    REQ-9721,
  ]
---

# Kotlin nullability diagnostics (theme 12)

## Status

- **Implemented codes** include 10 `Error` codes (`K12001`–`K12006`,
  `K12008`–`K12011`) and 6 `Warning` codes (`K12012`, tagged
  `DiagnosticTag::Unnecessary`, and `K12013`–`K12017`). All 16
  descriptors in `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`
  map to `Counterpart::Kotlinc`. Gold fixtures live under
  `tests/diagnostics/kotlin/12-nullability/` and
  `tests/pipeline/kotlin/05-types/`.
- **Emitting crates:**
  - `vlie-inference-receiver-lookup` (`operand_types.rs`,
    `call_site.rs`): `K12001`, `K12002`, `K12004`.
  - `vlie-inference-expressions` (`statement_attribution.rs`): `K12001`,
    `K12005`.
  - `vlie-inference-call-selection` (`kotlin_call_diagnostics.rs`,
    `java_nullability_sam.rs`): `K12001`, `K12002`, `K12017`.
  - `vlie-inference-bodies` (`expr/eval.rs`): `K12003`.
  - `vlie-inference-call-completion` (`function_value_dispatch.rs`):
    `K12004`, `K12008`.
  - `vlie-inference-flow-attribution` (`smart_cast_invalidation.rs`) and
    `vlie-inference-functional` (`function_value_checks.rs`): `K12006`.
  - `vlie-inference-invocation-checks`
    (`assignment_and_nullability_checks.rs`): `K12008`–`K12011`.
  - `vlie-parser-kotlin` (`types/01_public_api.rs`): `K12012`.
  - `vlie-inference-nullability-kotlin` (`lib.rs`, with function-literal
    return traversal in `lambda_returns.rs`): `K12013`–`K12016`.

## Scope

Theme `12` covers Kotlin null safety: every access, call, dereference,
or conversion that uses a value that may be `null`, redundant nullable
type syntax (`T??`), and warning-mode type, receiver-nullability,
receiver-mutability, explicit type-argument, and SAM flexibility
mismatches decided by Java nullability and mutability annotations. It
contains 10 error codes (`K12001`–`K12006`, `K12008`–`K12011`) and 6
warnings (`K12012`–`K12017`).

## Boundary

- Any Kotlin type mismatch caused solely by a `Nullable` to `NotNull`
  step promotes out of `K08001` (`KTypeMismatch`) into `K12001` in this
  theme.
- `K12001`–`K12006`, `K12008`–`K12011`, and `K12013`–`K12017` emit
  during body type inference; `K12012` emits in the `vlie-parser-kotlin`
  type parser.
- Unsafe-receiver checks read the effective type after the forward walk
  applies the facts in `SPC-0560`. `K12004`, `K12005`, and
  `K12008`–`K12011` gate on `receiver_is_local`
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`)
  to satisfy `REQ-9207` soundness gating. This predicate accepts
  `InferenceContext::resolve_local` results as well as grounded captured
  locals and implicit lambda parameter receivers. `K12004` also checks
  the result of a completed generic call with known type arguments and
  the result of a uniquely selected operator with a declared return type
  and completed type arguments if generic. Grounded types from a
  resolved property read, an explicit cast or a fully attributed branch
  result also qualify. Member property smart-cast stability
  (`K17001`–`K17004`, `K17007`) is checked independently in `SPC-1680`.
  Member extension-property dispatch receivers carry their effective
  inferred types, so `K12004` also checks the selected implicit dispatch
  receiver when it is nullable.
- `K12013`–`K12017` are configurable compiler warnings (`REQ-8911`,
  `REQ-9721`) silenced by `-nowarn`, `[lint.rules]` configuration
  (`SPC-0250`), or `@Suppress` with each code's kotlinc name
  (`SPC-0240`). When a Java type carries a top-level warning-mode
  enhancement (`SPC-0500`, `SPC-0530`), `K46001`
  (`KPlatformTypeCoercion`) defers to the theme-12 Java-annotation
  warning at that site. A nested element mismatch can coexist with
  separate platform coercion of the outer receiver (`SPC-1946`).
- `K12007` is unassigned in this theme: an unannotated Java platform
  type (`Nullability::Unknown`, `T!`) used in a non-null context is
  advisory rather than a compiler error, so it reports under `K46001` in
  theme `46` Nullness, and theme-12 error checks skip `Unknown`
  nullability.

## Behaviour

Severity is `Error` for `K12001`–`K12006` and `K12008`–`K12011`, and
`Warning` for `K12012` (with `DiagnosticTag::Unnecessary`) and
`K12013`–`K12017`.

A Kotlin type mismatch caused solely by nullability reports `K12001`
rather than the generic `K08001`, and its message offers the `?:`, `!!`,
and nullable-declaration fixes (REQ-7709).

Fixture counts include each file in this theme that targets the code,
including near misses and recovery conditions.

| Code     | Name                                                      | Severity                | Counterpart                                                                       | Stage                                                                                                                                                                                                   | Fixtures |
| -------- | --------------------------------------------------------- | ----------------------- | --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| `K12001` | `KNullabilityMismatch`                                    | Error                   | `kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH", "ARGUMENT_TYPE_MISMATCH"]` | `vlie-inference-receiver-lookup` (`call_site.rs`), `vlie-inference-expressions` (`statement_attribution.rs`), `vlie-inference-call-selection` (`kotlin_call_diagnostics.rs`, `java_nullability_sam.rs`) | 17       |
| `K12002` | `KNullForNonNullType`                                     | Error                   | `kotlinc["NULL_FOR_NONNULL_TYPE"]`                                                | `vlie-inference-receiver-lookup` (`operand_types.rs`), `vlie-inference-call-selection` (`kotlin_call_diagnostics.rs`)                                                                                   | 28       |
| `K12003` | `KUnexpectedSafeCall`                                     | Error                   | `kotlinc["UNEXPECTED_SAFE_CALL"]`                                                 | `vlie-inference-bodies` (`expr/eval.rs`)                                                                                                                                                                | 5        |
| `K12004` | `KUnsafeCall`                                             | Error                   | `kotlinc["UNSAFE_CALL"]`                                                          | `vlie-inference-receiver-lookup` (`operand_types.rs`), `vlie-inference-call-completion` (`function_value_dispatch.rs`)                                                                                  | 39       |
| `K12005` | `KUnsafeOperatorCall`                                     | Error                   | `kotlinc["UNSAFE_OPERATOR_CALL", "UNSAFE_CALL"]`                                  | `vlie-inference-expressions` (`statement_attribution.rs`)                                                                                                                                               | 7        |
| `K12006` | `KUnsafeImplicitInvokeCall`                               | Error                   | `kotlinc["UNSAFE_IMPLICIT_INVOKE_CALL"]`                                          | `vlie-inference-flow-attribution` (`smart_cast_invalidation.rs`), `vlie-inference-functional` (`function_value_checks.rs`)                                                                              | 5        |
| `K12008` | `KUnsafeInfixCall`                                        | Error                   | `kotlinc["UNSAFE_INFIX_CALL"]`                                                    | `vlie-inference-invocation-checks` (`assignment_and_nullability_checks.rs`), `vlie-inference-call-completion` (`function_value_dispatch.rs`)                                                            | 9        |
| `K12009` | `KIteratorOnNullable`                                     | Error                   | `kotlinc["ITERATOR_ON_NULLABLE"]`                                                 | `vlie-inference-invocation-checks` (`assignment_and_nullability_checks.rs`)                                                                                                                             | 7        |
| `K12010` | `KComponentFunctionOnNullable`                            | Error                   | `kotlinc["COMPONENT_FUNCTION_ON_NULLABLE"]`                                       | `vlie-inference-invocation-checks` (`assignment_and_nullability_checks.rs`)                                                                                                                             | 8        |
| `K12011` | `KUnsafeCallableReference`                                | Error                   | `kotlinc["UNSAFE_CALLABLE_REFERENCE"]`                                            | `vlie-inference-invocation-checks` (`assignment_and_nullability_checks.rs`)                                                                                                                             | 7        |
| `K12012` | `KNullableTypeMultiple`                                   | Warning (`Unnecessary`) | `kotlinc["REDUNDANT_NULLABLE"]`                                                   | `vlie-parser-kotlin` (`types/01_public_api.rs`)                                                                                                                                                         | 10       |
| `K12013` | `KTypeMismatchBasedOnJavaAnnotations`                     | Warning                 | `kotlinc["TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`                              | `vlie-inference-nullability-kotlin` (`lib.rs`)                                                                                                                                                          | 25       |
| `K12014` | `KReceiverNullabilityMismatchBasedOnJavaAnnotations`      | Warning                 | `kotlinc["RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`              | `vlie-inference-nullability-kotlin` (`lib.rs`)                                                                                                                                                          | 17       |
| `K12015` | `KReceiverMutabilityMismatchBasedOnJavaAnnotations`       | Warning                 | `kotlinc["RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`               | `vlie-inference-nullability-kotlin` (`lib.rs`)                                                                                                                                                          | 7        |
| `K12016` | `KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava` | Warning                 | `kotlinc["NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA"]`       | `vlie-inference-nullability-kotlin` (`lib.rs`)                                                                                                                                                          | 9        |
| `K12017` | `KTypeMismatchWhenFlexibilityChanges`                     | Warning                 | `kotlinc["TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES"]`                               | `vlie-inference-call-selection` (`java_nullability_sam.rs`)                                                                                                                                             | 5        |

### K12001 NullabilityMismatch

- **Trigger:** Initializer and argument checks emit `K12001` when
  enabled by diagnostic configuration: (1) in `let_binding_type`,
  `is_assignable(actual, expected)` fails solely on a `Nullable` to
  `NotNull` step, the initializer is a call, the actual type is
  `Nullable` (not `Unknown`), and neither side is a generic whose type
  arguments builtin declarations cannot compare; (2) in
  `vlie-inference-call-selection`'s
  `kotlin_call_diagnostics.rs::diagnose_kt_nullability_arg_errors`
  (reached from direct-receiver calls, constructor calls, and
  scope-resolved Java calls when no candidate applies and a single
  mapped candidate rejects an argument), a `Nullable` argument flows
  into a `NotNull` effective formal parameter (including
  explicit-witness generic calls and strict `@NullMarked` Java
  declarations) whose non-null forms are assignable. The postponed
  assignability replay emits the same error when nullable actual and
  non-null expected types become known after inference. For JDK SAM
  constructor lambda results, `java_nullability_sam.rs` emits the error
  for a nullability-only mismatch when
  `ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces`
  is enabled. (REQ-6151)
- **Message:**
  `"Null cannot be a value of the non-null type '{1}'. Declare the type as nullable ('{1}?'), or handle null with '?:' or '!!'."`
- **Compiler reference:**
  `kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH"]`
  (`isMismatchDueToNullability = true`).

### K12002 NullForNonNullType

- **Trigger:** At a `val`/local initializer (`let_binding_type`), an
  explicit `return null`, a `= null` expression body, or a Kotlin call
  argument (`diagnose_kt_nullability_arg_errors`, covering
  direct-receiver, constructor, scope-resolved Java, and
  explicit-witness generic calls with a single mapped candidate), the
  expected or effective formal parameter type resolves to `NotNull` and
  the expression is a `null` literal, checked independently of
  `is_assignable` because `Nothing?` is bottom and gated by
  configuration (`ctx.check_enabled`). A Java override inheriting a
  Kotlin non-null vararg element or array type reports on the offending
  literal as kotlinc does with `NULL_FOR_NONNULL_TYPE`. Kotlinc's
  `ArgumentCheckingProcessor` checks for a null literal and an expected
  type that is not marked or flexibly nullable before it produces that
  diagnostic at the argument. A JSR-305 nickname or default carrying
  `When.UNKNOWN` leaves its target flexible even inside a non-null scope
  (SPC-0530). A declared type or unsubstituted type parameter that does
  not resolve to a concrete `NotNull` type is skipped. Return positions
  read the enclosing function's declared return type from the item tree
  and skip lambda bodies. (REQ-6152)
- **Message:**
  `"Null cannot be a value of the non-null type '{0}'. Make the type nullable ('{0}?'), or provide a non-null value."`
- **Compiler reference:** `kotlinc["NULL_FOR_NONNULL_TYPE"]`.

### K12003 UnexpectedSafeCall

- **Trigger:** The `Expr::SafeCall` walk arm encounters a receiver that
  is `Expr::Super` (including qualified `super@Label`) in Kotlin.
  `K01064` (`KSuperIsNotAnExpression`) defers `super?.member` to this
  code. (REQ-6153)
- **Message:**
  `"The safe-call operator '?.' is not allowed here. Use a plain '.' call."`
- **Compiler reference:** `kotlinc["UNEXPECTED_SAFE_CALL"]`.

### K12004 UnsafeCall

- **Trigger**: A source member call or field access uses `.` on a local
  or parameter receiver (`receiver_is_local`) whose effective
  flow-narrowed type remains `Nullability::Nullable`, or on a completed
  generic call whose inferred type arguments are known and whose result
  is nullable. A uniquely selected operator with a declared return type
  also qualifies when its result is known and nullable, and its own type
  arguments, if any, are complete. A resolved property read, explicit
  cast or fully attributed branch result with a grounded nullable type
  also qualifies. After a loop, the receiver's type includes smart casts
  common to its reachable exits (`SPC-0560`). Safe calls and synthetic
  calls are excluded. A local initialized from a Java call uses the
  return type classified in the Java declaration view, including
  resolved type-parameter bounds (SPC-0500). A member extension-property
  read or call also reports an implicit nullable dispatch receiver when
  no safe declaration applies. A safe outer dispatch receiver takes
  precedence. An in-scope extension that takes the nullable receiver
  suppresses the report only when the access can select it: an extension
  property for a read, an extension function, a receiver-function value
  (including an enclosing lambda parameter or a property of an implicit
  receiver), or a property whose value can be called for a call, and an
  extension function alone for an operator (`K12005`) or an infix call
  (`K12008`). Non-extension methods on an enclosing class or implicit
  receiver, including bytecode and builtin methods such as
  `Any.hashCode` and `Any.toString`, do not shadow outer or
  default-imported nullable-receiver extensions such as
  `Any?.hashCode()` and `Any?.toString()`. For receiver calls, an
  applicable nullable extension (such as the standard library's
  `Any?.toString()`) is selected ahead of ordinary members; an
  inapplicable or wrong-arity nullable extension falls back to
  unsafe-member recovery and does not suppress the report. Recovery
  through a lexical receiver-function value reports at the written
  receiver when its non-null type fits the receiver slot
  (`function_value_dispatch.rs` in `vlie-inference-call-completion`),
  including an implicit lambda parameter. A nullable receiver alone
  cannot establish an unsafe access to an unresolved member: the member
  lookup must establish a callable or property before reporting the
  receiver error. (REQ-6154, REQ-9717)
- **Message:**
  `"Only safe (?.) or non-null asserted (!!) calls are allowed on a receiver of nullable type '{0}'. Use '?.', assert non-null with '!!', or guard with a null check."`
- **Compiler reference:** `kotlinc["UNSAFE_CALL"]`.

For Kotlin readers a Java source record’s implicit accessor retains
type-use annotations. Component declaration annotations alone leave
platform nullability. An accessor read from the compiled record observes
the annotation carried in its class-file signature.

### K12005 UnsafeOperatorCall

- **Trigger:** An arithmetic (`+`, `-`, `*`, `/`, `%`) or comparison
  (`<`, `>`, `<=`, `>=`) `BinaryOp`, an `Index` expression, or an
  increment or decrement, whose local-binding receiver has flow-narrowed
  `Nullability::Nullable`. An operator extension in scope whose receiver
  type accepts the nullable value, such as the standard library's
  `String?.plus(Any?)`, makes the operator safe. Equality (`==`, `!=`)
  is excluded as null-safe `equals`, and bitwise/`in` infix forms route
  through `K12008`. (REQ-6155)
- **Message:**
  `"Operator call on a receiver of nullable type '{0}'. Guard with a null check, or assert non-null with '!!'."`
- **Compiler reference:**
  `kotlinc["UNSAFE_OPERATOR_CALL", "UNSAFE_CALL"]`.

### K12006 UnsafeImplicitInvokeCall

- **Trigger:** A receiverless `Call` whose callee resolves to
  `ResolvedName::Local` or `ResolvedName::Captured`, or is the implicit
  `it` of a lambda, with a flow-narrowed `Nullable` function type. Bare
  local and captured calls also recognize explicit Kotlin function-class
  types (`vlie-inference-flow-attribution`). A dotted call of a lexical
  receiver-function value also reports this code when the value is
  nullable and no applicable declaration answers the call. An expression
  called as a value, including a resolved function or operator result,
  reports the code when its grounded function type is nullable and no
  nullable-receiver extension accepts it
  (`vlie-inference-call-completion` dispatch,
  `vlie-inference-functional` function-value checks, and
  `vlie-inference-flow-attribution/src/smart_cast_invalidation.rs`).
  (REQ-6156)
- **Message:**
  `"Implicit 'invoke' on a value of nullable function type '{0}'. Use '?.invoke', assert non-null with '!!', or guard with a null check."`
- **Compiler reference:** `kotlinc["UNSAFE_IMPLICIT_INVOKE_CALL"]`.

### K12008 UnsafeInfixCall

- **Trigger:** A nullable-receiver call whose CST source-map entry is
  `KT_INFIX_EXPR`; each call site reports either `K12008` or `K12004`,
  never both. An in-scope extension admitting a nullable receiver
  suppresses `K12008` exactly as it suppresses `K12004`. (REQ-6158)
- **Message:**
  `"Infix call on a nullable receiver of type '{0}'. Use a safe call or a null check."`
- **Compiler reference:** `kotlinc["UNSAFE_INFIX_CALL"]`.

### K12009 IteratorOnNullable

- **Trigger:** A synthesized zero-argument `iterator` call with no
  source range from a `for` loop has a local-binding receiver with
  flow-narrowed `Nullability::Nullable` and no applicable extension
  accepting that nullable receiver. Selection checks the receiver before
  unsafe-member recovery. `K12004` skips the synthesized call.
  (REQ-6159)
- **Message:**
  `"Cannot iterate over a nullable value of type '{0}'. Use '?.let { for (x in it) ... }', or guard with a null check."`
- **Compiler reference:** `kotlinc["ITERATOR_ON_NULLABLE"]`.

### K12010 ComponentFunctionOnNullable

- **Trigger:** A synthesized `componentN` call of a destructuring
  declaration has a local-binding receiver with flow-narrowed
  `Nullability::Nullable` and no applicable extension accepting that
  nullable receiver. Each component selects independently, and reports
  at the shared receiver range deduplicate to one diagnostic per
  declaration. Loop destructuring (`for ((a, b) in pairs)`) reports
  under `K12009` on the iterable instead. (REQ-6160)
- **Message:**
  `"Cannot destructure a nullable value. Guard with a null check before destructuring."`
- **Compiler reference:** `kotlinc["COMPONENT_FUNCTION_ON_NULLABLE"]`.

### K12011 UnsafeCallableReference

- **Trigger:** An `Expr::MethodRef` with a local-binding receiver whose
  flow-narrowed nullability is `Nullable`. (REQ-6161)
- **Message:**
  `"Bound callable reference on a nullable receiver of type '{0}'. Assert non-null, or guard before '::'."`
- **Compiler reference:** `kotlinc["UNSAFE_CALLABLE_REFERENCE"]`.

### K12012 NullableTypeMultiple

- **Trigger:** `parse_type` encounters a `?` past the first on a single
  type; each extra `?` nests another `KT_NULLABLE_TYPE` node and emits
  this warning at that token. The same applies to a nullable
  function-type receiver (`T??.() -> R`, including `suspend` and
  `context(...)` forms), to each `?` past the first after a
  parenthesized type, including a suspend function type, and to an
  extension function or property receiver (`fun T??.f()`, `val T??.p`).
  A fused `?.` reports over its `?` alone.
  `vlie_parse_queries::queries::syntax_diagnostics`
  (`crates/syntax/vlie-parse-queries/src/queries.rs`) applies the file's
  diagnostic configuration and suppression gating to `K12012`
  (`SPC-0250`, `SPC-0266`). Emitting a warning rather than a parse error
  matches `kotlinc["REDUNDANT_NULLABLE"]` so valid or generated Kotlin
  carrying `T??` is not rejected; promote `K12012` to an error only if
  `kotlinc` turns `REDUNDANT_NULLABLE` into a hard error. (REQ-6191)
- **Compiler release:** Reported for a compiler from 2.3.0 on
  (SPC-0180).
- **Message:** `"type cannot be nullable more than once"`
- **Compiler reference:** `kotlinc["REDUNDANT_NULLABLE"]`.

### K12013 TypeMismatchBasedOnJavaAnnotations

- **Trigger:** At a Kotlin call argument, extension receiver,
  initializer, assignment, return, function literal result, `throw`, or
  boolean condition (`if`, `&&`, `||`) where the unenhanced flexible
  Java types are assignable, applying the warning enhancements of both
  types makes the actual type not assignable to the expected type, and
  neither type is itself an explicit nullable type argument (`REQ-8911`,
  `REQ-9721`). A type that only holds such an argument, `List<String?>`,
  still reports `K12013`.
  - An extension receiver is compared with the declared receiver type,
    with the type arguments written at the call, or else the ones the
    receiver gives, in place of its type parameters. It reports `K12013`
    when the mismatch concerns the receiver's type, for example
    `List<String>` for `MutableCollection.plusAssign` on `+=` or
    `List<String?>?` for an extension of `List<String>?`. Safe calls
    narrow the outer nullability and still check the element types.
    Kotlinc 2.5.0 also uses its receiver-nullability warning for
    nullable receivers whose nested types alone mismatch. The same
    source position receives `K12013` since changing the call to a safe
    call cannot repair that mismatch. That occurrence carries the
    compiler receiver-warning counterpart, so
    `@Suppress("RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")`
    silences it without silencing a `K12013` occurrence whose compiler
    name is `TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS` (REQ-3427). An
    extension of its own bare type parameter (`T.also()`,
    `(T & Any).use()`) is compared only when the call writes its type
    arguments. An extension of `kotlin.collections` is not reported when
    it, or an overload in that package, takes the class and the
    nullability of the enhanced receiver, whatever its arguments are
    (`List<T>.asReversed()` beside `MutableList<T>.asReversed()`).
  - A lambda returns its last expression and the value of each `return`
    that leaves it, also from a nested lambda or inside another
    expression. An anonymous or a local function is compared with the
    result type it declares, whatever a call expects of it. An `if`, a
    `when`, a `try`, an elvis operator, and their branches are not
    reported as the result of a function literal.
- **Compiler release:** The value of a `return` statement or a lambda is
  reported for a compiler from 2.2.0 on. A compiler before 2.2.0 ignores
  the `jakarta.annotation` annotations, and one before 2.3.20 the
  mutability annotations, whatever its arguments say (SPC-0180). This
  holds for `K12014` and `K12015` too.
- **Message:**
  `"Java type mismatch: inferred type is '{0}', but '{1}' was expected."`
- **`quickfix` code action:** None. Repair depends on caller intent
  (handling `null` with `?:` or `!!`, widening the expected type to
  nullable, copying a read-only collection, or configuring the Java
  annotation mode).
- **Compiler reference:**
  `kotlinc["TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`, and
  `NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS` before 2.3.20. An
  extension mismatch whose enhanced receiver is nullable and whose
  nested mismatch receives `K12013` carries the occurrence counterpart
  `RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS`.

### K12014 ReceiverNullabilityMismatchBasedOnJavaAnnotations

- **Trigger:** After a Kotlin member call, property access, or operator
  call (including unary `!` calling `Boolean.not()`) without `?.`
  resolves to a concrete declaration, its receiver's unenhanced Java
  type is not `Nullable` while its warning-mode Java annotation
  enhancement (`WarningEnhancementOrigin::JavaAnnotation`) is
  `Nullable`, and the selected target is a member or an extension whose
  substituted receiver type rejects null (see `K12013`) (`REQ-8911`,
  `REQ-9721`). A receiver of an extension reports one of `K12014`,
  `K12013`, and `K12016`; an explicit type-argument origin on either
  whole type takes `K12016` (see that code). A receiver with annotation
  enhancements that is both newly nullable and read-only reports
  `K12014` when the selected extension rejects null. A member selected
  on the flexible base type (such as `String.toString()`) requires a
  non-null dispatch receiver and reports `K12014`; unresolved calls and
  property accesses stay silent.
- **Message:**
  `"Only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type '{0}'."`
- **`quickfix` code action:** None. Choosing between `?.`, `!!`, and an
  explicit null guard depends on the caller's null-handling behavior.
- **Compiler reference:**
  `kotlinc["RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`.

### K12015 ReceiverMutabilityMismatchBasedOnJavaAnnotations

- **Trigger:** After a Kotlin dispatch member call (`.` or `?.`) or
  indexed assignment (`set`) resolves to a concrete declaration on a
  mutable collection type, its receiver's warning-mode Java mutability
  annotation enhancement (`@Unmodifiable` or `@UnmodifiableView`, `warn`
  mode by default before Kotlin 2.5, preserved across `!!`, `?.`, and
  nullability smart casts) is a read-only Kotlin collection interface
  (`List`, `Set`, `Map`, `Collection`, `Iterable`, `Iterator`,
  `ListIterator`) that does not offer the selected signature
  (`REQ-8911`, `REQ-9721`). Extension-receiver mutability mismatches
  (such as `+=` resolving to `MutableCollection.plusAssign`) report
  `K12013` instead; unresolved calls stay silent. From Kotlin 2.5 on
  both annotations default to `strict`, so the member is unresolved
  (`K06004`) instead.
- **Message:**
  `"Java type mismatch: inferred receiver type is '{0}', but a member from '{1}' is called on it."`
- **`quickfix` code action:** None. Repair requires deciding whether to
  copy into a mutable collection or remove the mutating call.
- **Compiler reference:**
  `kotlinc["RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`.

### K12016 NullabilityMismatchBasedOnExplicitTypeArgumentsForJava

- **Trigger:** When `DontMakeExplicitNullableJavaTypeArgumentsFlexible`
  is disabled (Kotlin language version `< 2.4` or
  `-XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible`), an
  explicit nullable type argument on a Java generic call is kept
  flexible with an `ExplicitTypeArgument` warning enhancement, including
  when substituting a callback parameter before lambda attribution. A
  platform occurrence preserves the warning projection (SPC-0510). Any
  downstream value-position mismatch where the actual or the expected
  type itself, not an argument of it, has an enhancement of origin
  `ExplicitTypeArgument`, or any resolved unsafe member/property access
  on a receiver of such a type, emits `K12016` (`REQ-8911`, `REQ-9721`).
  A selected extension function or property compares its actual receiver
  and substituted receiver type under the same value-position rule. If
  either whole type has the explicit origin, `K12016` takes precedence
  over `K12013` and `K12014`. Safe access and a receiver type that
  already accepts the enhanced type avoid that warning. With the feature
  enabled, the explicit argument stays nullable, so a call or property
  access requiring a non-null receiver instead reports `K12004`.
- **Compiler release:** Reported for a compiler from 2.2.0 on
  (SPC-0180).
- **Message:**
  `"Java type mismatch because of nullable type argument '{0}', as not-null '{1}' was expected."`
- **`quickfix` code action:** None. Repair depends on whether the
  explicit type argument should be non-null or the consuming position
  should accept `null`.
- **Compiler reference:**
  `kotlinc["NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA"]`.

### K12017 TypeMismatchWhenFlexibilityChanges

- **Trigger:** When
  `ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces`
  is disabled (Kotlin language version `< 2.1` or
  `-XXLanguage:-ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces`),
  a Kotlin SAM constructor lambda for a JDK `java.util.function.*`
  functional interface whose type arguments are inferred from an
  expected type (or explicit in Kotlin `< 2.1`) returns a nullable
  expression (tail, `if`/`when` branch, or labeled `return@`) where the
  instantiated SAM return type is non-null (`REQ-8911`, `REQ-9721`). A
  Kotlin type variable whose declared bounds admit null has a nullable
  result even without a written `?`. A platform value may satisfy the
  non-null result through its lower bound. An explicitly nullable value
  cannot satisfy a concrete non-null result or a type variable whose
  bounds exclude null, including a definitely non-null variable. When
  the feature is enabled, the same return reports `K12001`.
- **Compiler release:** Reported for a compiler from 2.0.20 on
  (SPC-0180).
- **Message:**
  `"Argument type mismatch: actual type is '{0}', but '{1}' was expected."`
- **`quickfix` code action:** None. Repair depends on whether the SAM
  type argument should be nullable or the lambda should return a
  non-null fallback.
- **Compiler reference:**
  `kotlinc["TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES"]`.

### Conditions

The conditions below identify the diagnostic rule and its fixture
coverage (`REQ-9433`).

| Code     | Condition                                          | Kind       | What the fixture shows                                                                                                                                                                 |
| -------- | -------------------------------------------------- | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K12001` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12001` | `generic-sam-return-retains-nullable-bounds`       | fires      | Nullable results cannot satisfy a concrete, bounded or definitely non-null SAM result. Unconstrained result variables and Java platform return values remain accepted.                 |
| `K12001` | `binary-annotation-strict`                         | binary     | Annotation-enhanced Java declarations are checked in strict mode.                                                                                                                      |
| `K12001` | `complementary-branches`                           | fires      | A nullable type argument that one branch gives reaches the element of the joined type.                                                                                                 |
| `K12001` | `java-annotations-j-specify-strict-mode`           | fires      | Java Annotations J Specify Strict Mode.                                                                                                                                                |
| `K12001` | `java-annotations-jsr305-strict-mode`              | fires      | Java Annotations Jsr305 Strict Mode.                                                                                                                                                   |
| `K12001` | `java-explicit-nullable-type-arg-strict`           | fires      | Java Explicit Nullable Type Arg Strict.                                                                                                                                                |
| `K12001` | `java-not-null-type-variable`                      | fires      | Java Not Null Type Variable.                                                                                                                                                           |
| `K12001` | `java-sam-flexibility-strict`                      | fires      | Java Sam Flexibility Strict.                                                                                                                                                           |
| `K12001` | `non-null-value-for-non-null-type`                 | near-miss  | Non Null Value For Non Null Type.                                                                                                                                                      |
| `K12001` | `nullable-call-to-non-null`                        | fires      | Nullable Call To Non Null.                                                                                                                                                             |
| `K12001` | `nullable-member-call-to-non-null`                 | fires      | Nullable Member Call To Non Null.                                                                                                                                                      |
| `K12001` | `nullable-target`                                  | near-miss  | Nullable Target.                                                                                                                                                                       |
| `K12001` | `nullable-type-variable-occurrence-stays-nullable` | fires      | Nullable Type Variable Occurrence Stays Nullable.                                                                                                                                      |
| `K12001` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12001` | `return-non-null-value-for-non-null-return-type`   | near-miss  | Return Non Null Value For Non Null Return Type.                                                                                                                                        |
| `K12001` | `unknown-result`                                   | unknown    | An unresolved initializer call does not establish a nullability mismatch.                                                                                                              |
| `K12001` | `hidden-callable-source-extrema`                   | near-miss  | Hidden nullable source overloads leave the visible non-null return types available.                                                                                                    |
| `K12001` | `iterable-extrema-nullability`                     | fires      | Nullable extrema cannot initialize non-null values.                                                                                                                                    |
| `K12001` | `java-annotation-family`                           | fires      | `NonNull` of `com.android.annotations` and `io.reactivex.annotations` refuses a nullable argument.                                                                                     |
| `K12002` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12002` | `binary-type`                                      | binary     | A declared non-null JDK class type rejects null.                                                                                                                                       |
| `K12002` | `java-override-vararg-element`                     | fires      | A null literal passed to a non-null Kotlin vararg element or array inherited by a Java override reports at the argument, while nullable elements remain applicable.                    |
| `K12002` | `jsr305-unknown-default`                           | binary     | An explicit `@Nonnull(when = When.UNKNOWN)` accepts null under a non-null parameter default; an unannotated parameter in the same scope rejects it.                                    |
| `K12002` | `jsr305-unknown-meta`                              | fires      | A source nickname or default carrying `When.UNKNOWN` accepts null. Explicitly non-null parameters and siblings outside the default still reject it.                                    |
| `K12002` | `null-expression-body-for-non-null-return-type`    | fires      | Null Expression Body For Non Null Return Type.                                                                                                                                         |
| `K12002` | `null-for-unresolved-type`                         | unknown    | Null For Unresolved Type.                                                                                                                                                              |
| `K12002` | `null-inferred-return-type-does-not-flag-ek1202`   | near-miss  | Null Inferred Return Type Does Not Flag Ek1202.                                                                                                                                        |
| `K12002` | `null-literal-for-inferred-type`                   | near-miss  | Null Literal For Inferred Type.                                                                                                                                                        |
| `K12002` | `null-literal-for-non-null-local`                  | fires      | Null Literal For Non Null Local.                                                                                                                                                       |
| `K12002` | `null-literal-for-non-null-primitive`              | fires      | Null Literal For Non Null Primitive.                                                                                                                                                   |
| `K12002` | `null-literal-for-nullable-type`                   | near-miss  | Null Literal For Nullable Type.                                                                                                                                                        |
| `K12002` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12002` | `return-null-for-non-null-return-type`             | fires      | Return Null For Non Null Return Type.                                                                                                                                                  |
| `K12002` | `return-null-for-nullable-return-type`             | near-miss  | Return Null For Nullable Return Type.                                                                                                                                                  |
| `K12002` | `return-null-from-method`                          | fires      | Return Null From Method.                                                                                                                                                               |
| `K12002` | `java-mapped-member-nullability`                   | fires      | A mapped Java collection member rejects null for a non-null parameter.                                                                                                                 |
| `K12002` | `java-overrides-kotlin-generic-nullability`        | fires      | A Java override of a Kotlin definitely non-null type-variable parameter rejects null.                                                                                                  |
| `K12002` | `java-override-plain-type-variable`                | near-miss  | A Java override of a plain Kotlin type-variable parameter accepts null, including with a non-null bound.                                                                               |
| `K12002` | `java-bytecode-module-null-marked`                 | binary     | A compiled module nullness default prohibits a null argument.                                                                                                                          |
| `K12002` | `java-bytecode-package-null-marked`                | binary     | A compiled package nullness default prohibits null arguments.                                                                                                                          |
| `K12002` | `java-source-module-null-marked`                   | fires      | A source module nullness default prohibits a null argument.                                                                                                                            |
| `K12002` | `java-source-package-null-marked`                  | fires      | A source package nullness default prohibits null arguments.                                                                                                                            |
| `K12002` | `java-annotation-of-an-array`                      | fires      | A declaration annotation before a Java array type makes the array non-null, and a type-use annotation there only its element.                                                          |
| `K12002` | `java-annotations-of-one-type`                     | fires      | A strict Java annotation prevails over a warning one, and two that contradict each other leave the default of the scope.                                                               |
| `K12002` | `java-declaration-annotations-first`               | fires      | The annotations of a Java declaration count before those of its type, in source and in a class file.                                                                                   |
| `K12002` | `java-ignored-annotation`                          | fires      | An ignored Java annotation hides neither another annotation of the type nor the default of the scope.                                                                                  |
| `K12002` | `java-scope-defaults`                              | fires      | The innermost Java scope with a default decides, and contradicting defaults of one scope cancel.                                                                                       |
| `K12002` | `java-unread-annotation`                           | fires      | An annotation the compiler does not read hides neither another annotation nor the default of the scope.                                                                                |
| `K12002` | `java-unspecified-nested-nullness`                 | fires      | A Java override inherits the nullability of each type argument and array element by itself, whatever the type around it states.                                                        |
| `K12002` | `java-unspecified-nullness-is-not-inherited`       | fires      | A Java override inherits nullability except where its own type or scope is unspecified.                                                                                                |
| `K12003` | -                                                  | binary     | The check is structural and reads the super receiver syntax.                                                                                                                           |
| `K12003` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12003` | -                                                  | unknown    | The rule reads the written super receiver and safe-call operator.                                                                                                                      |
| `K12003` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12003` | `super-plain-call`                                 | near-miss  | Super Plain Call.                                                                                                                                                                      |
| `K12003` | `super-qualified-safe-call`                        | fires      | Super Qualified Safe Call.                                                                                                                                                             |
| `K12003` | `super-safe-call`                                  | fires      | Super Safe Call.                                                                                                                                                                       |
| `K12003` | `this-safe-call`                                   | near-miss  | This Safe Call.                                                                                                                                                                        |
| `K12004` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12004` | `binary-nullable-companion-extension`              | binary     | A non-null member extension on the binary AST receiver requires a safe call when the operand may be null.                                                                              |
| `K12004` | `after-chain`                                      | fires      | A safe-call chain's receiver is nullable again after the chain ends                                                                                                                    |
| `K12004` | `after-loop-exit`                                  | fires      | A while loop guarded by a non-null check and another condition can exit with a null receiver                                                                                           |
| `K12004` | `after-reassignment`                               | fires      | A nullable reassignment inside a guarded while loop makes the next member access unsafe                                                                                                |
| `K12004` | `after-try`                                        | fires      | An assertion in a try body does not establish non-nullness after a completing catch                                                                                                    |
| `K12004` | `after-when`                                       | fires      | An assertion in one when arm does not establish non-nullness after the join                                                                                                            |
| `K12004` | `alias-as-receiver`                                | fires      | A guard on a property of a captured alias whose receiver identity can change leaves the access nullable.                                                                               |
| `K12004` | `alias-at-join`                                    | fires      | An unstable alias retained by all live paths cannot narrow itself. Different incoming sources do not narrow either source.                                                             |
| `K12004` | `alias-of-alias`                                   | fires      | A chain of copied values does not narrow a place whose identity is unstable at the guard.                                                                                              |
| `K12004` | `alias-of-mutable-source`                          | fires      | A mutable source holding a new value or a copy whose identity is unstable does not get the old value’s narrowing.                                                                      |
| `K12004` | `alias-written-after-loop`                         | fires      | A class declared within a loop can be observed after a later assignment reached by breaking from the loop.                                                                             |
| `K12004` | `alias-written-by-closure`                         | fires      | A guard on an inferred local whose identity a closure can change does not establish its non-nullness.                                                                                  |
| `K12004` | `also-check-not-null`                              | fires      | A checkNotNull inside also does not establish non-nullness outside the callback                                                                                                        |
| `K12004` | `annotated-array-element-nullability`              | fires      | Annotated Array Element Nullability.                                                                                                                                                   |
| `K12004` | `apply-require-not-null`                           | fires      | A requireNotNull inside apply does not establish non-nullness outside the callback                                                                                                     |
| `K12004` | `arm-write`                                        | fires      | A nullable write in one when arm clears the narrowing at the join                                                                                                                      |
| `K12004` | `before-the-write`                                 | fires      | An explicitly nullable local is read before a non-null assignment                                                                                                                      |
| `K12004` | `binary-member`                                    | binary     | A nullable JDK receiver is used for a member call.                                                                                                                                     |
| `K12004` | `binary-record-accessor`                           | binary     | The compiler-generated accessor of a class-file Java record carries its nullable signature.                                                                                            |
| `K12004` | `break-before-assertion`                           | fires      | A break path before an assertion leaves the receiver nullable after the loop                                                                                                           |
| `K12004` | `break-in-when-condition`                          | fires      | A break inside a when condition can complete an otherwise endless loop                                                                                                                 |
| `K12004` | `captured-inferred-alias`                          | fires      | An inferred copy of a nullable parameter is guarded after a local class that can assign to the copy is declared.                                                                       |
| `K12004` | `catch-continues`                                  | fires      | A caught throw lets the null branch complete normally                                                                                                                                  |
| `K12004` | `catch-write`                                      | fires      | A nullable write in one catch clears the narrowing after the try expression                                                                                                            |
| `K12004` | `catch`                                            | fires      | An assertion that can throw does not narrow the receiver in the catch                                                                                                                  |
| `K12004` | `caught-write`                                     | fires      | A catch that completes after a nullable assignment can leave the receiver nullable                                                                                                     |
| `K12004` | `chain-fallback`                                   | fires      | The Elvis fallback of a safe-call chain cannot assume its receiver is non-null                                                                                                         |
| `K12004` | `completed-generic-call`                           | fires      | A completed generic invocation whose inferred result is nullable cannot be a receiver of an unsafe access                                                                              |
| `K12004` | `conditional-contract`                             | fires      | A checkNotNull evaluated only in an Elvis fallback does not narrow after it                                                                                                            |
| `K12004` | `conditional-loop`                                 | fires      | A conditional loop in a null branch may complete without entering its body                                                                                                             |
| `K12004` | `conditional-write`                                | fires      | A nullable assignment on one branch clears the narrowing after the join                                                                                                                |
| `K12004` | `continue-before-assertion`                        | fires      | A continue before an assertion leaves a nullable path through the loop condition                                                                                                       |
| `K12004` | `dead-condition-near-miss`                         | fires      | A compound condition in dead code establishes only facts guaranteed by its specific outcome.                                                                                           |
| `K12004` | `dead-elvis`                                       | fires      | An Elvis in dead code leaves its receiver nullable even if the fallback diverges.                                                                                                      |
| `K12004` | `dead-join`                                        | fires      | An unreachable join does not establish a new non-null narrowing                                                                                                                        |
| `K12004` | `dead-right-operand-write`                         | fires      | A possible right-operand write in dead code clears prior non-null facts at the join.                                                                                                   |
| `K12004` | `declared-nullable`                                | fires      | A branch-local null check does not change the declared nullable type after the branch                                                                                                  |
| `K12004` | `delegated-alias-destination`                      | fires      | Assigning a nullable value to a delegated local does not make the delegate read an alias of the source.                                                                                |
| `K12004` | `delegated-alias-source`                           | fires      | A local copy of a delegated local read has a separate value identity and cannot prove the other read non-null.                                                                         |
| `K12004` | `different-targets`                                | fires      | A disjunction of type checks on different receivers does not prove either receiver non-null                                                                                            |
| `K12004` | `disjunction-guard`                                | fires      | A while guard that disjoins a non-null check with another condition can enter the body with a null receiver                                                                            |
| `K12004` | `else-stays-nullable`                              | fires      | The else branch of a positive type test still permits null                                                                                                                             |
| `K12004` | `elvis-completes`                                  | fires      | A safe-call result with a completing Elvis fallback does not prove its receiver non-null                                                                                               |
| `K12004` | `elvis-guarded`                                    | near-miss  | Elvis Guarded.                                                                                                                                                                         |
| `K12004` | `elvis`                                            | fires      | An assertion evaluated only in an Elvis fallback does not narrow after it                                                                                                              |
| `K12004` | `empty-loop`                                       | fires      | A loop that can execute zero times cannot establish a non-null narrowing on exit                                                                                                       |
| `K12004` | `empty-when-completes`                             | fires      | An empty when in a null branch completes normally                                                                                                                                      |
| `K12004` | `exceptional-write`                                | fires      | A catch may observe a nullable write made before a throwing assertion                                                                                                                  |
| `K12004` | `exit-guard-write`                                 | fires      | A nullable assignment in an exit guard can reach the continuation                                                                                                                      |
| `K12004` | `exit-stays-nullable`                              | fires      | A continuation after returning on a positive type test still permits null                                                                                                              |
| `K12004` | `explicit-break`                                   | fires      | A conditional break can exit an otherwise endless null-branch loop                                                                                                                     |
| `K12004` | `finally-sees-catch-write`                         | fires      | A finally body observes a nullable write even on a returning catch path                                                                                                                |
| `K12004` | `finally-sees-early-exit`                          | fires      | A finally body can observe the null receiver on an early-return path                                                                                                                   |
| `K12004` | `finally-write`                                    | fires      | A nullable write in finally clears the narrowing on affected paths                                                                                                                     |
| `K12004` | `guard-write`                                      | fires      | A nullable write in a compound guard clears its earlier narrowing                                                                                                                      |
| `K12004` | `guard-on-other-receiver`                          | fires      | A guard on a different implicit or explicit receiver leaves this receiver's nullable property unrefined.                                                                               |
| `K12004` | `classifier-qualifier-smart-cast`                  | near-miss  | Repeated stable object, companion and enum-entry property reads keep a guard; a member import alias refers to its declaration.                                                         |
| `K12004` | `classifier-qualifier-distinct-receivers`          | fires      | A guard on a class-name companion qualifier or qualified enum entry does not narrow a different qualifier or imported receiver path.                                                   |
| `K12004` | `infer-check-not-null-stdlib`                      | near-miss  | Infer Check Not Null Stdlib.                                                                                                                                                           |
| `K12004` | `infer-check-not-null`                             | fires      | Infer Check Not Null.                                                                                                                                                                  |
| `K12004` | `infer-null-safety`                                | near-miss  | Infer Null Safety.                                                                                                                                                                     |
| `K12004` | `infer-nullable-chains`                            | near-miss  | Infer Nullable Chains.                                                                                                                                                                 |
| `K12004` | `j-specify-array-element-nullability`              | fires      | J Specify Array Element Nullability.                                                                                                                                                   |
| `K12004` | `java-annotation-family-nullability`               | fires      | Java Annotation Family Nullability.                                                                                                                                                    |
| `K12004` | `java-annotation-of-an-array`                      | fires      | A declaration annotation before a Java array type makes the array nullable, and a type-use annotation there only its element.                                                          |
| `K12004` | `java-annotations-j-specify-strict-mode`           | fires      | Java Annotations J Specify Strict Mode.                                                                                                                                                |
| `K12004` | `java-annotations-jsr305-strict-mode`              | fires      | Java Annotations Jsr305 Strict Mode.                                                                                                                                                   |
| `K12004` | `java-declaration-annotations-first`               | fires      | The annotations of a Java field count before those of its type, in source and in a class file.                                                                                         |
| `K12004` | `java-nullable-bounds`                             | fires      | Java Nullable Bounds.                                                                                                                                                                  |
| `K12004` | `java-record-accessor-nullability`                 | near-miss  | A source Java record accessor remains a platform type in Kotlin.                                                                                                                       |
| `K12004` | `joined-distinct-aliases`                          | fires      | Two mutable locals copy different sources on alternative paths, so a guard on one does not narrow the other.                                                                           |
| `K12004` | `lambda`                                           | fires      | An assertion in an ordinary lambda does not establish non-nullness in the caller                                                                                                       |
| `K12004` | `let-assertion`                                    | fires      | An assertion in let does not establish non-nullness outside the callback                                                                                                               |
| `K12004` | `loop-when-condition-write`                        | fires      | A nullable write in a when condition on a back edge clears the loop-body narrowing                                                                                                     |
| `K12004` | `loop-write`                                       | fires      | A nullable back-edge assignment prevents a non-null narrowing at loop entry and exit                                                                                                   |
| `K12004` | `member-val-guarded`                               | near-miss  | Member Val Guarded.                                                                                                                                                                    |
| `K12004` | `nested-let-exit`                                  | fires      | A return to an outer inline lambda does not establish non-nullness after the inner let                                                                                                 |
| `K12004` | `nested-null`                                      | fires      | A nested null branch that completes leaves a nullable continuation                                                                                                                     |
| `K12004` | `nested-return-to-outer-run`                       | fires      | Returning from an inner lambda to an outer run does not narrow the caller                                                                                                              |
| `K12004` | `extension-explicit-origin-strict-gate`            | fires      | Under the strict feature default, a nullable Java type argument cannot be the receiver of a non-null extension function or property.                                                   |
| `K12004` | `non-null-receiver-extension-call`                 | fires      | Non Null Receiver Extension Call.                                                                                                                                                      |
| `K12004` | `null-checked-call`                                | near-miss  | Null Checked Call.                                                                                                                                                                     |
| `K12004` | `null-entry`                                       | fires      | A null entry of a when on a safe-call result does not prove the receiver non-null                                                                                                      |
| `K12004` | `null-or-value-entry`                              | fires      | A when entry matching either a value or null does not prove the receiver non-null                                                                                                      |
| `K12004` | `null-result`                                      | fires      | A null safe-call result does not prove the receiver non-null                                                                                                                           |
| `K12004` | `null`                                             | fires      | A local assigned null is an unsafe receiver                                                                                                                                            |
| `K12004` | `nullable-alternative`                             | fires      | A disjunction containing a nullable type test can succeed for a null receiver                                                                                                          |
| `K12004` | `nullable-comparison`                              | fires      | Equality with a nullable operand does not prove a safe-call receiver non-null                                                                                                          |
| `K12004` | `nullable-definitely-non-null-result`              | fires      | A function returns a `T & Any` made nullable, by a type argument or a safe call, so its result is `T?`.                                                                                |
| `K12004` | `nullable-disjunction`                             | fires      | A while disjunction of a type test and an unrelated condition can enter the body with a null receiver                                                                                  |
| `K12004` | `nullable-receiver-extension-call`                 | near-miss  | Nullable Receiver Extension Call.                                                                                                                                                      |
| `K12004` | `nullable-keys-and-completed-function-results`     | near-miss  | Nullable keys select nullable toString, and completed non-null function results accept subsequent member calls.                                                                        |
| `K12004` | `nullable-receiver`                                | fires      | A property assignment or lexical receiver-function invocation through a nullable receiver requiring non-null is unsafe                                                                 |
| `K12004` | `nullable-safe-call`                               | near-miss  | Nullable Safe Call.                                                                                                                                                                    |
| `K12004` | `nullable-tail`                                    | fires      | A conditional expression with a completing null branch leaves its receiver nullable                                                                                                    |
| `K12004` | `nullable-type-test`                               | fires      | A test for a nullable type on a safe-call result does not prove the receiver non-null                                                                                                  |
| `K12004` | `nullable-type-variable-occurrence-stays-nullable` | fires      | Nullable Type Variable Occurrence Stays Nullable.                                                                                                                                      |
| `K12004` | `nullable-value`                                   | fires      | A nullable assignment replaces a local's previous non-null narrowing                                                                                                                   |
| `K12004` | `nullable-when-exit`                               | fires      | A completing arm of an exhaustive `when` leaves a live nullable path at the join.                                                                                                      |
| `K12004` | `on-nullable-param`                                | fires      | Unsafe Call On Nullable Param.                                                                                                                                                         |
| `K12004` | `outer-break`                                      | fires      | A labeled break to the outer loop can complete the null branch                                                                                                                         |
| `K12004` | `reassigned-alias`                                 | fires      | A guard on a copy that has been reassigned does not narrow its old source.                                                                                                             |
| `K12004` | `reassigned-local`                                 | fires      | Reassigning null to a narrowed local makes subsequent member access unsafe                                                                                                             |
| `K12004` | `reassigned-number`                                | fires      | Reassigning null to a narrowed numeric local makes a direct inc call unsafe                                                                                                            |
| `K12004` | `reassigned-property`                              | fires      | A nullable property write clears the earlier guard on the same property while a separately read non-null value remains usable.                                                         |
| `K12004` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12004` | `repeat-unknown-kind`                              | unknown    | An assertion in a repeat callback does not establish non-nullness afterward                                                                                                            |
| `K12004` | `run-anon-fun-local-return`                        | fires      | A local return in an anonymous function passed to run leaves the caller's receiver nullable                                                                                            |
| `K12004` | `run-assertion-before-return`                      | fires      | An assertion before a labeled return in run does not narrow the caller                                                                                                                 |
| `K12004` | `run-assertion`                                    | fires      | An assertion in run does not establish non-nullness outside the callback                                                                                                               |
| `K12004` | `run-explicit-label-local-return`                  | fires      | A return to an explicitly labeled run lambda leaves the caller's receiver nullable                                                                                                     |
| `K12004` | `run-labeled-local-return`                         | fires      | A return to run leaves the caller's receiver nullable                                                                                                                                  |
| `K12004` | `run-labeled-return-branch-completes`              | fires      | A labeled return lets a run in the null branch complete                                                                                                                                |
| `K12004` | `run-non-local-return`                             | fires      | A non-local return in run does not establish a non-null narrowing in the caller                                                                                                        |
| `K12004` | `safe-and-asserted-calls-are`                      | near-miss  | Safe And Asserted Calls Are.                                                                                                                                                           |
| `K12004` | `safe-call-of-unit-returning-function`             | near-miss  | Safe Call Of Unit Returning Function.                                                                                                                                                  |
| `K12004` | `safe-call`                                        | fires      | An assertion in a conditionally evaluated safe-call argument does not narrow afterward                                                                                                 |
| `K12004` | `safe-cast-completes`                              | fires      | A safe cast of a safe-call result with a completing Elvis fallback proves no non-null receiver                                                                                         |
| `K12004` | `safe-let`                                         | fires      | An assertion in a safely invoked let does not narrow afterward                                                                                                                         |
| `K12004` | `safe-read-alias`                                  | fires      | A guarded mutable local holding the result of a safe read of a mutable property does not establish the receiver’s non-nullness.                                                        |
| `K12004` | `shadowed-implicit-alias`                          | fires      | A guard on a captured alias of an outer lambda parameter does not narrow a different inner implicit parameter.                                                                         |
| `K12004` | `short-circuit`                                    | fires      | An assertion on the conditional right operand of a short-circuit expression does not narrow afterward                                                                                  |
| `K12004` | `sibling`                                          | fires      | A sibling when arm cannot use an assertion from another arm                                                                                                                            |
| `K12004` | `smart-cast-and-chain`                             | near-miss  | Smart Cast And Chain.                                                                                                                                                                  |
| `K12004` | `unequal-result`                                   | fires      | Inequality with a non-null operand does not prove a safe-call receiver non-null                                                                                                        |
| `K12004` | `unguarded-receiver`                               | fires      | A nullable parameter accessed without a guard remains an unsafe receiver                                                                                                               |
| `K12004` | `unknown-receiver`                                 | unknown    | An unresolved input prevents the rule from establishing a violation.                                                                                                                   |
| `K12004` | `unresolved-member`                                | recovery   | An absent member on a known nullable receiver reports the unresolved reference alone.                                                                                                  |
| `K12004` | `unsafe-call`                                      | fires      | Member access through a nullable type alias or instantiated generic type alias is unsafe                                                                                               |
| `K12004` | `unsafe-extension-property-dispatch`               | fires      | Unsafe Extension Property Dispatch.                                                                                                                                                    |
| `K12004` | `unsafe-method-call-on-nullable`                   | fires      | Unsafe Method Call On Nullable.                                                                                                                                                        |
| `K12004` | `unstable-comparison-value`                        | fires      | Equality with an unstable nullable property does not prove a safe-call receiver non-null                                                                                               |
| `K12004` | `unstable-entry-value`                             | fires      | A when entry matching an unstable nullable property does not prove a safe-call receiver non-null                                                                                       |
| `K12004` | `untested-value`                                   | fires      | A safe-call chain cannot narrow another nullable value that it never tested                                                                                                            |
| `K12004` | `when-condition-write`                             | fires      | A nullable write in an earlier when condition clears the narrowing for a later arm                                                                                                     |
| `K12004` | `with-assertion`                                   | fires      | An assertion in with does not establish non-nullness outside the callback                                                                                                              |
| `K12004` | `with-named-block`                                 | fires      | A reordered named block argument to with does not leak its assertion into the caller                                                                                                   |
| `K12004` | `with-named-receiver-lambda`                       | fires      | A lambda supplied as the named receiver argument to with does not establish non-nullness in the caller                                                                                 |
| `K12004` | `write-in-comparison`                              | fires      | A nullable receiver assignment in the other equality operand invalidates the receiver narrowing                                                                                        |
| `K12004` | `write-in-earlier-link`                            | fires      | A nullable assignment in an earlier safe-call link clears the narrowing in a later link                                                                                                |
| `K12004` | `written-after-test`                               | fires      | A nullable write after a type test in a conjunction invalidates the receiver narrowing                                                                                                 |
| `K12004` | `written-in-the-loop`                              | fires      | A nullable assignment in a loop prevents a non-null narrowing at the next iteration                                                                                                    |
| `K12004` | `enclosing-builtin-member-extension`               | near-miss  | An enclosing built-in member does not hide an extension accepting a nullable receiver.                                                                                                 |
| `K12004` | `unsafe-member`                                    | fires      | A member read on a nullable receiver within an overloaded Java call requires a safe call.                                                                                              |
| `K12004` | `after-safe-call`                                  | fires      | the path that skips a safe-call selector keeps the receiver nullable                                                                                                                   |
| `K12004` | `callee-read-before-arguments`                     | fires      | a callee is read before the arguments of its call narrow it                                                                                                                            |
| `K12004` | `common-non-null-join`                             | near-miss  | branches that each leave a non-null value join to one                                                                                                                                  |
| `K12004` | `contract-on-property`                             | near-miss  | a contract narrows a stable property                                                                                                                                                   |
| `K12004` | `do-while-reachable-exits`                         | near-miss  | each reachable exit of a `do`-`while` carries the narrowing                                                                                                                            |
| `K12004` | `elvis-exit-operand`                               | near-miss  | an elvis whose fallback never completes proves its operand non-null                                                                                                                    |
| `K12004` | `elvis-fallback-completes`                         | fires      | an elvis whose fallback completes proves nothing about its operand                                                                                                                     |
| `K12004` | `guard-on-stable-property`                         | near-miss  | a null guard on a stable property narrows it                                                                                                                                           |
| `K12004` | `guarded-assignment-in-loop`                       | fires      | a guarded assignment of a nullable value in a loop stays nullable                                                                                                                      |
| `K12004` | `inline-loop-exit-after-assertion`                 | near-miss  | a loop exit in an inline lambda after an assertion keeps the narrowing                                                                                                                 |
| `K12004` | `loop-compound-condition`                          | near-miss  | a compound loop condition narrows its body                                                                                                                                             |
| `K12004` | `null-check-after-loop`                            | near-miss  | a null check after a loop narrows the receiver                                                                                                                                         |
| `K12004` | `nullable-join`                                    | fires      | a join with a value of a nullable type parameter stays nullable                                                                                                                        |
| `K12004` | `safe-call-chain-link`                             | near-miss  | each link of a safe-call chain sees the earlier receivers non-null                                                                                                                     |
| `K12004` | `safe-call-equality-non-literal`                   | near-miss  | equality with a non-null value narrows a safe-call receiver                                                                                                                            |
| `K12004` | `safe-call-result`                                 | near-miss  | a non-null safe-call result proves its receiver non-null                                                                                                                               |
| `K12004` | `safe-call-selector`                               | near-miss  | a safe-call selector sees its receiver non-null                                                                                                                                        |
| `K12004` | `shadowed-contract-name`                           | fires      | a source function named like a standard-library check narrows nothing                                                                                                                  |
| `K12004` | `smart-cast-flow`                                  | fires      | a smart cast ends where the declared nullable type returns                                                                                                                             |
| `K12004` | `stdlib-contract`                                  | near-miss  | a standard-library contract narrows the receiver                                                                                                                                       |
| `K12004` | `unsafe-call-on-nullable-map-element`              | fires      | A nullable transform result remains nullable through ordinary `map`, while `mapNotNull` produces non-null elements.                                                                    |
| `K12004` | `when-branch`                                      | fires      | a `when` branch narrows its subject only where its conditions prove it                                                                                                                 |
| `K12004` | `when-branches-in-order`                           | near-miss  | a subjectless `when` branch sees the earlier conditions as false                                                                                                                       |
| `K12004` | `while-conjunction-reassignment`                   | near-miss  | a `while` conjunction narrows again after a reassignment                                                                                                                               |
| `K12004` | `java-sam-nullable-param-to-string`                | near-miss  | A nullable Java SAM parameter accepts the nullable toString extension.                                                                                                                 |
| `K12004` | `nested-result-sequence-map-not-null`              | near-miss  | A nested generic callback result is made non-null by mapNotNull.                                                                                                                       |
| `K12004` | `nullable-to-string-inside-class-and-extension`    | fires      | Unsafe calls on nullable values remain diagnosed beside nullable toString extensions.                                                                                                  |
| `K12004` | `nullable-type-parameter-to-string-safe-let`       | near-miss  | Safe let permits toString on a nullable type parameter.                                                                                                                                |
| `K12004` | `nullable-type-parameter-unsafe-member`            | fires      | An ordinary member call on a nullable type parameter is unsafe.                                                                                                                        |
| `K12005` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12005` | `equality-on-nullable`                             | near-miss  | Equality On Nullable.                                                                                                                                                                  |
| `K12005` | `operator-after-null-check`                        | near-miss  | Operator After Null Check.                                                                                                                                                             |
| `K12005` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12005` | `unknown-receiver`                                 | unknown    | An unresolved input prevents the rule from establishing a violation.                                                                                                                   |
| `K12005` | `unsafe-arithmetic-on-nullable`                    | binary     | A nullable Int operand resolves its arithmetic operation through Kotlin built-ins.                                                                                                     |
| `K12005` | `unsafe-comparison-on-nullable`                    | fires      | Unsafe Comparison On Nullable.                                                                                                                                                         |
| `K12005` | `unsafe-index-on-nullable`                         | fires      | Unsafe Index On Nullable.                                                                                                                                                              |
| `K12005` | `loop-back-edge-null`                              | fires      | A simple nullable reassignment on a loop back edge leaves an increment receiver nullable.                                                                                              |
| `K12006` | -                                                  | binary     | The rule reads the flow-narrowed type of a local function value, rather than a member declaration.                                                                                     |
| `K12006` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12006` | `nullable-local-falls-back-to-function`            | near-miss  | An applicable outer function is selected when a nearer nullable callable cannot supply its own invoke receiver.                                                                        |
| `K12006` | `non-null-function-invoke`                         | near-miss  | Non Null Function Invoke.                                                                                                                                                              |
| `K12006` | `null-checked-invoke`                              | near-miss  | Null Checked Invoke.                                                                                                                                                                   |
| `K12006` | `alias-written-by-closure`                         | fires      | An inferred nullable function copy guarded after a closure can write it has no proven non-null value for implicit invocation.                                                          |
| `K12006` | `nullable-implicit-it`                             | fires      | The implicit `it` holds a nullable function and is called.                                                                                                                             |
| `K12006` | `nullable-value`                                   | fires      | A nullable receiver function is called on a receiver, as in `sink.it()`.                                                                                                               |
| `K12006` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12006` | `type-tested-value`                                | near-miss  | A type test gives a value of type `Any` a function type or a class with `invoke`.                                                                                                      |
| `K12006` | `unknown-receiver`                                 | unknown    | An unresolved input prevents the rule from establishing a violation.                                                                                                                   |
| `K12006` | `unsafe-implicit-invoke-on-nullable`               | fires      | Unsafe Implicit Invoke On Nullable.                                                                                                                                                    |
| `K12006` | `narrowed-receiver`                                | near-miss  | A null check narrows a nullable function value before invocation.                                                                                                                      |
| `K12006` | `nullable-implicit-it`                             | fires      | an implicit invoke of a nullable implicit lambda parameter                                                                                                                             |
| `K12006` | `nullable-value`                                   | fires      | an implicit invocation of a nullable function value                                                                                                                                    |
| `K12006` | `type-tested-value`                                | near-miss  | an implicit invocation after a non-null type test                                                                                                                                      |
| `K12008` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12008` | `binary-infix`                                     | binary     | A standard library infix function reads a nullable receiver.                                                                                                                           |
| `K12008` | `infix-call-after-null-check`                      | near-miss  | Infix Call After Null Check.                                                                                                                                                           |
| `K12008` | `infix-call-on-asserted-receiver`                  | near-miss  | Infix Call On Asserted Receiver.                                                                                                                                                       |
| `K12008` | `infix-call-on-non-null-receiver`                  | near-miss  | Infix Call On Non Null Receiver.                                                                                                                                                       |
| `K12008` | `on-nullable-local`                                | fires      | Unsafe Infix Call On Nullable Local.                                                                                                                                                   |
| `K12008` | `on-nullable-param`                                | fires      | Unsafe Infix Call On Nullable Param.                                                                                                                                                   |
| `K12008` | `on-nullable-var`                                  | fires      | Unsafe Infix Call On Nullable Var.                                                                                                                                                     |
| `K12008` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12008` | `unknown-receiver`                                 | unknown    | An unresolved input prevents the rule from establishing a violation.                                                                                                                   |
| `K12009` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12009` | `after-null-check`                                 | near-miss  | Iterator On Nullable After Null Check.                                                                                                                                                 |
| `K12009` | `iterator-on-non-null-iterable`                    | near-miss  | Iterator On Non Null Iterable.                                                                                                                                                         |
| `K12009` | `nullable-iterator-extension`                      | near-miss  | A nullable-receiver iterator extension answers the synthesized call.                                                                                                                   |
| `K12009` | `param`                                            | binary     | A nullable collection parameter is iterated through the standard library iterator.                                                                                                     |
| `K12009` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12009` | `unknown-receiver`                                 | unknown    | An unresolved input prevents the rule from establishing a violation.                                                                                                                   |
| `K12009` | `var`                                              | fires      | Iterator On Nullable Var.                                                                                                                                                              |
| `K12009` | `with-label`                                       | fires      | Iterator On Nullable With Label.                                                                                                                                                       |
| `K12010` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12010` | `nullable-component-extensions`                    | near-miss  | Every component has an applicable nullable-receiver extension.                                                                                                                         |
| `K12010` | `nullable-missing-component`                       | fires      | A later component requires a non-null receiver despite an applicable nullable extension for the first.                                                                                 |
| `K12010` | `after-null-check`                                 | near-miss  | Component Function On Nullable After Null Check.                                                                                                                                       |
| `K12010` | `component-function-on-non-null-value`             | near-miss  | Component Function On Non Null Value.                                                                                                                                                  |
| `K12010` | `param`                                            | fires      | Component Function On Nullable Param.                                                                                                                                                  |
| `K12010` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12010` | `triple`                                           | binary     | A nullable standard library Triple reaches component functions.                                                                                                                        |
| `K12010` | `unknown-receiver`                                 | unknown    | An unresolved input prevents the rule from establishing a violation.                                                                                                                   |
| `K12010` | `var`                                              | fires      | Component Function On Nullable Var.                                                                                                                                                    |
| `K12011` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12011` | `callable-reference-after-null-check`              | near-miss  | Callable Reference After Null Check.                                                                                                                                                   |
| `K12011` | `callable-reference-on-asserted-receiver`          | near-miss  | Callable Reference On Asserted Receiver.                                                                                                                                               |
| `K12011` | `on-nullable-param`                                | binary     | A callable reference to the standard library String property uses a nullable receiver.                                                                                                 |
| `K12011` | `on-nullable-var`                                  | fires      | Unsafe Callable Reference On Nullable Var.                                                                                                                                             |
| `K12011` | `recovery`                                         | recovery   | A later independent initializer is checked after the reported error.                                                                                                                   |
| `K12011` | `to-method-on-nullable-param`                      | fires      | Unsafe Callable Reference To Method On Nullable Param.                                                                                                                                 |
| `K12011` | `unknown-receiver`                                 | unknown    | An unresolved input prevents the rule from establishing a violation.                                                                                                                   |
| `K12012` | -                                                  | binary     | The check counts nullable syntax wrappers.                                                                                                                                             |
| `K12012` | -                                                  | gate       | The rule has no language-level gate in the supported Kotlin versions.                                                                                                                  |
| `K12012` | -                                                  | unknown    | The rule counts nested nullable syntax wrappers without reading types.                                                                                                                 |
| `K12012` | `nowarn`                                           | configured | The compiler warning is disabled by the nowarn option.                                                                                                                                 |
| `K12012` | `recovery`                                         | recovery   | Other syntax and resolution diagnostics survive redundant nullable markers.                                                                                                            |
| `K12012` | `redundant-nullable-does-not-suppress-errors`      | recovery   | Redundant Nullable Does Not Suppress Errors.                                                                                                                                           |
| `K12012` | `redundant-nullable-double`                        | fires      | Redundant Nullable Double.                                                                                                                                                             |
| `K12012` | `redundant-nullable-extension-receiver`            | fires      | Redundant Nullable Extension Receiver.                                                                                                                                                 |
| `K12012` | `redundant-nullable-receiver-function-type`        | fires      | Redundant Nullable Receiver Function Type.                                                                                                                                             |
| `K12012` | `redundant-nullable-single`                        | near-miss  | A simple, parenthesized, function, or extension receiver type carries a single nullable marker.                                                                                        |
| `K12012` | `redundant-nullable-suspend-paren`                 | fires      | A parenthesized suspend function type has two consecutive nullable markers.                                                                                                            |
| `K12012` | `redundant-nullable-suspend-receiver`              | fires      | Redundant Nullable Suspend Receiver.                                                                                                                                                   |
| `K12012` | `redundant-nullable-triple`                        | fires      | Redundant Nullable Triple.                                                                                                                                                             |
| `K12012` | `suppressed`                                       | suppressed | The compiler warning is suppressed by its diagnostic name.                                                                                                                             |
| `K12013` | `android-recently-warn`                            | fires      | Android `@RecentlyNonNull` defaults to `warn` mode                                                                                                                                     |
| `K12013` | `bytecode-warn`                                    | binary     | Binary: compiled `.class` stubs carrying `@ParametersAreNonnullByDefault` and `@NullMarked` report `K12013` in `warn` mode                                                             |
| `K12013` | `custom-type-qualifier-default-warn`               | fires      | Custom `@TypeQualifierDefault` defaults to `warn` while `@UnderMigration` honors `-Xjsr305=under-migration:ignore`                                                                     |
| `K12013` | `extension-receiver-compiler-suppression`          | suppressed | The compiler receiver-warning name silences a nested-only mismatch on a nullable extension receiver, and the compiler type-mismatch name silences its own occurrences.                 |
| `K12013` | `extension-receiver-compiler-name-distinction`     | fires      | Each compiler name leaves the other warning occurrences visible on sibling calls and properties.                                                                                       |
| `K12013` | `extension-explicit-receiver-elements`             | fires      | A written type argument of an extension constrains its receiver elements.                                                                                                              |
| `K12013` | `extension-nullable-receiver-elements`             | fires      | A nullable receiver and nullable receiver target disagree in their elements.                                                                                                           |
| `K12013` | `extension-property-elements`                      | fires      | The extension property receiver disagrees in its element type.                                                                                                                         |
| `K12013` | `extension-receiver-elements`                      | fires      | The extension receiver disagrees in its element type.                                                                                                                                  |
| `K12013` | `extension-receiver-elements-near-miss`            | near-miss  | The extension accepts the enhanced element type or the written type argument permits it.                                                                                               |
| `K12013` | `extension-safe-receiver-elements`                 | fires      | A safe extension call narrows outer nullability and still rejects mismatching elements.                                                                                                |
| `K12013` | `ignored-family-turns-defaults-off-gate`           | gate       | Gate: `-Xjsr305=ignore` turns the scope defaults of JSR-305 and JSpecify off                                                                                                           |
| `K12013` | `ignored-jspecify-turns-defaults-off-gate`         | gate       | Gate: `-Xjspecify-annotations=ignore` turns the scope defaults of JSpecify and JSR-305 off                                                                                             |
| `K12013` | `jakarta-lv20-default-warn`                        | gate       | Gate: Kotlin language version `2.0` defaults Jakarta `@Nonnull` to `warn` mode                                                                                                         |
| `K12013` | `java-scope-defaults`                              | fires      | A compiler before 2.0.20 takes the last default of one Java scope and does not read `@NullUnmarked`                                                                                    |
| `K12013` | `java-scope-defaults-warn`                         | fires      | A Java scope default in `warn` mode replaces the `strict` one of an outer scope                                                                                                        |
| `K12013` | `jspecify-ignore-gate`                             | gate       | Gate: `-Xjspecify-annotations=ignore` reports nothing on the same violating shapes                                                                                                     |
| `K12013` | `jspecify-lv20-default-warn`                       | gate       | Gate: Kotlin language version `2.0` defaults JSpecify to `warn` mode                                                                                                                   |
| `K12013` | `jspecify-null-marked-warn`                        | fires      | `-Xjspecify-annotations=warn` on `@NullMarked` parameters, generic `List<String>` arguments, and `@Nullable` return values                                                             |
| `K12013` | `jspecify-nullness-unspecified-near-miss`          | near-miss  | Near miss: `@NullnessUnspecified` stays flexible under `-Xjspecify-annotations=warn`                                                                                                   |
| `K12013` | `jspecify-strict-gate`                             | gate       | Gate: `-Xjspecify-annotations=strict` reports hard error `K12001` instead of `K12013`                                                                                                  |
| `K12013` | `jsr305-argument-warn`                             | fires      | Passing nullable values to `@ParametersAreNonnullByDefault` and `@TypeQualifierNickname @Nonnull` parameters under default JSR-305 `warn` mode                                         |
| `K12013` | `jsr305-boolean-operand-warn`                      | fires      | `@TypeQualifierNickname @Nonnull(when = MAYBE)` `Boolean` return used as logical AND and logical OR operands                                                                           |
| `K12013` | `jsr305-ignore-gate`                               | gate       | Gate: `-Xjsr305=ignore` reports nothing on the same violating argument/initializer/condition shapes                                                                                    |
| `K12013` | `jsr305-initializer-assign-return-warn`            | fires      | `@TypeQualifierNickname @Nonnull(when = MAYBE)` return flowing into non-null `val`, `var` reassignment, `if` condition, and non-null function return                                   |
| `K12013` | `jsr305-lambda-return-warn`                        | fires      | `@TypeQualifierNickname @Nonnull(when = MAYBE)` return flowing out of a Kotlin lambda expecting non-null `String`                                                                      |
| `K12013` | `jsr305-near-miss`                                 | near-miss  | Near miss: non-null arguments to JSR-305 default/nickname parameters and unannotated JVM `int` return stay clean                                                                       |
| `K12013` | `jsr305-strict-gate`                               | gate       | Gate: `-Xjsr305=strict` reports hard error `K12001` instead of `K12013`                                                                                                                |
| `K12013` | `jsr305-throw-warn`                                | fires      | `@TypeQualifierNickname @Nonnull(when = MAYBE)` throwable return used in a `throw` expression                                                                                          |
| `K12013` | `mixed-origin-attribution-warn`                    | fires      | Mixed-origin type with top-level Java `@MyNullable` and nested explicit `<String?>` attributes the top-level mismatch to `K12013` rather than `K12016`                                 |
| `K12013` | `mutability-extension-operator-warn`               | fires      | Compound assignment `+=` resolving to `MutableCollection.plusAssign` on an `@Unmodifiable` list in `warn` mode reports `K12013`                                                        |
| `K12013` | `mutability-lv25-default-strict`                   | gate       | Gate: at Kotlin 2.5 an `@Unmodifiable` list is no candidate for a `MutableList` parameter (`K11003`) instead of `K12013`                                                               |
| `K12013` | `mutability-type-mismatch-warn`                    | fires      | Passing an `@Unmodifiable List<String>` in `warn` mode to a `MutableList<String>` parameter reports `K12013`                                                                           |
| `K12013` | `nested-lambda-return`                             | fires      | A labeled return from a nested inline lambda leaves an outer literal whose result is non-null.                                                                                         |
| `K12013` | `nested-lambda-return-gate`                        | gate       | Compiler 2.1.21 omits the returned-value warning on a labeled return from a nested inline lambda.                                                                                      |
| `K12013` | `nested-lambda-return-near-miss`                   | near-miss  | The outer literal accepts a nullable result returned from a nested inline lambda.                                                                                                      |
| `K12013` | `nowarn-configured-off`                            | configured | Configured: `-nowarn` silences `K12013`                                                                                                                                                |
| `K12013` | `nullability-flag-package-warn`                    | gate       | Gate: `-Xnullability-annotations=@javax.annotation:warn` downgrades direct `@javax.annotation.Nonnull` to `warn` mode                                                                  |
| `K12013` | `nullability-flag-precedence-warn`                 | gate       | Gate: `-Xnullability-annotations=@jakarta.annotation:warn` lowers the 2.4 default strict mode to `warn`, while exact `@jakarta.annotation.Nullable:ignore` beats the package prefix    |
| `K12013` | `suppressed-by-kotlinc-name`                       | suppressed | `@Suppress("TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")` silences the annotated declaration while an unsuppressed sibling still warns                                                    |
| `K12013` | `unknown-type-silent`                              | unknown    | Unknown: passing an unresolved type to a `@ParametersAreNonnullByDefault` parameter reports no `K12013`                                                                                |
| `K12013` | `returned-value`                                   | fires      | A compiler before 2.2.0 reports an expression body and an initializer, and no `return` or lambda result                                                                                |
| `K12014` | `android-recently-warn`                            | fires      | Android `@RecentlyNullable` return dereference reports `K12014` by default                                                                                                             |
| `K12014` | `bytecode-warn`                                    | binary     | Binary: compiled `.class` stub with `@NullMarked` and `@Nullable` return reports `K12014` in `warn` mode                                                                               |
| `K12014` | `extension-explicit-receiver`                      | fires      | A written non-null type argument of a generic extension constrains its receiver.                                                                                                       |
| `K12014` | `extension-explicit-receiver-near-miss`            | near-miss  | A written nullable type argument of a generic extension accepts its receiver.                                                                                                          |
| `K12014` | `extension-non-null-receiver-elements`             | fires      | The enhancement introduces outer nullability and the extension requires a non-null receiver.                                                                                           |
| `K12014` | `jakarta-lv20-default-warn`                        | gate       | Gate: Kotlin language version `2.0` defaults Jakarta `@Nullable` receiver checks to `K12014`                                                                                           |
| `K12014` | `jspecify-ignore-gate`                             | gate       | Gate: `-Xjspecify-annotations=ignore` reports nothing on unsafe `.length` dereference                                                                                                  |
| `K12014` | `java-qualifiers-warn`                             | fires      | A `warn` annotation hides the `strict` default of `@NullMarked`, and an ignored one beside it changes nothing                                                                          |
| `K12014` | `jspecify-lv20-default-warn`                       | gate       | Gate: Kotlin language version `2.0` defaults JSpecify `@Nullable` receiver checks to `K12014`                                                                                          |
| `K12014` | `jspecify-nullable-receiver-warn`                  | fires      | `-Xjspecify-annotations=warn` on a `@Nullable` return receiver                                                                                                                         |
| `K12014` | `jspecify-strict-gate`                             | gate       | Gate: `-Xjspecify-annotations=strict` reports `K12004` instead of `K12014`                                                                                                             |
| `K12014` | `jsr305-boolean-not-receiver-warn`                 | fires      | Applying unary `!` (`Boolean.not()`) to a `@TypeQualifierNickname @Nonnull(when = MAYBE)` `Boolean` return reports `K12014`                                                            |
| `K12014` | `jsr305-ignore-gate`                               | gate       | Gate: `-Xjsr305=ignore` reports nothing on unsafe `.length` dereference                                                                                                                |
| `K12014` | `jsr305-member-tostring-warn`                      | fires      | Calling member `.toString()` selected on flexible `@MyNullable String` reports `K12014`                                                                                                |
| `K12014` | `jsr305-receiver-near-miss`                        | near-miss  | Near miss: safe call `?.`, `!!`, smart-cast after `!= null`, and a selected nullable-receiver extension (`fun String?.nullableExt()`) stay clean                                       |
| `K12014` | `jsr305-receiver-warn`                             | fires      | Calling `.length` on a `@TypeQualifierNickname @Nonnull(when = MAYBE)` method return and field under default `warn` mode                                                               |
| `K12014` | `jsr305-strict-gate`                               | gate       | Gate: `-Xjsr305=strict` reports `K12004` instead of `K12014`                                                                                                                           |
| `K12004` | `equality-with-platform-value`                     | fires      | From 2.5, equality with a platform-typed value proves no safe-call receiver non-null                                                                                                   |
| `K12004` | `equality-with-nullable-bound`                     | fires      | From 2.5, equality with a type parameter that can hold null proves no safe-call receiver non-null                                                                                      |
| `K12004` | `nullable-local-when-toString`                     | near-miss  | The nullable extension `toString` is callable on a nullable local in the remaining when branch.                                                                                        |
| `K12004` | `indexed-nullable-mapped-result`                   | fires      | A nullable result of a uniquely selected indexing operator requires a safe call inside a mapNotNull transform. The safe-call control stays accepted.                                   |
| `K12004` | `assigned-operand`                                 | fires      | A comparison whose right operand assigns the left one's place gives no smart cast.                                                                                                     |
| `K12004` | `assigned-subject`                                 | fires      | A condition of a `when` that assigns the subject ends its smart casts, there and in later conditions.                                                                                  |
| `K12004` | `elvis-boolean-near-miss`                          | fires      | A Boolean Elvis outcome equal to the literal fallback establishes no non-null receiver fact.                                                                                           |
| `K12004` | `elvis-null-fallback`                              | fires      | An Elvis whose fallback is null retains the nullable result type.                                                                                                                      |
| `K12004` | `safe-cast-result`                                 | fires      | A safe cast result remains nullable even when its operand is already narrowed to the cast target.                                                                                      |
| `K12004` | `loop-elvis-near-miss`                             | fires      | An Elvis fallback that asserts a different value leaves the left operand nullable.                                                                                                     |
| `K12004` | `loop-exit-null`                                   | fires      | A loop with a nullable write can reach its exit with the local still nullable.                                                                                                         |
| `K12004` | `asserted-other-property`                          | fires      | An assertion on a receiver and guard on one property do not narrow a different property.                                                                                               |
| `K12004` | `distinct-property-receivers`                      | fires      | Failure of a conjunction testing two instances does not prove either instance property non-null.                                                                                       |
| `K12004` | `unstable-when-result`                             | fires      | A when result remains nullable when one of its value branches rereads an unstable property.                                                                                            |
| `K12004` | `contract-shadowing`                               | fires      | A locally applicable `contract` callable shadows `kotlin.contracts.contract`, suppressing smart casts from the contract block, while non-applicable same-named declarations do not.    |
| `K12004` | `java-annotation-family`                           | fires      | `Nullable` of the same packages and Vert.x, and `PossiblyNull` of FindBugs, make a result nullable.                                                                                    |
| `K12014` | `jsr305-unrelated-extension-warn`                  | fires      | Calling `.substring(1)` on `@MyNullable String` still warns even when an unrelated 0-arg `fun String?.substring()` extension is in scope                                               |
| `K12014` | `mixed-origin-receiver-warn`                       | fires      | Dereferencing a `@MyNullable` generic return carrying nested explicit `<String?>` attributes the receiver warning to `K12014` rather than `K12016`                                     |
| `K12014` | `nowarn-configured-off`                            | configured | Configured: `-nowarn` silences `K12014`                                                                                                                                                |
| `K12014` | `nullability-flag-package-warn`                    | gate       | Gate: `-Xnullability-annotations=@javax.annotation:warn` downgrades direct `@javax.annotation.Nullable` receiver checks to `K12014`                                                    |
| `K12014` | `suppressed-by-kotlinc-name`                       | suppressed | `@Suppress("RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")` silences the annotated declaration while an unsuppressed sibling still warns                                    |
| `K12014` | `unknown-receiver-silent`                          | unknown    | Unknown: member access on an unresolved receiver reports no `K12014`                                                                                                                   |
| `K12014` | `unresolved-member-silent`                         | recovery   | Recovery: nonexistent member call on `@MyNullable` receiver reports only `K06004`, not `K12014`                                                                                        |
| `K12014` | `vertx-lv24-default-warn`                          | gate       | Gate: below Kotlin language version `2.5`, Vert.x `@Nullable` receiver checks default to `K12014`                                                                                      |
| `K12015` | `mutability-bytecode-warn`                         | binary     | Binary: compiled `.class` stub with `@Unmodifiable` reports `K12015` in `warn` mode                                                                                                    |
| `K12015` | `mutability-ignore-gate`                           | gate       | Gate: `-Xnullability-annotations=@org.jetbrains.annotations.Unmodifiable:ignore` allows `add` without `K12015`                                                                         |
| `K12015` | `mutability-lv25-default-strict`                   | gate       | Gate: at Kotlin 2.5 the default `strict` mode makes `add` and `put` unresolved (`K06004`) instead of `K12015`                                                                          |
| `K12015` | `mutability-member-warn`                           | fires      | Calling mutating members (`add`, `clear`, `put`) on `@Unmodifiable` / `@UnmodifiableView` collections in `warn` mode                                                                   |
| `K12015` | `mutability-nonnull-assert-warn`                   | fires      | Non-null assertion `api.list()!!.add("x")` preserves the `@Unmodifiable` enhancement and reports `K12015`                                                                              |
| `K12015` | `mutability-operator-warn`                         | fires      | Indexed assignment `[i] = v` (`MutableList.set`) on an `@Unmodifiable` list in `warn` mode                                                                                             |
| `K12015` | `mutability-readonly-near-miss`                    | near-miss  | Near miss: read-only members (`size`, `get`, `toString`) and read-only extensions (`asReversed`) stay clean                                                                            |
| `K12015` | `mutability-safe-call-warn`                        | fires      | Safe call `api.list()?.add("x")` still checks mutability and reports `K12015`                                                                                                          |
| `K12015` | `mutability-smart-cast-warn`                       | fires      | Nullability smart cast (`if (xs != null) xs.add("x")`) preserves `@Unmodifiable` and reports `K12015`                                                                                  |
| `K12015` | `mutability-strict-gate`                           | gate       | Gate: `-Xnullability-annotations=@org.jetbrains.annotations.Unmodifiable:strict` makes `add` unresolved (`K06004`) instead of `K12015`                                                 |
| `K12015` | `nowarn-configured-off`                            | configured | Configured: `-nowarn` silences `K12015`                                                                                                                                                |
| `K12015` | `suppressed-by-kotlinc-name`                       | suppressed | `@Suppress("RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")` silences the annotated declaration while an unsuppressed sibling still warns                                     |
| `K12015` | `unknown-receiver-silent`                          | unknown    | Unknown: calling `add` on an unresolved receiver reports no `K12015`                                                                                                                   |
| `K12015` | `unresolved-member-silent`                         | recovery   | Recovery: nonexistent member call on `@Unmodifiable` receiver reports only `K06004`, not `K12015`                                                                                      |
| `K12016` | `extension-explicit-origin`                        | fires      | An explicitly nullable Java method type argument causes a mismatch on a selected non-null extension function or property.                                                              |
| `K12016` | `extension-explicit-origin-lv23-gate`              | gate       | Kotlin 2.3 defaults the explicit nullable Java type-argument feature off, so extension receiver mismatches warn.                                                                       |
| `K12016` | `extension-explicit-origin-near-miss`              | near-miss  | Safe access and a nullable extension receiver accept the explicit-origin enhancement.                                                                                                  |
| `K12016` | `extension-explicit-origin-strict-gate`            | gate       | Kotlin 2.4 and later keep the explicit argument nullable and report `K12004` at non-null extensions.                                                                                   |
| `K12016` | `explicit-nonnull-type-arg-near-miss`              | near-miss  | Explicit `<String>` into `String` and `<String?>` into `String?` emit no `K12016`                                                                                                      |
| `K12016` | `explicit-nullable-type-arg-bytecode-warn`         | binary     | Binary: compiled `.class` generic method with explicit `<String?>` reports `K12016` when the feature is off                                                                            |
| `K12016` | `explicit-nullable-type-arg-callback-warn`         | fires      | Unsafe access on a Java callback parameter instantiated with explicit `<String?>` when the flexibility feature is off                                                                  |
| `K12016` | `explicit-nullable-type-arg-lv23-gate`             | gate       | Gate: Kotlin language version `2.3` defaults `DontMakeExplicitNullableJavaTypeArgumentsFlexible` off and reports `K12016`                                                              |
| `K12016` | `explicit-nullable-type-arg-receiver-warn`         | fires      | Dereferencing `.length` on a Java generic call with explicit `<String?>` when `DontMakeExplicitNullableJavaTypeArgumentsFlexible` is off                                               |
| `K12016` | `explicit-nullable-type-arg-return-warn`           | fires      | Explicit nullable type argument `<String?>` on a Java generic call flowing into non-null `String` when `DontMakeExplicitNullableJavaTypeArgumentsFlexible` is off                      |
| `K12016` | `explicit-nullable-type-arg-strict-gate`           | gate       | Gate: Kotlin 2.4 and later (including the default) keeps `<String?>` non-flexible and reports `K12001` instead of `K12016`                                                             |
| `K12016` | `nowarn-configured-off`                            | configured | Configured: `-nowarn` silences `K12016`                                                                                                                                                |
| `K12016` | `suppressed-by-kotlinc-name`                       | suppressed | `@Suppress("NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA")` silences the annotated declaration while an unsuppressed sibling still warns                             |
| `K12016` | `unknown-type-silent`                              | unknown    | Unknown: explicit `<MissingType?>` reports no `K12016`                                                                                                                                 |
| `K12017` | `nowarn-configured-off`                            | configured | Configured: `-nowarn` silences `K12017`                                                                                                                                                |
| `K12017` | `sam-constructor-jdk-bytecode-warn`                | binary     | Binary: returning a nullable value from JDK `java.util.function.Supplier<String>` lambda when the feature is off                                                                       |
| `K12017` | `sam-constructor-labeled-return-warn`              | fires      | Labeled `return@Supplier maybe()` inside a JDK SAM constructor lambda reports `K12017` when the feature is off                                                                         |
| `K12017` | `sam-constructor-lv20-gate`                        | gate       | Gate: Kotlin language version `2.0` defaults `ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces` off and reports `K12017`                             |
| `K12017` | `sam-constructor-near-miss`                        | near-miss  | Near miss: nullable `Supplier<String?>`, non-null returns, non-JDK Java SAM interfaces, and `Callable<String>` stay clean                                                              |
| `K12017` | `sam-constructor-nullable-return-warn`             | fires      | Returning a nullable value from JDK `java.util.function.Function<Int, String>` lambda when `ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces` is off |
| `K12017` | `sam-constructor-strict-gate`                      | gate       | Gate: Kotlin 2.4 and later (including the default) reports `K12001` instead of `K12017`                                                                                                |
| `K12017` | `sam-constructor-when-return-warn`                 | fires      | `when` branch returning `maybe()` inside a JDK SAM constructor lambda reports `K12017` when the feature is off                                                                         |
| `K12017` | `suppressed-by-kotlinc-name`                       | suppressed | `@Suppress("TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES")` silences the annotated declaration while an unsuppressed sibling still warns                                                     |
| `K12017` | `unknown-type-silent`                              | unknown    | Unknown: unresolved SAM type argument reports no `K12017`                                                                                                                              |

## Failure paths

- `K12013`–`K12017`: inference continues using the unenhanced flexible
  Java type so call resolution, overload selection, and downstream
  expressions behave identically to `kotlinc` in warning mode.
  Unresolved types (`Type::has_error`) skip all warning checks without
  cascading.

- `K12004`, `K12005`, `K12006`, `K12008`, `K12009`, `K12010`, and
  `K12011`: recovery resolves against the non-null receiver or operand
  type `T` so downstream typing continues (`K12006` resolves `invoke` on
  the non-null function type; `K12009` types the loop variable from the
  element type; `K12010` types each destructured binding from
  `componentN` on the non-null receiver; `K12011` binds the callable
  reference on the non-null receiver).
- `K12001` and `K12002`: the binding or return position adopts the
  expected non-null type.
- `K12003`: the safe-call walk still types the inner call and receiver,
  wrapping non-primitive, non-error results in `Nullability::Nullable`
  (bridging `Unit` to `kotlin.Unit?`).
- `K12012`: resolution, type, and flow diagnostics in the same Kotlin
  file still report, as beside any syntax finding (`SPC-0200`). Each
  extra `?` remains nested in the CST as `KT_NULLABLE_TYPE`, and
  semantic resolution treats the type as nullable. The CST preserves
  each `?` as a separate wrapper. Collectors and HIR lowering unwrap
  every nested `KT_NULLABLE_TYPE` node.
