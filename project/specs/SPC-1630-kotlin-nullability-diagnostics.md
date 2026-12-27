---
id: SPC-1630
artifact: spec
status: live
revised: 2026-12-24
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
  ]
---

# Kotlin nullability diagnostics (theme 12)

## Status

- **Implemented codes** include 10 `Error` codes (`K12001`–`K12006`,
  `K12008`–`K12011`) and 1 `Warning` code (`K12012`, tagged
  `DiagnosticTag::Unnecessary`). All 11 descriptors in
  `crates/vlie-common/src/diagnostics/kind.rs` map to
  `Counterpart::Kotlinc`. Gold fixtures live under
  `tests/diagnostics/kotlin/12-nullability/` and
  `tests/pipeline/kotlin/05-types/`.
- **Emitting crates:** `vlie-infer` (`K12001`–`K12006`,
  `K12008`–`K12011` across `walk/flow.rs`, `walk/entry.rs`, and
  `walk/expr.rs`) and `vlie-parser` (`K12012` in
  `parser/kotlin/types/01_public_api.rs`;
  `analysis/kotlin/syntax_shape.rs` only mentions `K12003` in a comment
  where `K01064` defers `super?.member` to `vlie-infer`).

## Scope

Theme `12` covers Kotlin null safety: every access, call, dereference,
or conversion that uses a value that may be `null`, plus redundant
nullable type syntax (`T??`). It contains 10 error codes
(`K12001`–`K12006`, `K12008`–`K12011`) and 1 warning (`K12012`).

## Boundary

- Any Kotlin type mismatch caused solely by a `Nullable` to `NotNull`
  step promotes out of `K08001` (`KTypeMismatch`) into `K12001` in this
  theme.
- `K12001`–`K12006` and `K12008`–`K12011` emit during the `vlie-infer`
  type-inference walk; `K12012` emits in the `vlie-parser` Kotlin type
  parser.
- Unsafe-receiver checks read the effective type after the forward walk
  applies the facts in `SPC-0560`. `K12004`, `K12005`, and
  `K12008`–`K12011` gate on `receiver_is_local`
  (`refinements::resolve_local` in `crates/vlie-infer/src/walk/flow.rs`)
  to satisfy `REQ-9207` soundness gating so enclosing member properties,
  call results, and other non-local receivers do not trigger false
  positives where the forward walk does not narrow member properties
  through `when` arms, boolean `require`/`check` contracts, or
  `p ?: return`. Member property smart-cast stability
  (`K17001`–`K17004`, `K17007`) is checked independently in `SPC-1680`.
- `K12007` is unassigned in this theme: a Java platform type
  (`Nullability::Unknown`, `T!`) used in a non-null context is advisory
  rather than a compiler error, so it reports under `K46001` in theme
  `46` Nullness, and theme-12 checks skip `Unknown` nullability.

## Behaviour

Severity is `Error` for `K12001`–`K12006` and `K12008`–`K12011`, and
`Warning` (with `DiagnosticTag::Unnecessary`) for `K12012`.

A Kotlin type mismatch caused solely by nullability reports `K12001`
rather than the generic `K08001`, and its message offers the `?:`, `!!`,
and nullable-declaration fixes (REQ-7709).

| Code     | Name                           | Severity                | Counterpart                                             | Stage                                                  | Fixtures |
| -------- | ------------------------------ | ----------------------- | ------------------------------------------------------- | ------------------------------------------------------ | -------- |
| `K12001` | `KNullabilityMismatch`         | Error                   | `kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH"]` | `vlie-infer` (`walk/flow.rs`)                          | 2        |
| `K12002` | `KNullForNonNullType`          | Error                   | `kotlinc["NULL_FOR_NONNULL_TYPE"]`                      | `vlie-infer` (`walk/flow.rs`, `walk/entry.rs`)         | 5        |
| `K12003` | `KUnexpectedSafeCall`          | Error                   | `kotlinc["UNEXPECTED_SAFE_CALL"]`                       | `vlie-infer` (`walk/expr.rs`)                          | 2        |
| `K12004` | `KUnsafeCall`                  | Error                   | `kotlinc["UNSAFE_CALL"]`                                | `vlie-infer` (`walk/flow.rs`)                          | 8        |
| `K12005` | `KUnsafeOperatorCall`          | Error                   | `kotlinc["UNSAFE_OPERATOR_CALL"]`                       | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12006` | `KUnsafeImplicitInvokeCall`    | Error                   | `kotlinc["UNSAFE_IMPLICIT_INVOKE_CALL"]`                | `vlie-infer` (`walk/flow.rs`)                          | 1        |
| `K12008` | `KUnsafeInfixCall`             | Error                   | `kotlinc["UNSAFE_INFIX_CALL"]`                          | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12009` | `KIteratorOnNullable`          | Error                   | `kotlinc["ITERATOR_ON_NULLABLE"]`                       | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12010` | `KComponentFunctionOnNullable` | Error                   | `kotlinc["COMPONENT_FUNCTION_ON_NULLABLE"]`             | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12011` | `KUnsafeCallableReference`     | Error                   | `kotlinc["UNSAFE_CALLABLE_REFERENCE"]`                  | `vlie-infer` (`walk/flow.rs`)                          | 3        |
| `K12012` | `KNullableTypeMultiple`        | Warning (`Unnecessary`) | `kotlinc["REDUNDANT_NULLABLE"]`                         | `vlie-parser` (`parser/kotlin/types/01_public_api.rs`) | 8        |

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
  flow-narrowed type remains `Nullability::Nullable`. Safe calls and
  synthetic calls are excluded. A local initialized from a Java call
  uses the return type classified in the Java declaration view,
  including resolved type-parameter bounds (SPC-0500). (REQ-6154)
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

## Failure paths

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
- `K12012`: as a warning it does not count as a syntax error, so
  resolution, type, and flow diagnostics in the same Kotlin file still
  report; only a `Severity::Error` syntax finding suppresses them. Each
  extra `?` remains nested in the CST as `KT_NULLABLE_TYPE`, and
  semantic resolution treats the type as nullable. The CST preserves
  each `?` as a separate wrapper. Collectors and HIR lowering unwrap
  every nested `KT_NULLABLE_TYPE` node.
