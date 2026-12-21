---
id: SPC-1740
artifact: spec
status: live
revised: 2026-12-19
states: [REQ-6701]
---

# Kotlin exception diagnostics (K23)

## Status

| Metric            | Value                                                         |
| ----------------- | ------------------------------------------------------------- |
| Theme             | `23` (`exceptions`, compiler rule)                            |
| Implemented codes | `1` (`K23001`; severity: `1` error, `0` warnings)             |
| Reserved codes    | `0`                                                           |
| Counterparts      | `1` mapped (`Counterpart::Kotlinc`) in `kind.rs`              |
| Gold fixtures     | `3` (`K23001`: 3)                                             |
| Emitting crate    | `vlie-infer` (`src/walk/expr.rs`, registered in `src/lib.rs`) |

## Scope

Theme `23` covers Kotlin exception type checking. Because Kotlin has no checked-exception flow, the theme's single rule requires that thrown values be subtypes of `kotlin.Throwable`. One error code, `K23001` ThrowableTypeMismatch, is implemented for a sound builtin-type subset.

## Boundary

- `K23001` is emitted as a model by-product of the `inference` walk (`crates/vlie-infer/src/walk/expr.rs`, `maybe_emit_throwable_type_mismatch`) while typing `Expr::Throw(e)`.
- Following the Kotlin catalog's sound-subset policy (`SPC-1500`)—preferring under-reporting over false positives on compiling Kotlin code whenever a condition cannot be decided with certainty—`K23001` skips user-defined and classpath types, unresolved `InferTy::Var` types, and non-`NotNull` (`Nullable` or `Unknown`) operands rather than checking outside the closed builtin list. Those skip boundaries widen only when full classpath subtype checking is available and corpus verification against `kotlinc` confirms zero false positives.
- A `throw` keyword with no operand expression is handled by `K01068` ThrowRequiresExpression (theme `01`), and a type parameter in a `catch` clause is handled by `K09014` TypeParameterInCatchClause (theme `09`).

## Behaviour

The single implemented code in this theme has default severity `Error`, no lint category, and `Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                  | Level | Lint | Counterpart (`kind.rs`)              | Stage          |
| -------- | ------------------------ | ----- | ---- | ------------------------------------ | -------------- |
| `K23001` | `KThrowableTypeMismatch` | Error | none | `kotlinc["THROWABLE_TYPE_MISMATCH"]` | type inference |

### K23001 ThrowableTypeMismatch

- **Trigger**: `maybe_emit_throwable_type_mismatch` fires on a Kotlin `Expr::Throw(operand)` when the operand's inferred type is one of:
- a bare numeric literal (`InferTy::IntLiteral`, `InferTy::LongLiteral`, `InferTy::FloatLiteral`, or `InferTy::DoubleLiteral`), or
- a resolved `Nullability::NotNull` type that is `TypeKind::Primitive(_)`, `TypeKind::Unit`, or a `TypeKind::Applied` class in package `kotlin` named `Int`, `Long`, `Short`, `Byte`, `Double`, `Float`, `Char`, `Boolean`, `String`, `Unit`, `Number`, or `CharSequence`. (REQ-6701)
- **Stage and range**: type inference (`crates/vlie-infer/src/walk/expr.rs`); anchored on the `throw` operand expression.
- **Message template**: `"Only subtypes of 'Throwable' can be thrown; '{0}' is not. Throw an exception type instead."`
- **Counterpart**: `kotlinc["THROWABLE_TYPE_MISMATCH"]` in `kind.rs`.

## Failure paths

- `K23001`: `Expr::Throw` records `TypeKind::Never` (`Nothing`, `Nullability::NotNull`) regardless of whether the operand is valid, so control-flow divergence and sibling expression typing proceed normally.
