---
id: SPC-1630
artifact: spec
status: live
revised: 2026-12-28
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
  descriptors in `crates/vlie-common/src/diagnostics/kind.rs` map to
  `Counterpart::Kotlinc`. Gold fixtures live under
  `tests/diagnostics/kotlin/12-nullability/` and
  `tests/pipeline/kotlin/05-types/`.
- **Emitting crates:** `vlie-infer` (`K12001`–`K12006`,
  `K12008`–`K12011` across `walk/flow.rs`, `walk/entry.rs`, and
  `walk/expr.rs`; `K12013`–`K12017` in `java_nullability/` invoked from
  `walk/call.rs`, `walk/flow.rs`, `walk/expr.rs`, `walk/entry.rs`,
  `walk/assign_operator.rs`, and `walk/operator_call.rs`) and
  `vlie-parser` (`K12012` in `parser/kotlin/types/01_public_api.rs`;
  `analysis/kotlin/syntax_shape.rs` only mentions `K12003` in a comment
  where `K01064` defers `super?.member` to `vlie-infer`).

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
  during the `vlie-infer` type-inference walk; `K12012` emits in the
  `vlie-parser` Kotlin type parser.
- Unsafe-receiver checks read the effective type after the forward walk
  applies the facts in `SPC-0560`. `K12004`, `K12005`, and
  `K12008`–`K12011` gate on `receiver_is_local`
  (`refinements::resolve_local` in `crates/vlie-infer/src/walk/flow.rs`)
  to satisfy `REQ-9207` soundness gating. `K12004` also checks the
  result of a completed generic call with known type arguments. Other
  non-local receivers remain outside this subset. Member property
  smart-cast stability (`K17001`–`K17004`, `K17007`) is checked
  independently in `SPC-1680`. Member extension-property dispatch
  receivers carry their effective inferred types, so `K12004` also
  checks the selected implicit dispatch receiver when it is nullable.
- `K12013`–`K12017` are configurable compiler warnings (`REQ-8911`,
  `REQ-9721`) silenced by `-nowarn`, `[lint.rules]` configuration
  (`SPC-0250`), or `@Suppress` with each code's kotlinc name
  (`SPC-0240`). When a Java type carries a warning-mode enhancement
  (`SPC-0500`, `SPC-0530`), `K46001` (`KPlatformTypeCoercion`) defers to
  the theme-12 Java-annotation warning at that site.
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

