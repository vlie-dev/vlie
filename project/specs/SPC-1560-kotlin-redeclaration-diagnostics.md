---
id: SPC-1560
artifact: spec
status: live
revised: 2026-12-28
states: [REQ-5801, REQ-5802, REQ-5803]
---

# Kotlin redeclaration and conflict diagnostics (theme 05)

## Status

| Field                | Value                                                                                       |
| -------------------- | ------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented**                                                                             |
| Implemented codes    | **3** (`3 Error`, `0 Warning`, `0 Information`, `0 Hint`): `K05001`–`K05003`                |
| Reserved codes       | **0**                                                                                       |
| Emitting crate       | `vlie-analysis` (`crates/vlie-analysis/src/semantic/kotlin/redeclaration.rs`, `package.rs`) |

All 3 descriptors are declared in
`crates/vlie-common/src/diagnostics/kind.rs` with
`LevelRule::Fixed(Severity::Error)` and `Counterpart::Kotlinc`. Each
code has gold fixtures under
`tests/diagnostics/kotlin/05-redeclaration-and-conflicts/`.

## Scope

Theme `05` (`redeclaration-and-conflicts`) covers Kotlin declarations
that cannot coexist in one scope: duplicate property names, duplicate
classifier names, and functions with conflicting parameter-type
signatures. The whole-catalog contract lives in `SPC-1500`.

## Boundary

- Top-level `.kt` declarations for `K05001` and `K05002` are checked by
  the package-scoped Salsa query `package_top_level_redeclarations` in
  `crates/vlie-analysis/src/semantic/kotlin/redeclaration/package.rs`,
  keyed by `(compilation scope, dotted package)` and reading per-file
  `ItemTree` summaries (`file_top_level_summary`). Each colliding
  top-level declaration is reported in its own declaring file.
  `expect`/`actual` pairs are excluded from top-level redeclaration
  checks.
- Member-level, local, and Kotlin script (`.kts`) declarations for
  `K05001` and `K05002`, as well as all `K05003` checks, run as
  single-file semantic analysis checks in
  `crates/vlie-analysis/src/semantic/kotlin/redeclaration.rs` during
  `semantic_diagnostics`, with scopes keyed by the enclosing CST parent
  node's start offset (`node.parent.text_range.start`).
- Cross-file duplicate classifiers reached through a named import are
  reported by `K03007` (`SPC-1540`); cross-file function overloads are
  outside `K05003`'s single-file pass.
- `K05001`–`K05003` follow `SPC-1500`'s sound-subset policy: any
  declaration pair that cannot be soundly compared—including signatures
  with unresolved types, type parameters, wildcards, or intersection
  types (and, for `K05003`, unexpanded type aliases or JVM-erasure
  equivalences)—stays silent rather than guessing a collision.
- Diagnostics in this theme report at the colliding declaration's
  `KT_NAME` range without `relatedInformation` entries.

## Behaviour

Every code in this theme has `Error` severity and is emitted by semantic
analysis (`vlie-analysis`).

### K05001 Redeclaration

- **Trigger**:
  - For top-level `.kt` properties, `package_top_level_redeclarations`
    groups every non-synthetic, non-hidden property in the same
    compilation scope and package by `(simple name, signature key)`
    where the signature key canonicalizes extension receiver and
    `context(...)` parameter types after typealias expansion via
    `vlie_def::expand_type_alias`. A declaration is reported in its own
    file when another declaration in the same bucket is visible there
    (same file or non-`private`) and the two do not form an
    `expect`/`actual` pair (`REQ-5801`).
  - For member, local, and `.kts` properties, `KotlinRedeclarationCheck`
    visits `KT_PROPERTY_DECL` nodes in pre-order, bucketing by
    `(parent scope offset, simple name, signature key)` with typealias
    expansion, and flags every property declaration after the first in a
    bucket (`REQ-5801`).
  - A property annotated `@Deprecated(level = DeprecationLevel.HIDDEN)`
    is excluded. Functions are excluded because same-named functions are
    governed by overload resolution (`K05003`).
- **Message**:
  `"Conflicting declarations: '{0}' is declared more than once in this scope. Rename or remove one declaration."`
- **Compiler ref**: `kotlinc` `REDECLARATION`.

### K05002 ClassifierRedeclaration

- **Trigger**:
  - For top-level `.kt` classifiers (`class`, `interface`, `object`, and
    `typealias`), `package_top_level_redeclarations` groups every
    non-synthetic classifier in the same compilation scope and package
    by simple name, regardless of visibility, and reports each colliding
    classifier in its own file unless the only other declarations in the
    bucket form `expect`/`actual` pairs with it (`REQ-5802`).
  - For nested, local, and `.kts` classifiers,
    `KotlinClassifierRedeclarationCheck` visits `KT_CLASS_DECL`,
    `KT_OBJECT_DECL`, and `KT_TYPEALIAS_DECL` nodes in pre-order,
    bucketing by `(parent scope offset, simple name)` via
    `KotlinNameBucket`, and flags every classifier declaration after the
    first in a bucket (`REQ-5802`).
- **Message**:
  `"Redeclaration: '{0}' is already declared as a classifier in this scope. Rename one declaration."`
- **Compiler ref**: `kotlinc` `CLASSIFIER_REDECLARATION`.

### K05003 ConflictingOverloads

- **Trigger**: `KotlinConflictingOverloadsCheck` visits `KT_FUN_DECL`
  nodes in pre-order, bucketing by
  `(parent scope offset, simple name, signature key)`, and flags every
  function declaration after the first in a bucket (`REQ-5803`).
  `overload_signature_key` builds the key from the number of the
  function's type parameters (`type_parameters_key`; their bounds don't
  count), the optional extension receiver (`KT_RECEIVER_TYPE`) and each
  parameter's `vararg` flag and resolved type, resolving named heads via
  `cx.resolve_type_ref_at` and recursing through type arguments while
  preserving nullability, arrays, and function types (`suspend`,
  receiver, parameter, and return types). Any function whose signature
  contains an unresolved type, type parameter, wildcard, or intersection
  type is excluded from comparison, as is one annotated
  `@Deprecated(level = DeprecationLevel.HIDDEN)`, and signatures are
  compared without JVM erasure or `typealias` expansion.
- **Message**:
  `"Conflicting overloads: '{0}' has the same parameter types as another declaration in this scope. Change a parameter type, or remove one."`
- **Compiler ref**: `kotlinc` `CONFLICTING_OVERLOADS`.

## Failure paths

- Top-level `.kt` checks report every colliding declaration in its own
  file at its `KT_NAME` range, resolved via `DeclarationNodeTable` from
  its `FileAstId`; single-file member/local/script checks flag
  declarations after the first (`count >= 2`) at the duplicate's
  `KT_NAME` range and continue visiting the rest of the file.
- Under `SPC-1500`'s sound-subset policy, `K05001`–`K05003` prefer
  under-reporting over false positives on compiling Kotlin code:
  properties or functions with unresolved, type-parameter, wildcard, or
  intersection receiver/parameter types are skipped rather than
  compared.
