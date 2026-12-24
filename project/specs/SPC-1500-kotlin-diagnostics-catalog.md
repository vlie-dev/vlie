---
id: SPC-1500
artifact: spec
status: live
revised: 2026-12-24
states:
  [REQ-7300, REQ-7710, REQ-3427, REQ-9716, REQ-9717, REQ-9721, REQ-9744]
---

# Kotlin diagnostics catalog

## Status

| Field                      | Value                                                                                                                                                                                                                                                                                                                                                                                                                     |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Declared codes (`kind.rs`) | **361** total (**343** `Error`, **17** `Warning`, **1** `Information`, **0** `Hint`): 357 in compiler-rule themes `00`–`24`, `27`, `29`, and `32` (including 3 declared kinds without emitters (`K00018`, `K00019`, and `K06005`) and 1 feature-gated `Warning => Error` descriptor `K01066`), 1 in advisory theme `46` (`K46001`), 1 in advisory theme `50` (`K50001`), and 2 in internal band `90` (`K90001`, `K90002`) |
| Populated themes           | 28 compiler-rule themes (`00`–`24`, `27`, `29`, `32`), advisory themes `46` (`K46001`) and `50` (`K50001`), and internal band `90` (`K90001`, `K90002`); compiler-rule themes `26` and `30` and advisory themes `40`–`45`, `47`–`48`, `51`–`54`, `60`–`61`, `63`–`64`, `70`–`73`, `80`, and `82`–`83` hold 0 built-in Kotlin codes                                                                                        |
| Emitting crates            | `vlie-common` (descriptor table and theme map), `vlie-parser`, `vlie-resolve`, `vlie-infer`, `vlie-cfg`, `vlie-analysis`                                                                                                                                                                                                                                                                                                  |

All 361 Kotlin descriptors are declared in `diagnostics!` in
`crates/vlie-common/src/diagnostics/kind.rs`. All 357 compiler-rule
descriptors carry `Counterpart::Kotlinc`, and 4 carry
`Counterpart::VlieOnly` (`K46001`, `K50001`, `K90001`, `K90002`). One
descriptor (`K01066` `KWrappedLhsInAssignment`) uses `LevelRule::Gated`
(`Warning => Error @ "ForbidParenthesizedLhsInAssignments"`), and the
other 360 use `LevelRule::Fixed`.

## Scope

The Kotlin diagnostics catalog defines the whole-catalog contract for
every Kotlin diagnostic Vlie emits, organized by user-toggleable subject
theme. Each populated theme has a child specification holding its
diagnostic cards. The shared code scheme and descriptor contract live in
`SPC-0780`, and runtime phase ownership lives in `SPC-0230`.

## Boundary

- Java (`J`) and Kotlin (`K`) diagnostics are disjoint sets; the same
  two-digit theme number `MM` denotes the same subject theme in both
  languages (`SPC-0780`).
- Each Kotlin theme specification is the source of truth for its theme's
  codes. Each built-in code is declared once in the `diagnostics!` table
  in `crates/vlie-common/src/diagnostics/kind.rs`, and each numbered
  theme is declared once in the `themes!` table in
  `crates/vlie-common/src/diagnostics/category.rs`.
- Themes `25` (`modules`), `28` (`documentation-comment-syntax`), `31`
  (`serialization-rules`), `33` (`compilation`), `49`
  (`exception-handling`), `62` (`discouraged-constructs`), `74`
  (`security`), and `81` (`platform-and-api-usage`) are Java-only in
  `category.rs` and carry no Kotlin codes.
- Themes `16` (`delegation`), `17` (`smart-casts`), `18`
  (`operators-and-conventions`), `26` (`expect-actual`), and `64`
  (`idiomatic-library-calls`) are Kotlin-only in `category.rs`.
- **Clean-room reference rule**: `kotlinc` serves only as an observable
  reference for program verdicts; Vlie implements its own semantic model
  without a JVM at analysis time (`REQ-7080`) and never copies compiler
  code.
- **Spec-vs-compiler exception rule**: A disagreement with `kotlinc` is
  a Vlie defect unless the compiler verdict contradicts the Kotlin
  language specification and users rely on the specification's reading,
  in which case that single condition is carved out into its own
  requirement (`REQ-7300`).
