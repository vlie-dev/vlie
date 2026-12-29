---
id: SPC-1590
artifact: spec
status: live
revised: 2026-12-27
states: [REQ-5951]
---

# Kotlin type compatibility diagnostics (K08)

## Status

- **Descriptors in `kind.rs`:** 1 (`K08001`), `Error`, emitted, with
  `Counterpart::Kotlinc`, and 64 gold fixtures under
  `tests/diagnostics/kotlin/08-type-compatibility/`, 44 of which fire
  `K08001`.
- **Reserved cards:** 0.
- **Emitting crate:** `vlie-infer` (`walk/flow.rs`, in
  `let_binding_type`).

## Scope

Theme `08` covers core assignability in Kotlin via `K08001 TypeMismatch`
at the initializers of local `val`/`var` declarations, reporting when an
initializer expression's type is not a subtype of the declared variable
type.

## Boundary

- `K08001` is a model by-product of the `inference` walk (`vlie-infer`,
  `walk/flow.rs`).
- It relies on the classpath-independent Kotlin builtin type provider
  (`Int`, `String`, `Boolean`, `Any`, `Number`, `CharSequence`,
  `Comparable`, and their subtype chains), so it stays sound without a
  `kotlin-stdlib` JAR.
- **Nullability hand-off**: A mismatch caused purely by nullability
  belongs to theme `12` Nullability (`K12001`, `K12002`) or theme `46`
  Nullness (`K46001` for Java platform-type coercion). A platform type
  of a class the declared type doesn't take, `String!` for `Int`, is a
  `K08001` mismatch and no coercion. `K08001` skips mismatches whose
  non-null forms are assignable — rather than reporting all
  assignability failures under one code like `kotlinc`'s `TYPE_MISMATCH`
  family — so nullability quick fixes (`?.`, `!!`, null guards) attach
  to the dedicated theme-12 nullability diagnostics without
  double-reporting `K08001` on the same root cause. As a consequence,
  `K08001` performs a second assignability check on the non-null forms
  before emitting, and Vlie does not map 1:1 onto `kotlinc`'s
  `TYPE_MISMATCH` (nullability-only mismatches produce a theme-12
  diagnostic on that line instead of `K08001`). This split holds unless
  nullability quick fixes move to key on `K08001` with a nullability
  flag instead of a separate theme-12 code, or a mismatch whose non-null
  forms are assignable differs in more than nullability (such as generic
  type-argument variance), causing the skip to hide a real `K08001`.

## Behaviour

Every descriptor in this theme has severity `Error` and carries
`Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Descriptor      | Level | Counterpart                                             | Stage     | Status  |
| -------- | --------------- | ----- | ------------------------------------------------------- | --------- | ------- |
| `K08001` | `KTypeMismatch` | Error | `kotlinc["INITIALIZER_TYPE_MISMATCH", "TYPE_MISMATCH"]` | Inference | Emitted |

### K08001 TypeMismatch

- Trigger: in `let_binding_type` (`crates/vlie-infer/src/walk/flow.rs`)
  at a Kotlin `val`/`var` initializer,
  `ctx.table.unify(init_ty, declared_ty)` fails, both `actual` and
  `expected` are `InferTy::Resolved`, and
  `SubtypeChecker::is_assignable(actual, expected)` returns `false`.
  (REQ-5951)
- The assignability check takes Kotlin's SAM rule (`SamRule::Kotlin`,
  `SPC-0510`): a lambda or callable reference initializer converts to a
  Kotlin `fun interface` or a Java interface with one effective abstract
  method, and to no Kotlin interface declared without `fun`, including
  one that inherits its sole abstract method. For a Kotlin
  `interface Plain`, `val p: Plain = { }` reports a mismatch with actual
  `() -> Unit` and `val p: Plain = task::act` one with actual
  `KFunction0<Unit>`, as kotlinc's `INITIALIZER_TYPE_MISMATCH` does. A
  lambda written without a parameter list converts to an interface whose
  method takes one parameter, so `val c: Check = { it.isEmpty() }` for a
  `fun interface Check` with one parameter is clean.
- An implicitly typed lambda initializer,
  `val m: Measure = { value -> 1 }` for a Kotlin `interface Measure`
  declared without `fun`, or for a complete Java interface with zero or
  multiple abstract methods (`java.io.Serializable`, `CharSequence`),
  still has the inference variable Case C gave it, which `unify` would
  bind to that interface. `deferred_lambda_meets_no_interface` checks it
  before `unify` and reports `K08001` at the lambda with actual
  `(???) -> ???`, one `???` for each parameter, as kotlinc's actual of
  unknown parameter and result types. The variable stays unbound, so
  `K10006` reports the parameter.
- A property selected from an object expression supplies its declared
  type to this check. For `val o = object { val z: String = "OK" }`,
  `o.z` is assignable to `String` and the check reports a mismatch when
  the declared type is `Int`.
- A package-qualified read of a Kotlin source property supplies the
  property's type to the initializer check.
- A binary Kotlin enum's generated `entries` property supplies
  `EnumEntries<Owner>` (`SPC-0730`), including the enum element type
  when the initializer indexes the entries.
- A generic method whose own type parameter shadows the declaring
  class's resolves its return type through the method's own type
  parameter across Kotlin source, classpath, local, and anonymous
  owners, and non-generic expression-bodied member methods supply their
  inferred return type through the shared owner-aware member reader
  (`walk/candidate.rs::declared_method_return`).
- Skipped when the mismatch is purely due to nullability (non-null forms
  are assignable; handed off to theme `12`).
- A generic type is compared with its arguments: `Cell<String?>` is no
  `Cell<String>`, and a read-only `List<String>` is no
  `MutableList<String>`.
- An `if`, `when`, `try` or elvis initializer is also accepted when each
  of its results fits the declared type, whatever supertype the results
  share.
- Skipped when either type contains a nested `TypeKind::Error` subterm.
- An untyped integer constant has every integer type that holds its
  value (`val b: Byte = 1`, but not `val b: Byte = 300`), and so does a
  lambda literal's literal result against the declared function type's
  result: `val f: () -> Long = { 1 }` is clean. A lambda literal takes
  `suspend` from the declared function type; an anonymous `fun` doesn't,
  so `val s: suspend () -> Int = fun() = 1` reports a mismatch with
  actual `() -> Int`. A single non-generic callable reference that
  cannot adapt to the declared type reports its declared reflective
  signature as the actual type (SPC-0560).
- Message:
  `"Initializer type mismatch: expected '{1}', actual '{0}'. Convert the value, or change the declared type."`
- Emission: inference (`crates/vlie-infer/src/walk/flow.rs`); FIR
  `TYPE_MISMATCH` family (`INITIALIZER_TYPE_MISMATCH`, with
  `isMismatchDueToNullability = false`).

## Failure paths

- The declared type remains the bound variable's type on a best-effort
  basis, so downstream expressions see the intended shape and the
  offending initializer is not re-flagged.
- When either the declared or initializer type is not confidently known
  (unsolved inference variable or `TypeKind::Error`), nothing is
  reported.
