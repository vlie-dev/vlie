---
id: SPC-1946
artifact: spec
status: live
revised: 2026-12-30
states: [REQ-6192]
---

# Kotlin nullness diagnostics (theme 46)

## Status

| Field             | Value                                                                                                                                                                                                                                                                                                                                           |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `46` (`nullness`), `ThemeKind::Advisory` (`Category::Nullness`)                                                                                                                                                                                                                                                                                 |
| Implemented codes | `K46001` `KPlatformTypeCoercion` is a Vlie-only warning. The theme directory contains 23 fixtures, of which 15 report it. Gold fixtures in themes 03, 06, 08, 10, 11, 12 and 21 also report it, including calls of Java synthetic properties through implicit receivers and `InvalidArgumentCount_java-interface-constructor.kt` (two reports). |
| Emitting crates   | `vlie-inference-invocation-java` (`call.rs`, `overload.rs`), `vlie-inference-bodies` (`expr.rs`, `entry.rs`), `vlie-inference-expressions` (`flow.rs`)                                                                                                                                                                                                                          |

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
  (`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`).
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
- **Emission**: `vlie-inference-bodies` during the per-body inference walk. Every
  site checks `platform_coercion_checked(ctx)`
  (`crates/infer/vlie-inference-expressions/src/statement_attribution.rs`), which skips type
  printing and records no check execution when `K46001` is disabled in
  configuration (`REQ-3915`).
- **Trigger** (`REQ-6192`): Fires on Kotlin source when a resolved value
  with `Nullability::Unknown` (a Java platform type `T!`) flows into one
  of five non-null positions, checked independently of
  `SubtypeChecker::is_assignable` (which permits `Unknown` to flow into
  `NotNull`):

1. **Member-call receiver**: a receiver with `Nullability::Unknown` on a
   resolved receiver method call (`walk/call.rs` via
   `overload::maybe_emit_platform_coercion`). For a selected extension,
   its instantiated receiver parameter must require a non-null value. A
   nullable or platform receiver parameter accepts the platform value,
   including a generic extension such as `to` instantiated with a
   flexible type argument. A `for` loop reports platform coercion at the
   iterable's `iterator()` dispatch. The synthetic `hasNext()` and
   `next()` steps do not repeat the report. Destructuring component
   calls that coerce the same receiver occurrence report the coercion
   once. A plain indexed write (`l[0] = 1`) calls `set` on the platform
   receiver and fires once; compound indexed writes (`l[0] += 1`) and
   indexed increments (`l[0]++`) already report on the `get` read and
   complete their `set` write-back without repeating the report
   (`walk/operator_call.rs`).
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

- **Exclusions**: A safe call or property selector uses the receiver
  type with its nullability removed while the selector runs. The
  platform coercion check therefore sees a non-null type in both cases
  and emits nothing. `Never` and `Error` types carry canonical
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

The table lists the implemented rule conditions and their fixture
targets (`REQ-3435`, `REQ-9433`). A dash records why a kind is
inapplicable.

| Code     | Condition                     | Kind         | What the fixture shows                                                                                                                   |
| -------- | ----------------------------- | ------------ | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `K46001` | -                             | `gate`       | Platform type coercion is not conditional on the Kotlin language version.                                                                |
| `K46001` | `asserted-value`              | `near-miss`  | A non-null assertion eliminates platform nullability.                                                                                    |
| `K46001` | `binary-return`               | `binary`     | A JDK platform return value is the result of a non-null expression-bodied function.                                                      |
| `K46001` | `call-receiver`               | `fires`      | Platform receivers of members and non-null extensions report. Generic inferred platform and nullable extensions accept the receiver.     |
| `K46001` | `nested-platform-receivers`   | `fires`      | Java platform elements in nested collection callbacks report coercion at their non-null receiver uses.                                   |
| `K46001` | `disabled`                    | `configured` | The per-code configuration disables K46001 for a coercion that would otherwise report.                                                   |
| `K46001` | `expression-body`             | `fires`      | A platform result returned from a non-null expression-bodied function reports.                                                           |
| `K46001` | `field-receiver`              | `fires`      | A platform receiver used to access a field reports.                                                                                      |
| `K46001` | `generic-member-initializer`  | `fires`      | An ordinary Java generic method or field read with a non-null receiver type argument initializes a non-null local.                       |
| `K46001` | `incompatible-target`         | `near-miss`  | A platform value of an incompatible class reports the type mismatch without a platform coercion.                                         |
| `K46001` | `indexed-write`               | `fires`      | Plain, compound and increment indexed writes each report exactly once.                                                                   |
| `K46001` | `inferred-result`             | `near-miss`  | A function with an inferred result or a local with an inferred type does not coerce its platform value into an explicit non-null target. |
| `K46001` | `inherited-any-member`        | `near-miss`  | The `toString`, `hashCode` and `equals` that a Java or a library class inherits from `java.lang.Object` return no platform type.         |
| `K46001` | `initializer`                 | `fires`      | An explicit non-null local initializer from a platform type reports.                                                                     |
| `K46001` | `iterator-receiver`           | `fires`      | Iteration over a Java platform collection reports once at iterator dispatch; synthetic hasNext and next do not repeat it.                |
| `K46001` | `library-extension-field`     | `fires`      | A library extension preserves the Java field platform type, whose receiver reports.                                                      |
| `K46001` | `nullable-target`             | `near-miss`  | An explicitly nullable local accepts a platform value.                                                                                   |
| `K46001` | `reassigned`                  | `fires`      | Reassignment of a platform value to a non-null binding reports.                                                                          |
| `K46001` | `returned`                    | `fires`      | An explicit return of a platform value to a non-null type reports.                                                                       |
| `K46001` | `safe-receiver`               | `near-miss`  | A safe property selector uses a non-null view of its platform receiver.                                                                  |
| `K46001` | `safe-call-selector`          | `near-miss`  | Safe method selectors and chained safe accesses run on non-null receiver values.                                                         |
| `K46001` | `suppressed-by-all`           | `suppressed` | Suppress all silences the advisory within scope and preserves compiler warnings.                                                         |
| `K46001` | `suppressed-by-foreign-names` | `suppressed` | Foreign suppression names quiet only the covered advisory.                                                                               |
| `K46001` | `unresolved-value`            | `unknown`    | An unresolved expression supplies no platform type fact.                                                                                 |
| `K46001` | `warning-enhancement`         | `near-miss`  | Java warning enhancement defers to the compiler-parity nullability warnings.                                                             |
| `K46001` | `when-platform-branches`      | `fires`      | A when with subject binding joins platform branches at return, expression body, initializer and assignment sites.                        |
| `K46001` | `platform-type`               | `fires`      | A compiler that ignores the Java annotation leaves a platform type.                                                                      |
| `K46001` | `vertx-platform-type`         | `fires`      | A compiler before 2.3.20 ignores the annotation of Vert.x.                                                                               |

## Failure paths

- After reporting `K46001`, inference continues without poisoning the
  expression to `Error`: `let_binding_type` binds the local to its
  declared non-null type while the initializer expression retains its
  inferred platform type in `InferenceResult`, and member-call,
  field-access, assignment, and return typing proceed normally.
- Synthetic receiver expressions with an empty diagnostic range are
  skipped by `overload::maybe_emit_platform_coercion` rather than
  emitting a diagnostic without real source text.
