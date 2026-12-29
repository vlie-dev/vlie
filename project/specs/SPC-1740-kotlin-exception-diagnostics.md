---
id: SPC-1740
artifact: spec
status: live
revised: 2026-12-29
states: [REQ-6701]
---

# Kotlin exception diagnostics (K23)

## Status

| Metric            | Value                                                                      |
| ----------------- | -------------------------------------------------------------------------- |
| Theme             | `23` (`exceptions`, compiler rule)                                         |
| Implemented codes | `1` (`K23001`; severity: `1` error, `0` warnings)                          |
| Reserved codes    | `0`                                                                        |
| Counterparts      | `1` mapped (`Counterpart::Kotlinc`) in `kind.rs`                           |
| Gold fixtures     | One per condition under [Conditions](#conditions)                          |
| Emitting crate    | `vlie-infer` (`src/walk/expr.rs`, registered in `crates/vlied/src/lib.rs`) |

## Scope

Theme `23` covers Kotlin exception type checking. Because Kotlin has no
checked-exception flow, the theme's single rule requires that thrown
values be subtypes of `kotlin.Throwable`. One error code, `K23001`
ThrowableTypeMismatch, is implemented for `throw` operands and `catch`
parameter types.

## Boundary

- `K23001` is emitted as a model by-product of the `inference` walk
  (`crates/vlie-infer/src/walk/expr.rs`):
  `maybe_emit_throwable_type_mismatch` while typing `Expr::Throw(e)`,
  and `check_catch_parameter_throwable` for each clause of `Expr::Try`.
  Both run for Kotlin only.
- Both checks test `is_subtype(type, kotlin.Throwable)` against the
  non-null `Throwable` (`java.lang.Throwable` where the Kotlin name is
  not visible), so a nullable `Throwable?` and the `null` literal
  (`Nothing?`) are reported, while a user or classpath subtype of
  `Throwable` is accepted. A `throw` operand of type `Nothing` is
  accepted. A `catch` parameter of type `Nothing?` is reported, and one
  of type `Nothing` is reported where the language feature
  `ProhibitNothingAsCatchParameter` is on (language version 2.1 and
  later).
- Following the Kotlin catalog's sound-subset policy (`SPC-1500`),
  nothing is reported when `Throwable` does not resolve (including for a
  numeric literal), or when the type is an error type, an unsolved
  `InferTy::Var`, of unknown (`Unknown`) nullability, a type parameter
  or intersection, or a class with a supertype that does not resolve (as
  through a `typealias` or a missing name). A catch type that names a
  type parameter belongs to `K09014`.
- A `throw` operand is checked only when no smart cast can have narrowed
  it: a literal, string, call, constructor, or anonymous-object
  expression, or a bare name that is read once in the body (the `throw`
  itself). `this`, a property or member access, and a name that is read
  again, such as after `e ?: return`, `check(e is T)`, or
  `if (e != null)`, are not reported. A `catch` parameter is checked at
  its declared type, nullability included.
- A `throw` keyword with no operand expression is handled by `K01068`
  ThrowRequiresExpression (theme `01`), and a type parameter in a
  `catch` clause is handled by `K09014` TypeParameterInCatchClause
  (theme `09`).

## Behaviour

The single implemented code in this theme has default severity `Error`,
no lint category, and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                  | Level | Lint | Counterpart (`kind.rs`)                               | Stage          |
| -------- | ------------------------ | ----- | ---- | ----------------------------------------------------- | -------------- |
| `K23001` | `KThrowableTypeMismatch` | Error | none | `kotlinc["THROWABLE_TYPE_MISMATCH", "TYPE_MISMATCH"]` | type inference |

### K23001 ThrowableTypeMismatch

- **Trigger**: a Kotlin `Expr::Throw(operand)` whose inferred type is
  not a subtype of the non-null `kotlin.Throwable`: a bare numeric
  literal (`InferTy::IntLiteral`, `InferTy::LongLiteral`,
  `InferTy::FloatLiteral`, `InferTy::DoubleLiteral`), or a resolved type
  that fails the subtype test (a primitive, `Unit`, `String`, a class
  that does not extend `Throwable`, `Throwable?`, or `null`). The same
  test applies to the declared type of each `catch` parameter, which
  also
  rejects `Nothing?`, and `Nothing` from language version 2.1.
  (REQ-6701)
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/expr.rs`); anchored on the `throw`
  operand expression, or on the name of the `catch` parameter.
- **Message template**:
  `"Only subtypes of 'Throwable' can be thrown; '{0}' is not. Throw an exception type instead."`
- **Counterpart**: `kotlinc["THROWABLE_TYPE_MISMATCH", "TYPE_MISMATCH"]`
  in `kind.rs`: kotlinc reports a bad `throw` operand as `TYPE_MISMATCH`
  and a bad `catch` parameter as `THROWABLE_TYPE_MISMATCH`.

### Conditions

| Code     | Condition                 | Kind      | What the fixture shows                                                      |
| -------- | ------------------------- | --------- | --------------------------------------------------------------------------- |
| `K23001` | `int-literal`             | fires     | `throw 42`.                                                                 |
| `K23001` | `string-literal`          | fires     | `throw "boom"`.                                                             |
| `K23001` | `null-literal`            | fires     | `throw null`.                                                               |
| `K23001` | `value-read-once`         | fires     | A `Boolean` parameter that only the `throw` reads.                          |
| `K23001` | `nullable-throwable`      | fires     | A `Throwable?` operand.                                                     |
| `K23001` | `user-class`              | fires     | A constructor call of a class outside `Throwable`.                          |
| `K23001` | `anonymous-object`        | fires     | An object expression.                                                       |
| `K23001` | `call-result`             | fires     | A call that returns `String`.                                               |
| `K23001` | `catch-parameter`         | fires     | A `String` catch parameter.                                                 |
| `K23001` | `catch-user-class`        | fires     | A catch parameter of a user class.                                          |
| `K23001` | `catch-nullable`          | fires     | A `Throwable?` catch parameter.                                             |
| `K23001` | `catch-nothing`           | fires     | A `Nothing` catch parameter.                                                |
| `K23001` | `catch-nothing-at-2-1`    | gate      | A `Nothing` catch parameter at language version 2.1.                        |
| `K23001` | `catch-nothing-below-2-1` | gate      | A `Nothing` catch parameter at language version 2.0.                        |
| `K23001` | `user-subclass`           | near-miss | A user subclass of an exception.                                            |
| `K23001` | `type-parameter`          | near-miss | An operand of a type parameter bounded by `Throwable`.                      |
| `K23001` | `jdk-exception`           | near-miss | A library exception.                                                        |
| `K23001` | `catch-throwable-subtype` | near-miss | Catch parameters of `Throwable` subtypes, read in their blocks.             |
| `K23001` | `nothing-operand`         | near-miss | A `throw` of a `throw`.                                                     |
| `K23001` | `nothing-value`           | near-miss | A call that returns `Nothing`.                                              |
| `K23001` | `assigned-value`          | near-miss | A `var` of a nullable type assigned a `Throwable`.                              |
| `K23001` | `elvis-narrowed`          | near-miss | An operand narrowed by `?: return`.                                         |
| `K23001` | `is-check-narrowed`       | near-miss | An operand narrowed by `check` or `is`.                                     |
| `K23001` | `safe-call-narrowed`      | near-miss | An operand narrowed by a safe call test.                                    |
| `K23001` | `this-narrowed`           | near-miss | A narrowed `this`.                                                          |
| `K23001` | `narrowed-call-argument`  | near-miss | A generic call on a narrowed value, and a narrowed `when` subject variable. |
| `K23001` | `typealias-supertype`     | near-miss | A supertype named through a type alias.                                     |
| `K23001` | `unresolved-type`         | unknown   | The operand type does not resolve.                                          |
| `K23001` | `unresolved-supertype`    | unknown   | The supertype of the operand class does not resolve.                        |
| `K23001` | `jdk-class`               | binary    | A JDK class outside `Throwable` is thrown.                                  |
| `K23001` | `recovery`                | recovery  | The catch parameter keeps its declared type, and a later error is reported. |

## Failure paths

- `K23001`: `Expr::Throw` records `TypeKind::Never` (`Nothing`,
  `Nullability::NotNull`) regardless of whether the operand is valid, so
  control-flow divergence and sibling expression typing proceed
  normally.