- **Cross-stage single-owner rule**: When two pipeline stages can detect
  the same Kotlin condition, one canonical card—ordinarily the earlier
  structural or syntax-analysis check—owns it and later stages stay
  silent so one root cause produces one diagnostic. Redundant
  later-stage twin cards and detectors are omitted (for example,
  `K02025` is owned solely as
  `InitializerRequiredForDestructuringDeclaration`). Ownership shifts or
  splits only if a condition proves soundly detectable solely at a later
  stage in some shapes so the structural check misses real cases, or if
  cross-stage suppression cannot be kept consistent without a single
  root cause firing two codes.
- **Sound-subset policy**: Across Kotlin diagnostic themes, whenever a
  check cannot decide a condition with certainty—such as an opaque or
  unresolved supertype, an unknown receiver type, an unresolved argument
  or signature, or an unknown module—it stays silent rather than risking
  a false positive on valid Kotlin code. This single catalog-wide policy
  avoids both per-check ad-hoc thresholds and reporting whenever a
  condition cannot be ruled out, which would produce false positives on
  valid Kotlin code (for example, through hidden inherited members or
  smart-cast values). A theme widens a sound subset only when shared
  semantic infrastructure (such as classpath member tables, module
  identity, constant evaluation, and full K2/HIR resolution) makes the
  skipped cases decidable and corpus comparison against `kotlinc` shows
  that closing those cases catches real errors while introducing zero
  false positives. Every code whose theme specification claims a sound
  subset must report zero false positives on the Kotlin corpus check.

## Behaviour

### Code format

- Kotlin codes use `K<MM><NNN>`, as in `K12002`. The two theme digits
  and three sequence digits stay fixed at assignment. The descriptor
  determines the current theme and level (`SPC-0780`).
- The final `NNN` sequence is assigned when a diagnostic is implemented
  and finalized. A theme specification card with a complete code (such
  as `K46001`) represents an implemented code; a card with the pending
  marker (such as `K12NNN`) carries no descriptor in `kind.rs` and no
  requirement.
- Kotlin `@Suppress` matches the Vlie code exactly and compares kotlinc
  names in the descriptor ignoring ASCII case when the diagnostic is
  configurable at the file's base level (`REQ-3427`, `SPC-0240`). A
  Vlie-only descriptor carries no kotlinc suppression name.

### Themes

Each numbered theme in `Category::ALL` holds either compiler rules
(`00`–`39`, mirroring `kotlinc` errors and warnings) or advice
(`40`–`89`, one subject per theme), never both. The `90`–`99` band
(`Category::Internal`, outside `Category::ALL`) holds Vlie's own
internal failure codes (`K90001`, `K90002`).

