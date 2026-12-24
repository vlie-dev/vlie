---
id: SPC-1740
artifact: spec
status: live
revised: 2026-12-23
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
| Gold fixtures     | `11` (`K23001`: 11)                                                        |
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
  accepted, and a `catch` parameter of type `Nothing` or `Nothing?` is
  reported.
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
  also rejects `Nothing` and `Nothing?`. (REQ-6701)
- **Stage and range**: type inference
  (`crates/vlie-infer/src/walk/expr.rs`); anchored on the `throw`
  operand expression, or on the name of the `catch` parameter.
- **Message template**:
  `"Only subtypes of 'Throwable' can be thrown; '{0}' is not. Throw an exception type instead."`
- **Counterpart**: `kotlinc["THROWABLE_TYPE_MISMATCH", "TYPE_MISMATCH"]`
  in `kind.rs`: kotlinc reports a bad `throw` operand as `TYPE_MISMATCH`
  and a bad `catch` parameter as `THROWABLE_TYPE_MISMATCH`.

## Failure paths

- `K23001`: `Expr::Throw` records `TypeKind::Never` (`Nothing`,
  `Nullability::NotNull`) regardless of whether the operand is valid, so
  control-flow divergence and sibling expression typing proceed
  normally.