| Code     | Name                                                      | Severity                | Counterpart                                                                 | Stage                                                  | Fixtures |
| -------- | --------------------------------------------------------- | ----------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------ | -------- |
| `K12001` | `KNullabilityMismatch`                                    | Error                   | `kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH"]`                     | `vlie-infer` (`walk/flow.rs`)                          | 2        |
| `K12002` | `KNullForNonNullType`                                     | Error                   | `kotlinc["NULL_FOR_NONNULL_TYPE"]`                                          | `vlie-infer` (`walk/flow.rs`, `walk/entry.rs`)         | 5        |
| `K12003` | `KUnexpectedSafeCall`                                     | Error                   | `kotlinc["UNEXPECTED_SAFE_CALL"]`                                           | `vlie-infer` (`walk/expr.rs`)                          | 2        |
| `K12004` | `KUnsafeCall`                                             | Error                   | `kotlinc["UNSAFE_CALL"]`                                                    | `vlie-infer` (`walk/flow.rs`)                          | 13       |
| `K12005` | `KUnsafeOperatorCall`                                     | Error                   | `kotlinc["UNSAFE_OPERATOR_CALL"]`                                           | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12006` | `KUnsafeImplicitInvokeCall`                               | Error                   | `kotlinc["UNSAFE_IMPLICIT_INVOKE_CALL"]`                                    | `vlie-infer` (`walk/flow.rs`)                          | 1        |
| `K12008` | `KUnsafeInfixCall`                                        | Error                   | `kotlinc["UNSAFE_INFIX_CALL"]`                                              | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12009` | `KIteratorOnNullable`                                     | Error                   | `kotlinc["ITERATOR_ON_NULLABLE"]`                                           | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12010` | `KComponentFunctionOnNullable`                            | Error                   | `kotlinc["COMPONENT_FUNCTION_ON_NULLABLE"]`                                 | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12011` | `KUnsafeCallableReference`                                | Error                   | `kotlinc["UNSAFE_CALLABLE_REFERENCE"]`                                      | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12012` | `KNullableTypeMultiple`                                   | Warning (`Unnecessary`) | `kotlinc["REDUNDANT_NULLABLE"]`                                             | `vlie-parser` (`parser/kotlin/types/01_public_api.rs`) | 8        |
| `K12013` | `KTypeMismatchBasedOnJavaAnnotations`                     | Warning                 | `kotlinc["TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`                        | `vlie-infer` (`java_nullability/checks.rs`)            | 12       |
| `K12014` | `KReceiverNullabilityMismatchBasedOnJavaAnnotations`      | Warning                 | `kotlinc["RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`        | `vlie-infer` (`java_nullability/checks.rs`)            | 12       |
| `K12015` | `KReceiverMutabilityMismatchBasedOnJavaAnnotations`       | Warning                 | `kotlinc["RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`         | `vlie-infer` (`java_nullability/checks.rs`)            | 6        |
| `K12016` | `KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava` | Warning                 | `kotlinc["NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA"]` | `vlie-infer` (`java_nullability/checks.rs`)            | 7        |
| `K12017` | `KTypeMismatchWhenFlexibilityChanges`                     | Warning                 | `kotlinc["TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES"]`                         | `vlie-infer` (`java_nullability/sam.rs`)               | 5        |

### K12001 NullabilityMismatch

- **Trigger:** In `let_binding_type`, `is_assignable(actual, expected)`
  fails solely on a `Nullable` to `NotNull` step, the initializer is a
  call, the actual type is `Nullable` (not `Unknown`), and neither side
  is a generic whose type arguments builtin declarations cannot compare.
  (REQ-6151)
- **Message:**
  `"Null cannot be a value of the non-null type '{1}'. Declare the type as nullable ('{1}?'), or handle null with '?:' or '!!'."`
- **Compiler reference:**
  `kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH"]`
  (`isMismatchDueToNullability = true`).

### K12002 NullForNonNullType

- **Trigger:** At a `val`/local initializer (`let_binding_type`), an
  explicit `return null`, or a `= null` expression body, the declared
  type resolves to `NotNull` and the expression is a `null` literal,
  checked independently of `is_assignable` because `Nothing?` is bottom.
  A declared type that doesn't resolve is skipped, as its unresolved
  reference is reported already. Return positions read the enclosing
  function's declared return type from the item tree and skip lambda
  bodies. (REQ-6152)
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
  is nullable. After a loop, the receiver's type includes smart casts
  common to its reachable exits (`SPC-0560`). Safe calls and synthetic
  calls are excluded. A local initialized from a Java call uses the
  return type classified in the Java declaration view, including
  resolved type-parameter bounds (SPC-0500). A member extension-property
  read or call also reports an implicit nullable dispatch receiver when
  no safe declaration applies. A safe outer dispatch receiver takes
  precedence. An in-scope extension that takes the nullable receiver
  suppresses the report only when the access can select it: an extension
  property for a read, an extension function or a property whose value
  can be called for a call, and an extension function alone for an
  operator (`K12005`) or an infix call (`K12008`). (REQ-6154, REQ-9717)
- **Message:**
  `"Only safe (?.) or non-null asserted (!!) calls are allowed on a receiver of nullable type '{0}'. Use '?.', assert non-null with '!!', or guard with a null check."`
- **Compiler reference:** `kotlinc["UNSAFE_CALL"]`.

### K12005 UnsafeOperatorCall

- **Trigger:** An arithmetic (`+`, `-`, `*`, `/`, `%`) or comparison
  (`<`, `>`, `<=`, `>=`) `BinaryOp`, or an `Index` expression, whose
  local-binding left operand or base has flow-narrowed
  `Nullability::Nullable`. An operator extension in scope whose receiver
  type accepts the nullable value, such as the standard library's
  `String?.plus(Any?)`, makes the operator safe. Equality (`==`, `!=`)
  is excluded as null-safe `equals`, and bitwise/`in` infix forms route
  through `K12008`. (REQ-6155)
- **Message:**
  `"Operator call on a receiver of nullable type '{0}'. Guard with a null check, or assert non-null with '!!'."`
- **Compiler reference:** `kotlinc["UNSAFE_OPERATOR_CALL"]`.

### K12006 UnsafeImplicitInvokeCall

- **Trigger:** A receiverless `Call` whose callee resolves to
  `ResolvedName::Local`, or is the implicit `it` of a lambda, with a
  flow-narrowed `Nullable` function type. (REQ-6156)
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
  flow-narrowed `Nullability::Nullable`; `K12004` skips source-less
  synthesized calls. (REQ-6159)
- **Message:**
  `"Cannot iterate over a nullable value of type '{0}'. Use '?.let { for (x in it) ... }', or guard with a null check."`
- **Compiler reference:** `kotlinc["ITERATOR_ON_NULLABLE"]`.

### K12010 ComponentFunctionOnNullable

- **Trigger:** The first synthesized `component1` call of a
  destructuring declaration has a local-binding receiver with
  flow-narrowed `Nullability::Nullable`; reported once on `component1`.
  Loop destructuring (`for ((a, b) in pairs)`) reports under `K12009` on
  the iterable instead. (REQ-6160)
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
  `suspend (...)` parenthesized type, and to an extension function or
  property receiver (`fun T??.f()`, `val T??.p`). A fused `?.` reports
  over its `?` alone. `vlie_parser::queries::syntax_diagnostics`
  (`crates/vlie-parser/src/queries.rs`) applies the file's diagnostic
  configuration and suppression gating to `K12012` (`SPC-0250`,
  `SPC-0266`). Emitting a warning rather than a parse error matches
  `kotlinc["REDUNDANT_NULLABLE"]` so valid or generated Kotlin carrying
  `T??` is not rejected; promote `K12012` to an error only if `kotlinc`
  turns `REDUNDANT_NULLABLE` into a hard error. (REQ-6191)
- **Message:** `"type cannot be nullable more than once"`
- **Compiler reference:** `kotlinc["REDUNDANT_NULLABLE"]`.

### K12013 TypeMismatchBasedOnJavaAnnotations

- **Trigger:** At a Kotlin call argument, extension receiver whose
  selected extension requires a mutable collection (such as
  `MutableCollection.plusAssign` on `+=`) when no read-only overload
  applies, initializer, assignment, return, lambda return, `throw`, or
  boolean condition (`if`, `&&`, `||`) where the unenhanced flexible
  Java types are assignable, applying
  `WarningEnhancementOrigin::JavaAnnotation` warning enhancements makes
  the actual type not assignable to the expected type (`REQ-8911`,
  `REQ-9721`).
- **Message:**
  `"Java type mismatch: inferred type is '{0}', but '{1}' was expected."`
- **Quick fix:** None. Repair depends on caller intent (handling `null`
  with `?:` or `!!`, widening the expected type to nullable, copying a
  read-only collection, or configuring the Java annotation mode).
- **Compiler reference:**
  `kotlinc["TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`.

### K12014 ReceiverNullabilityMismatchBasedOnJavaAnnotations

- **Trigger:** After a Kotlin member call, property access, or operator
  call (including unary `!` calling `Boolean.not()`) without `?.`
  resolves to a concrete declaration, its receiver's unenhanced Java
  type is not `Nullable` while its warning-mode Java annotation
  enhancement (`WarningEnhancementOrigin::JavaAnnotation`) is
  `Nullable`, and the selected target is not a nullable-receiver
  extension (`REQ-8911`, `REQ-9721`). A member selected on the flexible
  base type (such as `String.toString()`) requires a non-null dispatch
  receiver and reports `K12014`; unresolved calls and property accesses
  stay silent.
- **Message:**
  `"Only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type '{0}'."`
- **Quick fix:** None. Choosing between `?.`, `!!`, and an explicit null
  guard depends on the caller's null-handling behavior.
- **Compiler reference:**
  `kotlinc["RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`.

### K12015 ReceiverMutabilityMismatchBasedOnJavaAnnotations

- **Trigger:** After a Kotlin dispatch member call (`.` or `?.`) or
  indexed assignment (`set`) resolves to a concrete declaration on a
  mutable collection type, its receiver's warning-mode Java mutability
  annotation enhancement (`@Unmodifiable` or `@UnmodifiableView`,
  default `warn` mode, preserved across `!!`, `?.`, and nullability
  smart casts) is a read-only Kotlin collection interface (`List`,
  `Set`, `Map`, `Collection`, `Iterable`, `Iterator`, `ListIterator`)
  that does not offer the selected signature (`REQ-8911`, `REQ-9721`).
  Extension-receiver mutability mismatches (such as `+=` resolving to
  `MutableCollection.plusAssign`) report `K12013` instead; unresolved
  calls stay silent.
- **Message:**
  `"Java type mismatch: inferred receiver type is '{0}', but a member from '{1}' is called on it."`
- **Quick fix:** None. Repair requires deciding whether to copy into a
  mutable collection or remove the mutating call.
- **Compiler reference:**
  `kotlinc["RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS"]`.

### K12016 NullabilityMismatchBasedOnExplicitTypeArgumentsForJava

- **Trigger:** When `DontMakeExplicitNullableJavaTypeArgumentsFlexible`
  is disabled (Kotlin language version `< 2.4` or
  `-XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible`), an
  explicit nullable type argument on a Java generic call is kept
  flexible with an `ExplicitTypeArgument` warning enhancement, including
  when substituting a callback parameter before lambda attribution; any
  downstream value-position mismatch that does not already fail under
  `JavaAnnotation` enhancements alone, or any resolved unsafe
  member/property access whose top-level enhancement has origin
  `ExplicitTypeArgument`, emits `K12016` (`REQ-8911`, `REQ-9721`).
- **Message:**
  `"Java type mismatch because of nullable type argument '{0}', as not-null '{1}' was expected."`
- **Quick fix:** None. Repair depends on whether the explicit type
  argument should be non-null or the consuming position should accept
  `null`.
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
  instantiated SAM return type is non-null (`REQ-8911`, `REQ-9721`).
  When the feature is enabled, the same return reports `K12001`.
- **Message:**
  `"Argument type mismatch: actual type is '{0}', but '{1}' was expected."`
- **Quick fix:** None. Repair depends on whether the SAM type argument
  should be nullable or the lambda should return a non-null fallback.
- **Compiler reference:**
  `kotlinc["TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES"]`.

### Conditions

Each currently listed condition for `K12004` and `K12013`–`K12017`,
paired with its fixture (`REQ-9433`).

| Code     | Condition                                  | What the fixture shows                                                                                                                                                                 |
| -------- | ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K12004` | `after-chain`                              | A safe-call chain's receiver is nullable again after the chain ends                                                                                                                    |
| `K12004` | `after-loop-exit`                          | A while loop guarded by a non-null check and another condition can exit with a null receiver                                                                                           |
| `K12004` | `after-reassignment`                       | A nullable reassignment inside a guarded while loop makes the next member access unsafe                                                                                                |
| `K12004` | `after-safe-call`                          | the path that skips a safe-call selector keeps the receiver nullable                                                                                                                   |
| `K12004` | `after-try`                                | An assertion in a try body does not establish non-nullness after a completing catch                                                                                                    |
| `K12004` | `after-when`                               | An assertion in one when arm does not establish non-nullness after the join                                                                                                            |
| `K12004` | `also-check-not-null`                      | A checkNotNull inside also does not establish non-nullness outside the callback                                                                                                        |
| `K12004` | `apply-require-not-null`                   | A requireNotNull inside apply does not establish non-nullness outside the callback                                                                                                     |
| `K12004` | `arm-write`                                | A nullable write in one when arm clears the narrowing at the join                                                                                                                      |
| `K12004` | `before-the-write`                         | An explicitly nullable local is read before a non-null assignment                                                                                                                      |
| `K12004` | `break-before-assertion`                   | A break path before an assertion leaves the receiver nullable after the loop                                                                                                           |
| `K12004` | `break-in-when-condition`                  | A break inside a when condition can complete an otherwise endless loop                                                                                                                 |
| `K12004` | `callee-read-before-arguments`             | a callee is read before the arguments of its call narrow it                                                                                                                            |
| `K12004` | `catch`                                    | An assertion that can throw does not narrow the receiver in the catch                                                                                                                  |
| `K12004` | `catch-continues`                          | A caught throw lets the null branch complete normally                                                                                                                                  |
| `K12004` | `catch-write`                              | A nullable write in one catch clears the narrowing after the try expression                                                                                                            |
| `K12004` | `caught-write`                             | A catch that completes after a nullable assignment can leave the receiver nullable                                                                                                     |
| `K12004` | `chain-fallback`                           | The Elvis fallback of a safe-call chain cannot assume its receiver is non-null                                                                                                         |
| `K12004` | `common-non-null-join`                     | near miss: branches that each leave a non-null value join to one                                                                                                                       |
| `K12004` | `completed-generic-call`                   | A completed generic invocation whose inferred result is nullable cannot be a receiver of an unsafe access                                                                              |
| `K12004` | `conditional-contract`                     | A checkNotNull evaluated only in an Elvis fallback does not narrow after it                                                                                                            |
| `K12004` | `conditional-loop`                         | A conditional loop in a null branch may complete without entering its body                                                                                                             |
| `K12004` | `conditional-write`                        | A nullable assignment on one branch clears the narrowing after the join                                                                                                                |
| `K12004` | `continue-before-assertion`                | A continue before an assertion leaves a nullable path through the loop condition                                                                                                       |
| `K12004` | `contract-on-property`                     | near miss: a contract narrows a stable property                                                                                                                                        |
| `K12004` | `dead-join`                                | An unreachable join does not establish a new non-null narrowing                                                                                                                        |
| `K12004` | `declared-nullable`                        | A branch-local null check does not change the declared nullable type after the branch                                                                                                  |
| `K12004` | `different-targets`                        | A disjunction of type checks on different receivers does not prove either receiver non-null                                                                                            |
| `K12004` | `disjunction-guard`                        | A while guard that disjoins a non-null check with another condition can enter the body with a null receiver                                                                            |
| `K12004` | `do-while-reachable-exits`                 | near miss: each reachable exit of a `do`-`while` carries the narrowing                                                                                                                 |
| `K12004` | `else-stays-nullable`                      | The else branch of a positive type test still permits null                                                                                                                             |
| `K12004` | `elvis`                                    | An assertion evaluated only in an Elvis fallback does not narrow after it                                                                                                              |
| `K12004` | `elvis-completes`                          | A safe-call result with a completing Elvis fallback does not prove its receiver non-null                                                                                               |
| `K12004` | `elvis-exit-operand`                       | near miss: an elvis whose fallback never completes proves its operand non-null                                                                                                         |
| `K12004` | `elvis-fallback-completes`                 | an elvis whose fallback completes proves nothing about its operand                                                                                                                     |
| `K12004` | `empty-loop`                               | A loop that can execute zero times cannot establish a non-null narrowing on exit                                                                                                       |
| `K12004` | `empty-when-completes`                     | An empty when in a null branch completes normally                                                                                                                                      |
| `K12004` | `exceptional-write`                        | A catch may observe a nullable write made before a throwing assertion                                                                                                                  |
| `K12004` | `exit-guard-write`                         | A nullable assignment in an exit guard can reach the continuation                                                                                                                      |
| `K12004` | `exit-stays-nullable`                      | A continuation after returning on a positive type test still permits null                                                                                                              |
| `K12004` | `explicit-break`                           | A conditional break can exit an otherwise endless null-branch loop                                                                                                                     |
| `K12004` | `finally-sees-catch-write`                 | A finally body observes a nullable write even on a returning catch path                                                                                                                |
| `K12004` | `finally-sees-early-exit`                  | A finally body can observe the null receiver on an early-return path                                                                                                                   |
| `K12004` | `finally-write`                            | A nullable write in finally clears the narrowing on affected paths                                                                                                                     |
| `K12004` | `guard-on-stable-property`                 | near miss: a null guard on a stable property narrows it                                                                                                                                |
| `K12004` | `guard-write`                              | A nullable write in a compound guard clears its earlier narrowing                                                                                                                      |
| `K12004` | `guarded-assignment-in-loop`               | a guarded assignment of a nullable value in a loop stays nullable                                                                                                                      |
| `K12004` | `inline-loop-exit-after-assertion`         | near miss: a loop exit in an inline lambda after an assertion keeps the narrowing                                                                                                      |
| `K12004` | `lambda`                                   | An assertion in an ordinary lambda does not establish non-nullness in the caller                                                                                                       |
| `K12004` | `let-assertion`                            | An assertion in let does not establish non-nullness outside the callback                                                                                                               |
| `K12004` | `loop-compound-condition`                  | near miss: a compound loop condition narrows its body                                                                                                                                  |
| `K12004` | `loop-when-condition-write`                | A nullable write in a when condition on a back edge clears the loop-body narrowing                                                                                                     |
| `K12004` | `loop-write`                               | A nullable back-edge assignment prevents a non-null narrowing at loop exit                                                                                                             |
| `K12004` | `nested-let-exit`                          | A return to an outer inline lambda does not establish non-nullness after the inner let                                                                                                 |
| `K12004` | `nested-null`                              | A nested null branch that completes leaves a nullable continuation                                                                                                                     |
| `K12004` | `nested-return-to-outer-run`               | Returning from an inner lambda to an outer run does not narrow the caller                                                                                                              |
| `K12004` | `null`                                     | A local assigned null is an unsafe receiver                                                                                                                                            |
| `K12004` | `null-check-after-loop`                    | near miss: a null check after a loop narrows the receiver                                                                                                                              |
| `K12004` | `null-entry`                               | A null entry of a when on a safe-call result does not prove the receiver non-null                                                                                                      |
| `K12004` | `null-or-value-entry`                      | A when entry matching either a value or null does not prove the receiver non-null                                                                                                      |
| `K12004` | `null-result`                              | A null safe-call result does not prove the receiver non-null                                                                                                                           |
| `K12004` | `nullable-alternative`                     | A disjunction containing a nullable type test can succeed for a null receiver                                                                                                          |
| `K12004` | `nullable-comparison`                      | Equality with a nullable operand does not prove a safe-call receiver non-null                                                                                                          |
| `K12004` | `nullable-disjunction`                     | A while disjunction of a type test and an unrelated condition can enter the body with a null receiver                                                                                  |
| `K12004` | `nullable-join`                            | a join with a value of a nullable type parameter stays nullable                                                                                                                        |
| `K12004` | `nullable-receiver`                        | A property assignment through a nullable receiver without a safe call is unsafe                                                                                                        |
| `K12004` | `nullable-tail`                            | A conditional expression with a completing null branch leaves its receiver nullable                                                                                                    |
| `K12004` | `nullable-type-test`                       | A test for a nullable type on a safe-call result does not prove the receiver non-null                                                                                                  |
| `K12004` | `nullable-value`                           | A nullable assignment replaces a local's previous non-null narrowing                                                                                                                   |
| `K12004` | `outer-break`                              | A labeled break to the outer loop can complete the null branch                                                                                                                         |
| `K12004` | `reassigned-local`                         | Reassigning null to a narrowed local makes subsequent member access unsafe                                                                                                             |
| `K12004` | `reassigned-number`                        | Reassigning null to a narrowed numeric local makes a direct inc call unsafe                                                                                                            |
| `K12004` | `repeat-unknown-kind`                      | An assertion in a repeat callback does not establish non-nullness afterward                                                                                                            |
| `K12004` | `run-anon-fun-local-return`                | A local return in an anonymous function passed to run leaves the caller's receiver nullable                                                                                            |
| `K12004` | `run-assertion`                            | An assertion in run does not establish non-nullness outside the callback                                                                                                               |
| `K12004` | `run-assertion-before-return`              | An assertion before a labeled return in run does not narrow the caller                                                                                                                 |
| `K12004` | `run-explicit-label-local-return`          | A return to an explicitly labeled run lambda leaves the caller's receiver nullable                                                                                                     |
| `K12004` | `run-labeled-local-return`                 | A return to run leaves the caller's receiver nullable                                                                                                                                  |
| `K12004` | `run-labeled-return-branch-completes`      | A labeled return lets a run in the null branch complete                                                                                                                                |
| `K12004` | `run-non-local-return`                     | A non-local return in run does not establish a non-null narrowing in the caller                                                                                                        |
| `K12004` | `safe-call`                                | An assertion in a conditionally evaluated safe-call argument does not narrow afterward                                                                                                 |
| `K12004` | `safe-call-chain-link`                     | near miss: each link of a safe-call chain sees the earlier receivers non-null                                                                                                          |
| `K12004` | `safe-call-equality-non-literal`           | near miss: equality with a non-null value narrows a safe-call receiver                                                                                                                 |
| `K12004` | `safe-call-result`                         | near miss: a non-null safe-call result proves its receiver non-null                                                                                                                    |
| `K12004` | `safe-call-selector`                       | near miss: a safe-call selector sees its receiver non-null                                                                                                                             |
| `K12004` | `safe-cast-completes`                      | A safe cast of a safe-call result with a completing Elvis fallback proves no non-null receiver                                                                                         |
| `K12004` | `safe-let`                                 | An assertion in a safely invoked let does not narrow afterward                                                                                                                         |
| `K12004` | `shadowed-contract-name`                   | a source function named like a standard-library check narrows nothing                                                                                                                  |
| `K12004` | `short-circuit`                            | An assertion on the conditional right operand of a short-circuit expression does not narrow afterward                                                                                  |
| `K12004` | `sibling`                                  | A sibling when arm cannot use an assertion from another arm                                                                                                                            |
| `K12004` | `smart-cast-flow`                          | a smart cast ends where the declared nullable type returns                                                                                                                             |
| `K12004` | `stdlib-contract`                          | near miss: a standard-library contract narrows the receiver                                                                                                                            |
| `K12004` | `unequal-result`                           | Inequality with a non-null operand does not prove a safe-call receiver non-null                                                                                                        |
| `K12004` | `unguarded-receiver`                       | A nullable parameter accessed without a guard remains an unsafe receiver                                                                                                               |
| `K12004` | `unsafe-call`                              | Member access through a nullable type alias or instantiated generic type alias is unsafe                                                                                               |
| `K12004` | `unstable-comparison-value`                | Equality with an unstable nullable property does not prove a safe-call receiver non-null                                                                                               |
| `K12004` | `unstable-entry-value`                     | A when entry matching an unstable nullable property does not prove a safe-call receiver non-null                                                                                       |
| `K12004` | `untested-value`                           | A safe-call chain cannot narrow another nullable value that it never tested                                                                                                            |
| `K12004` | `when-branch`                              | a `when` branch narrows its subject only where its conditions prove it                                                                                                                 |
| `K12004` | `when-branches-in-order`                   | near miss: a subjectless `when` branch sees the earlier conditions as false                                                                                                            |
| `K12004` | `when-condition-write`                     | A nullable write in an earlier when condition clears the narrowing for a later arm                                                                                                     |
| `K12004` | `while-conjunction-reassignment`           | near miss: a `while` conjunction narrows again after a reassignment                                                                                                                    |
| `K12004` | `with-assertion`                           | An assertion in with does not establish non-nullness outside the callback                                                                                                              |
| `K12004` | `with-named-block`                         | A reordered named block argument to with does not leak its assertion into the caller                                                                                                   |
| `K12004` | `with-named-receiver-lambda`               | A lambda supplied as the named receiver argument to with does not establish non-nullness in the caller                                                                                 |
| `K12004` | `write-in-comparison`                      | A nullable receiver assignment in the other equality operand invalidates the receiver narrowing                                                                                        |
| `K12004` | `write-in-earlier-link`                    | A nullable assignment in an earlier safe-call link clears the narrowing in a later link                                                                                                |
| `K12004` | `written-after-test`                       | A nullable write after a type test in a conjunction invalidates the receiver narrowing                                                                                                 |
| `K12004` | `written-in-the-loop`                      | A nullable assignment in a loop prevents a non-null narrowing at the next iteration                                                                                                    |
| `K12013` | `jsr305-argument-warn`                     | Passing nullable values to `@ParametersAreNonnullByDefault` and `@TypeQualifierNickname @Nonnull` parameters under default JSR-305 `warn` mode                                         |
| `K12013` | `jsr305-initializer-assign-return-warn`    | `@TypeQualifierNickname @Nonnull(when = MAYBE)` return flowing into non-null `val`, `var` reassignment, `if` condition, and non-null function return                                   |
| `K12013` | `jsr305-boolean-operand-warn`              | `@TypeQualifierNickname @Nonnull(when = MAYBE)` `Boolean` return used as logical AND and logical OR operands                                                                           |
| `K12013` | `jsr305-lambda-return-warn`                | `@TypeQualifierNickname @Nonnull(when = MAYBE)` return flowing out of a Kotlin lambda expecting non-null `String`                                                                      |
| `K12013` | `jsr305-throw-warn`                        | `@TypeQualifierNickname @Nonnull(when = MAYBE)` throwable return used in a `throw` expression                                                                                          |
| `K12013` | `jsr305-near-miss`                         | Near miss: non-null arguments to JSR-305 default/nickname parameters and unannotated JVM `int` return stay clean                                                                       |
| `K12013` | `jsr305-strict-gate`                       | Gate: `-Xjsr305=strict` reports hard error `K12001` instead of `K12013`                                                                                                                |
| `K12013` | `jsr305-ignore-gate`                       | Gate: `-Xjsr305=ignore` reports nothing on the same violating argument/initializer/condition shapes                                                                                    |
| `K12013` | `jspecify-null-marked-warn`                | `-Xjspecify-annotations=warn` on `@NullMarked` parameters, generic `List<String>` arguments, and `@Nullable` return values                                                             |
| `K12013` | `jspecify-nullness-unspecified-near-miss`  | Near miss: `@NullnessUnspecified` stays flexible under `-Xjspecify-annotations=warn`                                                                                                   |
| `K12013` | `jspecify-lv20-default-warn`               | Gate: Kotlin language version `2.0` defaults JSpecify to `warn` mode                                                                                                                   |
| `K12013` | `jspecify-strict-gate`                     | Gate: `-Xjspecify-annotations=strict` reports hard error `K12001` instead of `K12013`                                                                                                  |
| `K12013` | `jspecify-ignore-gate`                     | Gate: `-Xjspecify-annotations=ignore` reports nothing on the same violating shapes                                                                                                     |
| `K12013` | `nullability-flag-package-warn`            | Gate: `-Xnullability-annotations=@javax.annotation:warn` downgrades direct `@javax.annotation.Nonnull` to `warn` mode                                                                  |
| `K12013` | `nullability-flag-precedence-warn`         | Gate: `-Xnullability-annotations=@jakarta.annotation:warn` lowers the 2.4 default strict mode to `warn`, while exact `@jakarta.annotation.Nullable:ignore` beats the package prefix    |
| `K12013` | `custom-type-qualifier-default-warn`       | Custom `@TypeQualifierDefault` defaults to `warn` while `@UnderMigration` honors `-Xjsr305=under-migration:ignore`                                                                     |
| `K12013` | `android-recently-warn`                    | Android `@RecentlyNonNull` defaults to `warn` mode                                                                                                                                     |
| `K12013` | `jakarta-lv20-default-warn`                | Gate: Kotlin language version `2.0` defaults Jakarta `@Nonnull` to `warn` mode                                                                                                         |
| `K12013` | `mixed-origin-attribution-warn`            | Mixed-origin type with top-level Java `@MyNullable` and nested explicit `<String?>` attributes the top-level mismatch to `K12013` rather than `K12016`                                 |
| `K12013` | `bytecode-warn`                            | Binary: compiled `.class` stubs carrying `@ParametersAreNonnullByDefault` and `@NullMarked` report `K12013` in `warn` mode                                                             |
| `K12013` | `mutability-type-mismatch-warn`            | Passing an `@Unmodifiable List<String>` in `warn` mode to a `MutableList<String>` parameter reports `K12013`                                                                           |
| `K12013` | `mutability-extension-operator-warn`       | Compound assignment `+=` resolving to `MutableCollection.plusAssign` on an `@Unmodifiable` list in `warn` mode reports `K12013`                                                        |
| `K12013` | `unknown-type-silent`                      | Unknown: passing an unresolved type to a `@ParametersAreNonnullByDefault` parameter reports no `K12013`                                                                                |
| `K12013` | `suppressed-by-kotlinc-name`               | `@Suppress("TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")` silences the annotated declaration while an unsuppressed sibling still warns                                                    |
| `K12013` | `nowarn-configured-off`                    | Configured: `-nowarn` silences `K12013`                                                                                                                                                |
| `K12014` | `jsr305-receiver-warn`                     | Calling `.length` on a `@TypeQualifierNickname @Nonnull(when = MAYBE)` method return and field under default `warn` mode                                                               |
| `K12014` | `jsr305-boolean-not-receiver-warn`         | Applying unary `!` (`Boolean.not()`) to a `@TypeQualifierNickname @Nonnull(when = MAYBE)` `Boolean` return reports `K12014`                                                            |
| `K12014` | `jsr305-member-tostring-warn`              | Calling member `.toString()` selected on flexible `@MyNullable String` reports `K12014`                                                                                                |
| `K12014` | `jsr305-unrelated-extension-warn`          | Calling `.substring(1)` on `@MyNullable String` still warns even when an unrelated 0-arg `fun String?.substring()` extension is in scope                                               |
| `K12014` | `jsr305-receiver-near-miss`                | Near miss: safe call `?.`, `!!`, smart-cast after `!= null`, and a selected nullable-receiver extension (`fun String?.nullableExt()`) stay clean                                       |
| `K12014` | `jsr305-strict-gate`                       | Gate: `-Xjsr305=strict` reports `K12004` instead of `K12014`                                                                                                                           |
| `K12014` | `jsr305-ignore-gate`                       | Gate: `-Xjsr305=ignore` reports nothing on unsafe `.length` dereference                                                                                                                |
| `K12014` | `jspecify-nullable-receiver-warn`          | `-Xjspecify-annotations=warn` on a `@Nullable` return receiver                                                                                                                         |
| `K12014` | `jspecify-lv20-default-warn`               | Gate: Kotlin language version `2.0` defaults JSpecify `@Nullable` receiver checks to `K12014`                                                                                          |
| `K12014` | `jspecify-strict-gate`                     | Gate: `-Xjspecify-annotations=strict` reports `K12004` instead of `K12014`                                                                                                             |
| `K12014` | `jspecify-ignore-gate`                     | Gate: `-Xjspecify-annotations=ignore` reports nothing on unsafe `.length` dereference                                                                                                  |
| `K12014` | `nullability-flag-package-warn`            | Gate: `-Xnullability-annotations=@javax.annotation:warn` downgrades direct `@javax.annotation.Nullable` receiver checks to `K12014`                                                    |
| `K12014` | `android-recently-warn`                    | Android `@RecentlyNullable` return dereference reports `K12014` by default                                                                                                             |
| `K12014` | `jakarta-lv20-default-warn`                | Gate: Kotlin language version `2.0` defaults Jakarta `@Nullable` receiver checks to `K12014`                                                                                           |
| `K12014` | `mixed-origin-receiver-warn`               | Dereferencing a `@MyNullable` generic return carrying nested explicit `<String?>` attributes the receiver warning to `K12014` rather than `K12016`                                     |
| `K12014` | `bytecode-warn`                            | Binary: compiled `.class` stub with `@NullMarked` and `@Nullable` return reports `K12014` in `warn` mode                                                                               |
| `K12014` | `unknown-receiver-silent`                  | Unknown: member access on an unresolved receiver reports no `K12014`                                                                                                                   |
| `K12014` | `unresolved-member-silent`                 | Recovery: nonexistent member call on `@MyNullable` receiver reports only `K06004`, not `K12014`                                                                                        |
| `K12014` | `suppressed-by-kotlinc-name`               | `@Suppress("RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")` silences the annotated declaration while an unsuppressed sibling still warns                                    |
| `K12014` | `nowarn-configured-off`                    | Configured: `-nowarn` silences `K12014`                                                                                                                                                |
| `K12015` | `mutability-member-warn`                   | Calling mutating members (`add`, `clear`, `put`) on `@Unmodifiable` / `@UnmodifiableView` collections in `warn` mode                                                                   |
| `K12015` | `mutability-operator-warn`                 | Indexed assignment `[i] = v` (`MutableList.set`) on an `@Unmodifiable` list in `warn` mode                                                                                             |
| `K12015` | `mutability-nonnull-assert-warn`           | Non-null assertion `api.list()!!.add("x")` preserves the `@Unmodifiable` enhancement and reports `K12015`                                                                              |
| `K12015` | `mutability-safe-call-warn`                | Safe call `api.list()?.add("x")` still checks mutability and reports `K12015`                                                                                                          |
| `K12015` | `mutability-smart-cast-warn`               | Nullability smart cast (`if (xs != null) xs.add("x")`) preserves `@Unmodifiable` and reports `K12015`                                                                                  |
| `K12015` | `mutability-readonly-near-miss`            | Near miss: read-only members (`size`, `get`, `toString`) and read-only extensions (`asReversed`) stay clean                                                                            |
| `K12015` | `mutability-strict-gate`                   | Gate: `-Xnullability-annotations=@org.jetbrains.annotations.Unmodifiable:strict` makes `add` unresolved (`K06004`) instead of `K12015`                                                 |
| `K12015` | `mutability-ignore-gate`                   | Gate: `-Xnullability-annotations=@org.jetbrains.annotations.Unmodifiable:ignore` allows `add` without `K12015`                                                                         |
| `K12015` | `mutability-bytecode-warn`                 | Binary: compiled `.class` stub with `@Unmodifiable` reports `K12015` in `warn` mode                                                                                                    |
| `K12015` | `unknown-receiver-silent`                  | Unknown: calling `add` on an unresolved receiver reports no `K12015`                                                                                                                   |
| `K12015` | `unresolved-member-silent`                 | Recovery: nonexistent member call on `@Unmodifiable` receiver reports only `K06004`, not `K12015`                                                                                      |
| `K12015` | `suppressed-by-kotlinc-name`               | `@Suppress("RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")` silences the annotated declaration while an unsuppressed sibling still warns                                     |
| `K12015` | `nowarn-configured-off`                    | Configured: `-nowarn` silences `K12015`                                                                                                                                                |
| `K12016` | `explicit-nullable-type-arg-return-warn`   | Explicit nullable type argument `<String?>` on a Java generic call flowing into non-null `String` when `DontMakeExplicitNullableJavaTypeArgumentsFlexible` is off                      |
| `K12016` | `explicit-nullable-type-arg-receiver-warn` | Dereferencing `.length` on a Java generic call with explicit `<String?>` when `DontMakeExplicitNullableJavaTypeArgumentsFlexible` is off                                               |
| `K12016` | `explicit-nullable-type-arg-callback-warn` | Unsafe access on a Java callback parameter instantiated with explicit `<String?>` when the flexibility feature is off                                                                  |
| `K12016` | `explicit-nullable-type-arg-lv23-gate`     | Gate: Kotlin language version `2.3` defaults `DontMakeExplicitNullableJavaTypeArgumentsFlexible` off and reports `K12016`                                                              |
| `K12016` | `explicit-nonnull-type-arg-near-miss`      | Near miss: explicit `<String>` into `String` and `<String?>` into `String?` stay clean                                                                                                 |
| `K12016` | `explicit-nullable-type-arg-strict-gate`   | Gate: Kotlin 2.4 and later (including the default) keeps `<String?>` non-flexible and reports `K12001` instead of `K12016`                                                             |
| `K12016` | `explicit-nullable-type-arg-bytecode-warn` | Binary: compiled `.class` generic method with explicit `<String?>` reports `K12016` when the feature is off                                                                            |
| `K12016` | `unknown-type-silent`                      | Unknown: explicit `<MissingType?>` reports no `K12016`                                                                                                                                 |
| `K12016` | `suppressed-by-kotlinc-name`               | `@Suppress("NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA")` silences the annotated declaration while an unsuppressed sibling still warns                             |
| `K12016` | `nowarn-configured-off`                    | Configured: `-nowarn` silences `K12016`                                                                                                                                                |
| `K12017` | `sam-constructor-nullable-return-warn`     | Returning a nullable value from JDK `java.util.function.Function<Int, String>` lambda when `ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces` is off |
| `K12017` | `sam-constructor-jdk-bytecode-warn`        | Binary: returning a nullable value from JDK `java.util.function.Supplier<String>` lambda when the feature is off                                                                       |
| `K12017` | `sam-constructor-labeled-return-warn`      | Labeled `return@Supplier maybe()` inside a JDK SAM constructor lambda reports `K12017` when the feature is off                                                                         |
| `K12017` | `sam-constructor-when-return-warn`         | `when` branch returning `maybe()` inside a JDK SAM constructor lambda reports `K12017` when the feature is off                                                                         |
| `K12017` | `sam-constructor-lv20-gate`                | Gate: Kotlin language version `2.0` defaults `ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces` off and reports `K12017`                             |
| `K12017` | `sam-constructor-near-miss`                | Near miss: nullable `Supplier<String?>`, non-null returns, non-JDK Java SAM interfaces, and `Callable<String>` stay clean                                                              |
| `K12017` | `sam-constructor-strict-gate`              | Gate: Kotlin 2.4 and later (including the default) reports `K12001` instead of `K12017`                                                                                                |
| `K12017` | `unknown-type-silent`                      | Unknown: unresolved SAM type argument reports no `K12017`                                                                                                                              |
| `K12017` | `suppressed-by-kotlinc-name`               | `@Suppress("TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES")` silences the annotated declaration while an unsuppressed sibling still warns                                                     |
| `K12017` | `nowarn-configured-off`                    | Configured: `-nowarn` silences `K12017`                                                                                                                                                |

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