| `MM`      | Slug                                   | Theme                                | Kind          | Spec       | Implemented | Error   | Warning |
| --------- | -------------------------------------- | ------------------------------------ | ------------- | ---------- | ----------- | ------- | ------- |
| `00`      | `lexical`                              | Lexical                              | compiler rule | `SPC-1510` | 29          | 29      | 0       |
| `01`      | `syntax`                               | Syntax                               | compiler rule | `SPC-1520` | 73          | 72      | 1       |
| `02`      | `modifiers-and-declaration`            | Modifiers and declaration shape      | compiler rule | `SPC-1530` | 29          | 29      | 0       |
| `03`      | `imports-and-packages`                 | Imports and packages                 | compiler rule | `SPC-1540` | 7           | 6       | 1       |
| `04`      | `visibility-and-access`                | Visibility and access                | compiler rule | `SPC-1550` | 4           | 4       | 0       |
| `05`      | `redeclaration-and-conflicts`          | Redeclaration and conflicts          | compiler rule | `SPC-1560` | 3           | 3       | 0       |
| `06`      | `resolution`                           | Resolution                           | compiler rule | `SPC-1570` | 17          | 17      | 0       |
| `07`      | `context-and-receivers`                | Context and receivers                | compiler rule | `SPC-1580` | 5           | 5       | 0       |
| `08`      | `type-compatibility`                   | Type compatibility                   | compiler rule | `SPC-1590` | 1           | 1       | 0       |
| `09`      | `generics-and-type-arguments`          | Generics and type arguments          | compiler rule | `SPC-1600` | 18          | 17      | 1       |
| `10`      | `type-inference`                       | Type inference                       | compiler rule | `SPC-1610` | 9           | 9       | 0       |
| `11`      | `call-application`                     | Call application                     | compiler rule | `SPC-1620` | 10          | 9       | 1       |
| `12`      | `nullability`                          | Nullability                          | compiler rule | `SPC-1630` | 11          | 10      | 1       |
| `13`      | `overriding-and-inheritance`           | Overriding and inheritance           | compiler rule | `SPC-1640` | 19          | 19      | 0       |
| `14`      | `class-kind-semantics`                 | Class-kind semantics                 | compiler rule | `SPC-1650` | 37          | 37      | 0       |
| `15`      | `annotations`                          | Annotations                          | compiler rule | `SPC-1660` | 1           | 1       | 0       |
| `16`      | `delegation`                           | Delegation                           | compiler rule | `SPC-1670` | 17          | 17      | 0       |
| `17`      | `smart-casts`                          | Smart casts                          | compiler rule | `SPC-1680` | 7           | 7       | 0       |
| `18`      | `operators-and-conventions`            | Operators and conventions            | compiler rule | `SPC-1690` | 5           | 5       | 0       |
| `19`      | `control-flow-jumps`                   | Control-flow jumps                   | compiler rule | `SPC-1700` | 11          | 10      | 1       |
| `20`      | `reachability-and-returns`             | Reachability and returns             | compiler rule | `SPC-1710` | 3           | 2       | 1       |
| `21`      | `definite-assignment-and-finality`     | Definite assignment and finality     | compiler rule | `SPC-1720` | 3           | 3       | 0       |
| `22`      | `exhaustiveness`                       | Exhaustiveness                       | compiler rule | `SPC-1730` | 6           | 6       | 0       |
| `23`      | `exceptions`                           | Exceptions                           | compiler rule | `SPC-1740` | 1           | 1       | 0       |
| `24`      | `initialization-and-construction`      | Initialization and construction      | compiler rule | `SPC-1750` | 5           | 5       | 0       |
| `26`      | `expect-actual`                        | Multiplatform expect/actual          | compiler rule | —          | 0           | 0       | 0       |
| `27`      | `version-gates`                        | Language-version and feature gates   | compiler rule | `SPC-1780` | 17          | 17      | 0       |
| `29`      | `unused-and-redundant-code-warnings`   | Unused and redundant code warnings   | compiler rule | `SPC-1929` | 6           | 0       | 6       |
| `30`      | `deprecation-and-opt-in`               | Deprecation and opt-in               | compiler rule | —          | 0           | 0       | 0       |
| `32`      | `suspicious-construct-warnings`        | Suspicious construct warnings        | compiler rule | `SPC-1932` | 3           | 0       | 3       |
| `40`      | `equality-and-comparison`              | Equality and comparison              | advisory      | —          | 0           | 0       | 0       |
| `41`      | `numeric-pitfalls`                     | Numeric pitfalls                     | advisory      | —          | 0           | 0       | 0       |
| `42`      | `strings-formats-and-patterns`         | Strings, formats and patterns        | advisory      | —          | 0           | 0       | 0       |
| `43`      | `collections-arrays-and-optionals`     | Collections, arrays and optionals    | advisory      | —          | 0           | 0       | 0       |
| `44`      | `control-flow-and-conditions`          | Control flow and conditions          | advisory      | —          | 0           | 0       | 0       |
| `45`      | `ignored-results-and-api-misuse`       | Ignored results and API misuse       | advisory      | —          | 0           | 0       | 0       |
| `46`      | `nullness`                             | Nullness                             | advisory      | `SPC-1946` | 1           | 0       | 1       |
| `47`      | `shadowing-and-hiding`                 | Shadowing and hiding                 | advisory      | —          | 0           | 0       | 0       |
| `48`      | `inheritance-and-initialization-order` | Inheritance and initialization order | advisory      | —          | 0           | 0       | 0       |
| `50`      | `unused-code`                          | Unused code                          | advisory      | `SPC-1950` | 1           | 0       | 0       |
| `51`      | `redundant-declarations`               | Redundant declarations               | advisory      | —          | 0           | 0       | 0       |
| `52`      | `redundant-syntax-and-qualifiers`      | Redundant syntax and qualifiers      | advisory      | —          | 0           | 0       | 0       |
| `53`      | `simplifiable-expressions`             | Simplifiable expressions             | advisory      | —          | 0           | 0       | 0       |
| `54`      | `simplifiable-library-calls`           | Simplifiable library calls           | advisory      | —          | 0           | 0       | 0       |
| `60`      | `naming-conventions`                   | Naming conventions                   | advisory      | —          | 0           | 0       | 0       |
| `61`      | `formatting-and-declaration-style`     | Formatting and declaration style     | advisory      | —          | 0           | 0       | 0       |
| `63`      | `idiomatic-alternatives`               | Idiomatic alternatives               | advisory      | —          | 0           | 0       | 0       |
| `64`      | `idiomatic-library-calls`              | Idiomatic library calls              | advisory      | —          | 0           | 0       | 0       |
| `70`      | `performance`                          | Performance                          | advisory      | —          | 0           | 0       | 0       |
| `71`      | `concurrency`                          | Concurrency                          | advisory      | —          | 0           | 0       | 0       |
| `72`      | `resources`                            | Resources                            | advisory      | —          | 0           | 0       | 0       |
| `73`      | `serialization`                        | Serialization                        | advisory      | —          | 0           | 0       | 0       |
| `80`      | `legacy-api-migration`                 | Legacy API migration                 | advisory      | —          | 0           | 0       | 0       |
| `82`      | `documentation-comments`               | Documentation comments               | advisory      | —          | 0           | 0       | 0       |
| `83`      | `design`                               | Design                               | advisory      | —          | 0           | 0       | 0       |
| `90`      | — (`Category::Internal`)               | Internal Vlie failures               | internal      | `SPC-0230` | 2           | 2       | 0       |
| **Total** |                                        |                                      |               |            | **359**     | **342** | **17**  |

