---
id: SPC-1946
artifact: spec
status: live
revised: 2026-12-29
states: [REQ-6192]
---

# Kotlin nullness diagnostics (theme 46)

## Status

| Field             | Value                                                                                                                                                                                                                                                                     |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `46` (`nullness`), `ThemeKind::Advisory` (`Category::Nullness`)                                                                                                                                                                                                           |
| Implemented codes | `K46001` `KPlatformTypeCoercion` is a Vlie-only warning. Of the 15 theme fixtures, twelve report it and three are clean. It is also reported by one fixture each of themes 06 and 11 (`JavaInterfaceConstructor.kt`, two reports), and by three each of themes 03 and 12. |
| Emitting crates   | `vlie-infer` (`walk/call.rs`, `walk/expr.rs`, `walk/flow.rs`, `walk/entry.rs`, `walk/overload.rs`)                                                                                                                                                                        |

## Scope

Theme `46` holds the Kotlin advisory diagnostics, numbered `K46NNN`, for
values whose nullability Kotlin cannot statically check, such as a Java
platform type (`T!`) coerced to a non-null type. Theme `12`
(`nullability`, `SPC-1630`) holds the compiler-parity `kotlinc`
null-safety rules. The whole-catalog contract is `SPC-1500`.

## Boundary

- A user toggles the entire theme as one decision with `nullness` under
  `[lint.categories]` in `.vlie.toml` (`SPC-0770`), and toggles
  individual codes by code under `[lint.rules]`.
- Theme `46` is shared across Java (`J46NNN`) and Kotlin (`K46NNN`) in
  `Category::Nullness` (`REQ-4001`); this specification covers only the
  Kotlin set.
- Java source reports no platform-type coercion, because Java has no
  non-null types (`REQ-9743`, `SPC-1260`).
- Turning off `nullness` silences no compiler-parity diagnostic (themes
  `00` through `39`), including theme `12` (`nullability`, `SPC-1630`).

## Behaviour

### Kind

Advisory (`ThemeKind::Advisory`). No diagnostic in theme `46` has a
`kotlinc` counterpart (`Counterpart::VlieOnly`), so turning the theme
off silences no compiler-parity diagnostic.

### K46001 PlatformTypeCoercion

- **Descriptor**: `DiagnosticKind::KPlatformTypeCoercion`
  (`crates/vlie-common/src/diagnostics/kind.rs`).
- **Level and defaults**: `Warning`
  (`LevelRule::Fixed(Severity::Warning)`), enabled by default and
  configurable. Counterpart: `Counterpart::VlieOnly` (`vlie_only`),
  because `kotlinc` reports nothing for an unannotated Java platform
  type.
- **Severity rationale**: `kotlinc` treats Java platform types (`T!`) as
  silently permissive by design so Java interop does not drown Kotlin
  callers in nullability noise, and Kotlin code touching unannotated
  Java or JDK APIs coerces a platform type on nearly every call;
  shipping `K46001` as a hard, unconfigurable error would dominate
  real-world diagnostic counts on interop codebases with no way to quiet
  it. `K46001` remains a configurable `Warning` unless `kotlinc` reports
  platform-type coercion as an error by default (for example, once
  JSpecify-annotated JDKs make most platform types definite) or corpus
  runs on interop-heavy Kotlin projects show `K46001` counts small
  enough that error severity does not dominate diagnostic counts.
- **Emission**: `vlie-infer` during the per-body inference walk. Every
  site checks `platform_coercion_checked(ctx)`
  (`crates/vlie-infer/src/walk/flow.rs`), which skips type printing and
  records no check execution when `K46001` is disabled in configuration
  (`REQ-3915`).
- **Trigger** (`REQ-6192`): Fires on Kotlin source when a resolved value
  with `Nullability::Unknown` (a Java platform type `T!`) flows into one
  of five non-null positions, checked independently of
  `SubtypeChecker::is_assignable` (which permits `Unknown` to flow into
  `NotNull`):

1. **Member-call receiver**: a receiver with `Nullability::Unknown` on a
   resolved receiver method call (`walk/call.rs` via
   `overload::maybe_emit_platform_coercion`). A `for` loop's synthetic
   `hasNext()` and `next()` are called on one iterator expression, so a
   platform-typed iterator fires once, at `next()`. A plain indexed
   write (`l[0] = 1`) calls `set` on the platform receiver and fires
   once; compound indexed writes (`l[0] += 1`) and indexed increments
   (`l[0]++`) already report on the `get` read and complete their `set`
   write-back without repeating the report (`walk/operator_call.rs`).
2. **Field or property-access receiver**: a receiver with
   `Nullability::Unknown` on `Expr::FieldAccess` (`walk/expr.rs` via
   `overload::maybe_emit_platform_coercion`).
