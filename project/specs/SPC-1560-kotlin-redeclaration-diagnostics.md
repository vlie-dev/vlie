---
id: SPC-1560
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-5801, REQ-5802, REQ-5803]
---

# Kotlin redeclaration and conflict diagnostics (theme 05)

## Status

| Field                | Value                                                                                                  |
| -------------------- | ------------------------------------------------------------------------------------------------------ |
| Implementation state | **Implemented**                                                                                        |
| Implemented codes    | **3** (`3 Error`, `0 Warning`, `0 Information`, `0 Hint`): `K05001`–`K05003`                           |
| Reserved codes       | **0**                                                                                                  |
| Emitting crate       | `vlie-analysis-declarations-kotlin` (`semantic/redeclaration.rs`, `semantic/redeclaration/package.rs`) |

All 3 descriptors are declared in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs` with
`LevelRule::Fixed(Severity::Error)` and `Counterpart::Kotlinc`. Each
code has gold fixtures under
`tests/diagnostics/kotlin/05-redeclaration-and-conflicts/`.

## Scope

Theme `05` (`redeclaration-and-conflicts`) covers Kotlin declarations
that cannot coexist in one scope: duplicate property names, a property
and a classifier of one name, duplicate classifier names, and functions
with conflicting parameter-type signatures. The whole-catalog contract
lives in `SPC-1500`.

## Boundary

- Top-level `.kt` declarations for `K05001` and `K05002` are checked by
  the package-scoped Salsa query `package_top_level_redeclarations` in
  `crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/redeclaration/package.rs`,
  keyed by `(compilation scope, dotted package)` and reading per-file
  `ItemTree` summaries (`file_top_level_summary`). Each colliding
  top-level declaration is reported in its own declaring file.
  `expect`/`actual` pairs are excluded from top-level redeclaration
  checks, and a property and a classifier form such a pair too. Counts
  for each modifier combination determine whether another declaration in
  a name bucket conflicts in linear time. Property buckets, and the
  property side of a property and a classifier, count non-private
  declarations for the whole package and private ones separately for
  each declaring file. Per-file collision slices are ordered by
  declaration ID and name so query equality is independent of
  hash-bucket iteration. A file's compilation scope is its recorded
  compilation, its known build module when no compilation is recorded,
  or the workspace when neither is known (`SPC-0150`). Separate main and
  test compilations of one module may declare the same classifier name.
  The diagnostic composition stage drops errors in files outside the
  default build, including actual redeclarations within nested
  inactive-profile modules (`SPC-0240`, REQ-9760).
- Member-level, local, and Kotlin script (`.kts`) declarations for
  `K05001` and `K05002`, as well as all `K05003` checks, run as
  single-file semantic analysis checks in
  `crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/redeclaration.rs`
  during `semantic_diagnostics`, with scopes keyed by the range of the
  node that holds the declarations. The parameters of a primary
  constructor belong to the scope of its class body, and so do the
  entries of an `enum class`.
- Cross-file duplicate classifiers reached through a named import are
  reported by `K03007` (`SPC-1540`); cross-file function overloads are
  outside `K05003`'s single-file pass.
- `K05001`–`K05003` follow `SPC-1500`'s sound-subset policy: any
  declaration pair that cannot be soundly compared—including signatures
  with unresolved types, type parameters, wildcards, or intersection
  types or aliases that cannot be expanded—stays silent rather than
  guessing a collision.
- Diagnostics in this theme report at the colliding declaration's
  `KT_NAME` range without `relatedInformation` entries.

## Behaviour

Every code in this theme has `Error` severity and is emitted by semantic
analysis (`vlie-analysis`).

### K05001 Redeclaration

- **Trigger**:
  - For top-level `.kt` properties, `package_top_level_redeclarations`
    groups every property in the same compilation scope and package that
    isn't hidden by `(simple name, signature key)`, where the signature
    key canonicalizes the extension receiver and the `context(...)`
    parameter types after typealias expansion. A declaration is reported
    in its own file when another declaration in the same bucket is
    visible there (same file or non-`private`) and the two do not form
    an `expect`/`actual` pair (`REQ-5801`).
  - A top-level property without an extension receiver also collides
    with each classifier of its name in the package, `typealias`es
    included. Context parameters and `DeprecationLevel.HIDDEN` don't
    separate the two. The property sees a classifier of any visibility
    in every file, and a classifier sees a `private` property of its own
    file alone. A classifier that collides with another classifier
    reports `K05002` only, while the property still reports `K05001`.
  - For member, local, and `.kts` properties, `KotlinRedeclarationCheck`
    buckets each declaration by its scope, simple name, and signature
    key with typealias expansion, and flags every property declaration
    of a bucket that holds more than one (`REQ-5801`). A `val` or `var`
    of a primary constructor and an `enum` entry are properties of their
    class. A constructor parameter without either keyword isn't.
  - In the same scopes a property without an extension receiver collides
    with a nested or local classifier of its name, a named companion
    object included, under the same rules as at the top level. The top
    level of a `.kts` script has no such collision, because its classes
    and its properties are in different scopes.
  - A local or `.kts` property spelled `_` declares no name and joins no
    bucket (`is_unnamed_property`). A class member spelled `_`, and a
    property named `` `_` `` in backticks, has that name. The entries of
    a destructuring declaration join no bucket.
  - The per-file buckets (`ScopeBuckets`), those of `K05002` and
    `K05003` included, compare names without backticks.
  - Functions are excluded because same-named functions are governed by
    overload resolution (`K05003`).
- **Hidden declarations**:
  - A property or function that `@Deprecated` hides gives its name up to
    another property or function (`REQ-5801`, `REQ-5803`). The level is
    the entry that the `level` argument names, through parentheses and
    through the imports of its file, so `DeprecationLevel.HIDDEN`
    imported under another name hides, and `DeprecationLevel.ERROR`
    imported as `HIDDEN` doesn't. An entry import affects bare names
    only; a qualified entry resolves its written qualifier.
    `@DeprecatedSinceKotlin` hides from its `hiddenSince` API version
    on.
  - Only an annotation without a use-site target, or with `all`, hides a
    property here. One with `property`, `get`, or `set`, and one on an
    accessor, hides it from the code that uses it and not from another
    declaration.
  - A hidden member gives its name up only when it and the other
    declaration are both effectively final. A member is effectively
    final when it is `private` or `final`, when its class can have no
    subclass, or when it isn't marked `open`, `abstract`, or `override`.
    An interface member is when it is `private`, and an `enum class` has
    subclasses in its entries.
  - The annotation has no effect on a local declaration or on a
    classifier.
- **Message**:
  `"Conflicting declarations: '{0}' is declared more than once in this scope. Rename or remove one declaration."`
- **Compiler ref**: `kotlinc` `REDECLARATION`.

### K05002 ClassifierRedeclaration

- **Trigger**:
  - For top-level `.kt` classifiers (`class`, `interface`, `object`, and
    `typealias`), `package_top_level_redeclarations` groups every
    classifier in the same compilation scope and package by simple name,
    regardless of visibility and deprecation, and reports each colliding
    classifier in its own file unless the only other declarations in the
    bucket form `expect`/`actual` pairs with it (`REQ-5802`).
  - For nested, local, and `.kts` classifiers,
    `KotlinClassifierRedeclarationCheck` buckets each `KT_CLASS_DECL`,
    `KT_OBJECT_DECL`, and `KT_TYPEALIAS_DECL` by its scope and simple
    name via `ScopeBuckets`, and flags every classifier declaration of a
    bucket that holds more than one (`REQ-5802`).
- **Message**:
  `"Redeclaration: '{0}' is already declared as a classifier in this scope. Rename one declaration."`
- **Compiler ref**: `kotlinc` `CLASSIFIER_REDECLARATION`.

### K05003 ConflictingOverloads

- **Trigger**: `KotlinConflictingOverloadsCheck` buckets each
  `KT_FUN_DECL` by its scope, simple name, and signature key via
  `ScopeBuckets`, and flags every function declaration of a bucket that
  holds more than one (`REQ-5803`). `overload_signature_key` builds the
  key from the number of the function's type parameters
  (`type_parameters_key`; their bounds don't count), the optional
  extension receiver (`KT_RECEIVER_TYPE`) and each parameter's `vararg`
  flag and resolved type, resolving named heads via
  `cx.resolve_type_ref_at` and recursing through type arguments while
  preserving nullability, arrays, and function types (`suspend`,
  receiver, parameter, and return types). Any function whose signature
  contains an unresolved type, type parameter, wildcard, or intersection
  type is excluded from comparison, and a hidden one gives its name up
  as a property does under `K05001`. Signatures are compared after
  lexical `typealias` expansion, including the argument and result types
  of function aliases. A declaration type parameter shadows an alias of
  the same name. Expanded alias bodies resolve their fully qualified
  class names independently of the use site, while substituted type
  arguments resolve in the use-site scope. Package and per-file callable
  checks share this canonicalization. JVM erasure and `@JvmName` do not
  enter this source-signature comparison. Distinct JVM names avoid
  backend method clashes without making identical Kotlin signatures
  overloadable.
- **Message**:
  `"Conflicting overloads: '{0}' has the same parameter types as another declaration in this scope. Change a parameter type, or remove one."`
- **Compiler ref**: `kotlinc` `CONFLICTING_OVERLOADS`.

### `quickfix` code actions

None of `K05001`–`K05003` offers a `quickfix` code action: resolving a
redeclaration or conflicting overload requires choosing which
declaration to rename, change, or delete, which has no single evident
edit.

### Conditions

Each named condition has a fixture that targets it (`REQ-9433`). The
kind states the branch, valid boundary, missing fact, classpath case,
recovery path, or language gate that the fixture checks (`REQ-3435`).

| Code     | Condition                                    | Kind         | What the fixture shows                                                                                                   |
| -------- | -------------------------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------ |
| `K05001` | `duplicate-top-level-property`               | `fires`      | two top-level properties of one name in the same file collide at both sites                                              |
| `K05001` | `duplicate-top-level-mutable-property`       | `fires`      | two top-level mutable properties of one name collide at both sites                                                       |
| `K05001` | `duplicate-member-property`                  | `fires`      | two member properties of one name in one class body collide                                                              |
| `K05001` | `cross-file-property`                        | `fires`      | two top-level properties of one name in different files of one package collide in the later file                         |
| `K05001` | `cross-file-property-reversed`               | `fires`      | two top-level properties of one name in different files of one package collide in the earlier file                       |
| `K05001` | `cross-file-private-collides-with-public`    | `fires`      | a `private` top-level property collides with a non-`private` property of the same name in another file of the package    |
| `K05001` | `same-receiver-property`                     | `fires`      | two extension properties on the same resolved receiver type collide at both sites                                        |
| `K05001` | `typealias-expanded-receiver`                | `fires`      | two top-level extension properties whose receivers match after typealias expansion collide across files                  |
| `K05001` | `typealias-expanded-context`                 | `fires`      | two top-level properties whose `context(...)` parameter types match after typealias expansion collide across files       |
| `K05001` | `member-scoped-typealias-receiver`           | `fires`      | two member extension properties whose receivers match through an enclosing class's `typealias` collide                   |
| `K05001` | `member-renamed-imported-typealias`          | `fires`      | two member extension properties where one receiver uses a renamed import of a nested `typealias` collide                 |
| `K05001` | `member-renamed-imported-typealias-distinct` | `near-miss`  | two member extension properties on renamed imports of nested `typealias`es with distinct targets do not collide          |
| `K05001` | `duplicate-local-property`                   | `fires`      | two local properties of one name in one block collide at both sites, with or without backticks                           |
| `K05001` | `unnamed-local-properties`                   | `near-miss`  | local properties spelled `_` do not collide                                                                              |
| `K05001` | `unnamed-script-properties`                  | `near-miss`  | script properties spelled `_` do not collide                                                                             |
| `K05001` | `underscore-member-property`                 | `fires`      | two class members spelled `_` keep that name and collide                                                                 |
| `K05001` | `script-top-level-property`                  | `fires`      | duplicate top-level properties inside a `.kts` script collide per file while ignoring `.kt` files of the same package    |
| `K05001` | `recovery-after-redeclaration`               | `recovery`   | code after a colliding top-level property continues to analyze cleanly and reports the fault once per site               |
| `K05001` | `distinct-packages`                          | `near-miss`  | top-level properties of the same name in different packages do not collide                                               |
| `K05001` | `distinct-modules`                           | `near-miss`  | top-level properties of the same name in different modules do not collide                                                |
| `K05001` | `cross-file-private-properties`              | `near-miss`  | two `private` top-level properties of one name in different files of one package do not collide                          |
| `K05001` | `public-ignores-other-file-private`          | `near-miss`  | a public top-level property does not collide with a `private` property of the same name in another file                  |
| `K05001` | `hidden-by-deprecation`                      | `near-miss`  | a property annotated `@Deprecated(..., level = DeprecationLevel.HIDDEN)` does not collide across files                   |
| `K05001` | `hidden-level-forms`                         | `near-miss`  | a hidden level in parentheses, by position or through a renamed import hides, and another entry does not                 |
| `K05001` | `hidden-use-site`                            | `fires`      | an annotation with the `property` or `get` target does not hide a property from its namesake                             |
| `K05001` | `hidden-open-member`                         | `fires`      | a hidden member that a class can override keeps its name, and a final one gives it up                                    |
| `K05001` | `property-and-classifier`                    | `fires`      | a property and a classifier of one name collide at both sites, an extension property and a function do not               |
| `K05001` | `cross-file-property-and-classifier`         | `fires`      | a `private` property collides with the class of another file, which does not see it                                      |
| `K05001` | `script-property-and-classifier`             | `near-miss`  | a property and a class at the top level of a script share a name, and members of its classes do not                      |
| `K05001` | `constructor-property-and-enum-entry`        | `fires`      | a primary-constructor property and an `enum` entry collide with a member property                                        |
| `K05001` | `expect-actual-pair`                         | `near-miss`  | an `expect`/`actual` top-level property pair in one package and compilation scope is excluded from `K05001`              |
| `K05001` | `distinct-receivers-and-contexts`            | `near-miss`  | properties of one name with distinct extension receivers or context parameters do not collide                            |
| `K05001` | `shadowed-typealias-in-class`                | `near-miss`  | a nested class shadowing a file-level `typealias` is not expanded to the alias's target in member receiver comparison    |
| `K05001` | `type-parameter-receiver`                    | `unknown`    | extension properties whose receiver contains an unresolvable type parameter stay silent rather than guessing a collision |
| `K05001` | -                                            | `gate`       | applies at every Kotlin language level; no version gate                                                                  |
| `K05001` | `binary-receiver-signature`                  | `binary`     | Extension receiver signatures resolve to the standard-library `Int` type and collide.                                    |
| `K05001` | `jdk-receiver-signature`                     | `binary`     | Extension properties whose receivers resolve to the same JDK `File` declaration collide.                                 |
| `K05001` | -                                            | `configured` | fixed `Error` severity; not configurable                                                                                 |
| `K05001` | -                                            | `suppressed` | fixed `Error` severity; not suppressible as a warning                                                                    |
| `K05001` | `distinct-property-names`                    | `near-miss`  | No redeclaration leaves the reference or declaration free of this diagnostic.                                            |
| `K05002` | `duplicate-class-and-typealias`              | `fires`      | a `class` and a `typealias` of one name in the same file collide at both sites                                           |
| `K05002` | `duplicate-top-level-class`                  | `fires`      | two top-level classes of one name in the same file collide at both sites                                                 |
| `K05002` | `duplicate-object-and-class`                 | `fires`      | an `object` and a `class` of one name in the same file collide at both sites                                             |
| `K05002` | `duplicate-nested-classifier`                | `fires`      | two nested classifiers of one name in one class body collide at both sites                                               |
| `K05002` | `quoted-nested-classifier`                   | `fires`      | two nested classifiers whose names differ only in backticks collide                                                      |
| `K05002` | `cross-file-class`                           | `fires`      | two top-level classes of one name in different files of one package collide                                              |
| `K05002` | `cross-file-typealias-and-class`             | `fires`      | a `typealias` in one file and a `class` in another file of one package report `K05002` on the `class`                    |
| `K05002` | `cross-file-class-and-typealias`             | `fires`      | a `class` in one file and a `typealias` in another file of one package report `K05002` on the `typealias`                |
| `K05002` | `script-top-level-classifier`                | `fires`      | duplicate top-level classifiers inside a `.kts` script collide per file while ignoring `.kt` files of the same package   |
| `K05002` | `recovery-after-redeclaration`               | `recovery`   | code after a colliding top-level classifier continues to analyze cleanly and reports the fault once per site             |
| `K05002` | `distinct-packages`                          | `near-miss`  | classifiers of the same name in different packages do not collide                                                        |
| `K05002` | `distinct-modules`                           | `near-miss`  | classifiers of the same name in different modules do not collide                                                         |
| `K05002` | `expect-actual-pair`                         | `near-miss`  | an `expect`/`actual` top-level classifier pair in one package and compilation scope is excluded from `K05002`            |
| `K05002` | -                                            | `unknown`    | classifier identity depends only on package and simple name, not resolved types                                          |
| `K05002` | -                                            | `gate`       | applies at every Kotlin language level; no version gate                                                                  |
| `K05002` | -                                            | `binary`     | redeclaration applies only to source declarations in the current compilation                                             |
| `K05002` | -                                            | `configured` | fixed `Error` severity; not configurable                                                                                 |
| `K05002` | -                                            | `suppressed` | fixed `Error` severity; not suppressible as a warning                                                                    |
| `K05003` | `same-params`                                | `fires`      | two top-level functions with the same name and resolved parameter types conflict                                         |
| `K05003` | `generic-and-nullable`                       | `fires`      | two functions with matching generic or nullable parameter types conflict                                                 |
| `K05003` | `in-class`                                   | `fires`      | two member functions in one class body with the same signature conflict                                                  |
| `K05003` | `quoted-member-overload`                     | `fires`      | two member functions whose names differ only in backticks conflict                                                       |
| `K05003` | `same-type-parameters`                       | `fires`      | two functions with the same type-parameter arity and parameter types conflict                                            |
| `K05003` | `bounds-alone-differ`                        | `fires`      | two functions whose type-parameter bounds alone differ conflict                                                          |
| `K05003` | `deeply-nested-generic-params`               | `fires`      | two functions with deeply nested resolved generic parameter types (>8 levels) still conflict                             |
| `K05003` | `hidden-level-forms`                         | `near-miss`  | a hidden level in parentheses or through a renamed import hides, and another entry does not                              |
| `K05003` | `hidden-open-member`                         | `fires`      | a hidden member that a class can override conflicts, and a final one gives its name up                                   |
| `K05003` | `function-type-nullability`                  | `near-miss`  | a nullable function type and one with a nullable result are distinct, and two nullable function types conflict           |
| `K05003` | `distinct-overloads`                         | `near-miss`  | functions with distinct parameter types, arity, nullability, or expanded function alias signatures do not conflict       |
| `K05003` | `function-receiver-signature-overloads`      | `near-miss`  | Distinct function alias receiver signatures remain distinct declarations and callable overloads.                         |
| `K05003` | -                                            | `gate`       | applies at every Kotlin language level; no version gate                                                                  |
| `K05003` | `binary-generic-signature`                   | `binary`     | Matching generic signatures read `List` from the Kotlin standard library.                                                |
| `K05003` | `binary-distinct-signatures`                 | `binary`     | Standard-library `Int` and `String` parameter types distinguish overloads.                                               |
| `K05003` | `jdk-parameter-signature`                    | `binary`     | Overloads whose resolved parameter types both name the JDK `Instant` class collide.                                      |
| `K05003` | -                                            | `configured` | fixed `Error` severity; not configurable                                                                                 |
| `K05003` | -                                            | `suppressed` | fixed `Error` severity; not suppressible as a warning                                                                    |
| `K05003` | `recovery-after-conflict`                    | `recovery`   | Other declarations after conflicting overloads remain analyzable.                                                        |
| `K05003` | `unknown-signature`                          | `unknown`    | An unresolved parameter type cannot establish a matching signature.                                                      |

## Failure paths

- Top-level `.kt` checks report every colliding declaration in its own
  file at its `KT_NAME` range, resolved via `DeclarationNodeTable` from
  its `FileAstId`; single-file member/local/script and overload checks
  report the declarations of each bucket at their `KT_NAME` ranges when
  the walk over the file ends.
- Under `SPC-1500`'s sound-subset policy, `K05001`–`K05003` prefer
  under-reporting over false positives on compiling Kotlin code:
  properties or functions with unresolved, type-parameter, wildcard, or
  intersection receiver/parameter types are skipped rather than
  compared.