The ten default-on Kotlin warnings are `K01066`
(`KWrappedLhsInAssignment`, `WRAPPED_LHS_IN_ASSIGNMENT_WARNING` /
`WRAPPED_LHS_IN_ASSIGNMENT_ERROR`, gated
`Warning => Error @ "ForbidParenthesizedLhsInAssignments"`), `K03006`
(`KOperatorRenamedOnImport`, `OPERATOR_RENAMED_ON_IMPORT`), `K09018`
(`KRedundantProjection`, `REDUNDANT_PROJECTION`, `tag = Unnecessary`),
`K11010` (`KTailRecursionInTry`,
`TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED`), `K12012`
(`KNullableTypeMultiple`, `REDUNDANT_NULLABLE`, `tag = Unnecessary`),
`K19008` (`KDuplicateLabel`, `LABEL_NAME_CLASH`), `K20003`
(`KUnreachableCode`, `UNREACHABLE_CODE`, `tag = Unnecessary`), `K32001`
(`KDivisionByZero`, `DIVISION_BY_ZERO`), `K32003`
(`KTrimMarginBlankPrefix`, `TRIM_MARGIN_BLANK_PREFIX`), and `K46001`
(`KPlatformTypeCoercion`, `vlie_only`). The one Kotlin `Information`
diagnostic is `K50001` (`KUnusedImport`, `vlie_only`,
`tag = Unnecessary`, `SPC-1950`), on by default. The six default-off
theme-29 warnings (matching `kotlinc -Wextra`, each `tag = Unnecessary`)
are `K29001` (`KUnusedVariable`, `UNUSED_VARIABLE`), `K29002`
(`KVariableNeverRead`, `VARIABLE_NEVER_READ`), `K29003`
(`KAssignedValueIsNeverRead`, `ASSIGNED_VALUE_IS_NEVER_READ`), `K29004`
(`KVariableInitializerIsRedundant`,
`VARIABLE_INITIALIZER_IS_REDUNDANT`), `K29005`
(`KRedundantReturnUnitType`, `REDUNDANT_RETURN_UNIT_TYPE`), and `K29006`
(`KRedundantSetterParameterType`, `REDUNDANT_SETTER_PARAMETER_TYPE`).
`K32002` (`KEmptyRange`, `EMPTY_RANGE`) is off by default and matches
`kotlinc -Xuse-fir-experimental-checkers` (`SPC-1932`).