3. **`val` or local initializer**: an explicit `NotNull` declared type
   initialized from an expression with `Nullability::Unknown`
   (`walk/flow.rs`, `let_binding_type`). A platform type of a class the
   declared type doesn't take, `String!` for `Int`, is a mismatch
   (`K08001`) and not a coercion.
4. **Plain `var` reassignment**: an `Expr::Assign` targeting a local
   binding whose declared type is `NotNull` with a value of
   `Nullability::Unknown` (`walk/expr.rs`,
   `maybe_emit_assign_platform_coercion`).
5. **`return` value or expression-body result**: an explicit `return`
   outside lambdas (`lambda_depth == 0`) or an expression body with
   `Nullability::Unknown` in a Kotlin function that declares an explicit
   non-null return type other than `Unit` or `Error`, excluding
   anonymous-class methods (`walk/entry.rs`,
   `maybe_emit_return_platform_coercion`, called from `walk/entry.rs`
   and `walk/expr.rs`). Inference first uses the declared return type as
   the expected type of the returned expression (`SPC-0540`). A call
   that infers a non-null result from that target does not trigger the
   warning.

- **Exclusions**: `Never` and `Error` types carry canonical
  non-`Unknown` nullability and never trigger `K46001`. A Java platform
  type carrying a top-level warning-mode annotation enhancement
  (`Type::warning_enhancement`, `SPC-0500`) also defers `K46001` at all
  five positions so theme-12 Java-annotation warnings
  (`K12013`–`K12016`, `SPC-1630`) report cleanly without a duplicate
  platform-coercion advisory.
- `equals`, `hashCode` and `toString` that a Java or a library class
  inherits from `java.lang.Object` are the members of `kotlin.Any`
  (`SPC-0550`), whose results are not platform types.
- Kotlin library declarations retain the nullability of their metadata
  types. A Java field reached through a Kotlin extension still has its
  Java nullability, including platform nullability when the field is
  unannotated or its annotation resolves outside the recognized families
  (SPC-0500).
- **Message**:
  `"Java platform type '{0}' is coerced to a non-null type here. Add an explicit type or a null check to make the nullability intent explicit."`,
  where `{0}` is the platform type's display name from `TypePrinter`.

### Conditions

| Code     | Condition                     | What the fixture shows                                                                                                                                                                                                                                                                                                                                                                                        |
| -------- | ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K46001` | `returned`                    | A `when` with platform-typed branches is the value of an explicit `return`                                                                                                                                                                                                                                                                                                                                    |
| `K46001` | `expression-body`             | A `when` with platform-typed branches is the expression body of a function with a non-null return type                                                                                                                                                                                                                                                                                                        |
| `K46001` | `initializer`                 | A `when` with platform-typed branches initializes a local declared non-null                                                                                                                                                                                                                                                                                                                                   |
| `K46001` | `reassigned`                  | A `when` with platform-typed branches is assigned to a `var` declared non-null                                                                                                                                                                                                                                                                                                                                |
| `K46001` | `indexed-write`               | A plain indexed write, compound indexed write, and indexed increment on a Java platform list each report `K46001` once                                                                                                                                                                                                                                                                                        |
| `K46001` | `suppressed-by-foreign-names` | `@Suppress` with `NullAway`, `nullness`, `nullness:assignment`, `HasPlatformType`, `detekt:HasPlatformType`, `detekt.HasPlatformType`, `detekt:potential-bugs:HasPlatformType`, `@SuppressLint("UnknownNullness")`, and `//noinspection UnknownNullness` silence `K46001` while leaving unrelated `K32001`, wrong case (`nullaway`), and invented detekt rulesets (`detekt:invented:HasPlatformType`) visible |
| `K46001` | `suppressed-by-all`           | `@Suppress("all")` silences `K46001` in scope while leaving kotlinc warnings (`K32001`) and outside-scope `K46001` visible                                                                                                                                                                                                                                                                                    |
| `K46001` | `inherited-any-member`        | Near miss: `toString`, `hashCode` and `equals` that a Java or a library class inherits from `java.lang.Object` flow into non-null positions                                                                                                                                                                                                                                                                   |

## Failure paths

- After reporting `K46001`, inference continues without poisoning the
  expression to `Error`: `let_binding_type` binds the local to its
  declared non-null type while the initializer expression retains its
  inferred platform type in `InferenceResult`, and member-call,
  field-access, assignment, and return typing proceed normally.
- Synthetic receiver expressions with an empty diagnostic range are
  skipped by `overload::maybe_emit_platform_coercion` rather than
  emitting a diagnostic without real source text.