### Obsolete compiler names

The catalog allocates no code for an obsolete K1 factory name:
`IMPORT_FROM_SINGLETON`, `PACKAGE_OR_CLASSIFIER_REDECLARATION`,
`STAR_PROJECTION_NOT_ALLOWED`, `CONSTANT_EXPECTED_TYPE_MISMATCH`, the
`TYPE_INFERENCE_*` family, and `NON_EXHAUSTIVE_WHEN_STATEMENT`
(`REQ-7710`).

### Emission stages

Each card names the single stage that owns and emits it (`SPC-0230`):

- **Lexer (`vlie-parser`)**: `lexer_diagnostics` (composed into
  `syntax_diagnostics`).
- **Parser (`vlie-parser`)** publishes `diet_cst.errors` through
  `parser_diagnostics` and composes `full_cst.errors` into
  `syntax_diagnostics`.
- **Syntax analysis (`vlie-parser`)**: `syntax_check_diagnostics` over
  the CST (composed into `syntax_diagnostics`).
- **Import map (`vlie-resolve`)**: `resolution_diagnostics`, reading
  `file_import_map`.
- **Type inference (`vlie-infer`)**: `type_diagnostics`, covering
  per-body `inference`, implicit-return checks, type-parameter misuse,
  and member delegate checks.
- **Flow analysis (`vlie-cfg`)**: `file_flow_diagnostics` /
  `flow_diagnostics` over the CFG.
- **Semantic and HIR analysis (`vlie-analysis`)**:
  `semantic_diagnostics` over resolved declarations and
  `hir_diagnostics` for lowering diagnostics (such as `K90002` from
  `BodySourceMap::diagnostics`) and the `K32001`–`K32003` body checks.
- **Analysis driver (`vlie-analysis`)**: reports `K90001` for a panic
  caught at a diagnostic stage or unit boundary and marks the report
  partial.

## Failure paths

- Every stage recovers and continues: the lexer and parser never panic,
  and semantic failures yield absorbing poisons (`ERROR` CST nodes,
  `ResolvedName::Error`, `TypeKind::Error`) so one root cause produces
  one diagnostic while sibling constructs keep analyzing.
- **Undecidable semantic facts**: Under the catalog-wide sound-subset
  policy, Kotlin checks stay silent when a condition depends on an
  opaque or unresolved supertype, unknown receiver type, unresolved
  argument or signature, or unknown module rather than emitting a
  speculative diagnostic.
- **Floating-point range descriptors**: `K00018` and `K00019` have no
  emitter. Kotlin accepts valid floating-point literals that round to
  infinity or zero and representable subnormals (`SPC-1510`).
- **Defined-but-unemitted descriptor**: `K06005`
  (`KResolutionToClassifier`) is declared in
  `crates/vlie-common/src/diagnostics/kind.rs`, while a bare classifier
  in value position reports `K06009` (`SPC-1570`).
- **Pending-marker non-code entries**: Five pending-marker entries in
  child theme specifications carry no finalized code because each is
  realized under another code or unreachable: `K06NNN` `AmbiguousLabel`
  (realized as `K19008`), `K06NNN` `NotAFunctionLabel` (realized as
  `K19006`), `K06NNN` `MissingStdlibClass` (cannot occur because
  `kotlin-stdlib` is required for Kotlin analysis), and the umbrellas
  `K14NNN` `ObjectConstructorError` (realized by `K14005`, `K14031`,
  `K14035`) and `K14NNN` `SealedTypeError` (realized by `K14013`,
  `K14028`, `K14029`, `K14032`, `K14036`).
- An analysis panic in a Kotlin unit is isolated as `K90001`
  (`KInternalError`), and nesting beyond `vlie_common::depth::MAX_DEPTH`
  emits `K90002` (`KInternalLimit`) while preserving other diagnostics
  in the file (`SPC-0230`).
