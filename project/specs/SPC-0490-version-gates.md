---
id: SPC-0490
artifact: spec
status: live
revised: 2026-12-28
states:
  [
    REQ-1980,
    REQ-1994,
    REQ-6857,
    REQ-6858,
    REQ-6859,
    REQ-6862,
    REQ-6863,
    REQ-6877,
    REQ-6957,
    REQ-7220,
    REQ-7653,
    REQ-7655,
    REQ-8154,
    REQ-9414,
    REQ-8170,
    REQ-8175,
  ]
---

# Language-version gates in the CST validator

## Status

| Aspect         | Current state                                                                                                                                                                                                                                                                           |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | **Implemented** — `TargetVersions`, the 27-entry `JAVA_FEATURES` table, 9 Java version-gate checks (`J27001`–`J27014`), 5 Java restricted-identifier release checks (`J27015`–`J27018`), and 10 Kotlin version-gate checks (`K27001`–`K27018`, of which flow analysis reports `K27013`) |
| Owning crates  | `vlie-parser` (`crates/vlie-parser/src/analysis/java/version_gates.rs`, `restricted.rs`, `modifier.rs`, `analysis/kotlin/version_gates.rs`, `feature_gates.rs`), `vlie-cfg` (`kotlin_jumps.rs`), `vlie-common` (`crates/vlie-common/src/version.rs`)                                    |
| Related specs  | `SPC-0400` (parsing pipeline), `SPC-0480` (CST validator), `SPC-0180` (target language versions)                                                                                                                                                                                        |

## Scope

This specification covers CST validator checks whose verdict depends on
a file's resolved target Java or Kotlin version: the `J27NNN` and
`K27NNN` version-gate diagnostics, Java restricted-identifier release
warnings, and release-dependent conditions on other syntax checks. The
validator runner belongs to `SPC-0480`, and the supported release ranges
(Java 8–27, Kotlin 1.0–2.5) and project-model version resolution belong
to `SPC-0180`.

## Boundary

`vlie_common::TargetVersions`
(`crates/vlie-common/src/version.rs:470-491`) carries the resolved
compilation settings per file:

| Field                | Type            | Meaning                                                                                    |
| -------------------- | --------------- | ------------------------------------------------------------------------------------------ |
| `java`               | `JavaVersion`   | Target Java language level (`MIN = 8`, `LATEST = 27`, default `27`)                        |
| `kotlin`             | `KotlinVersion` | Target Kotlin language level (`MIN = 1.0`, `LATEST = 2.5`, default `2.5`)                  |
| `java_preview`       | `bool`          | Whether `--enable-preview` enables preview features of the compiling JDK’s feature version |
| `java_force_preview` | `bool`          | Whether `-XDforcePreview` treats final Java features as preview                            |
| `java_release`       | `bool`          | Whether `--release N` (rather than `-source N` alone) governs JDK API visibility           |
| `java_compiler`      | `JavaVersion`   | Compiling JDK feature version for preview gating and `max_class_major`                     |

- **Per-file version plumbing (`REQ-1980`, `REQ-8154`)**:
  `queries::syntax_check_diagnostics` resolves `TargetVersions` per file
  via `vlie_salsa::resolve_target_versions(db, file_id)` from the
  `LanguageVersions` Salsa input populated by workspace bootstrap,
  passing it into `run_enabled_checks` -> `SyntaxContext`
  (`java_version`, `java_preview`, `kotlin_version`, `target_versions`)
  so every check receives the per-file target through
  `visit_with_context`. Passing per-file resolved versions avoids
  forcing version-dependent checks to either fire unconditionally
  (causing false positives on valid modern code) or stay silent (missing
  diagnostics below a feature's minimum release). Different modules in
  one workspace can resolve to different versions; files without a
  detected version default to Java 27 and Kotlin 2.5 (`SPC-0180`).
  Revisit per-file validator version plumbing only if Vlie drops support
  for every language release below all gated thresholds (so no gate can
  vary) or if the project model cannot resolve target versions per file.
- **Incremental invalidation boundary**: Parsing is completely release-
  and preview-independent—green trees never depend on `TargetVersions`.
  Because `syntax_check_diagnostics` and `syntax_diagnostics` read
  `LanguageVersions` per file and module, changing one module's release
  or `java_preview` flag reruns only that module's version gates without
  re-parsing.
- **Words that are names below a release**: The parser reads such a word
  by its place alone. A field or a local variable of a type named
  `record` has the same tree at every release, and syntax analysis
  reports the type as `J01087` from Java 16 on and warns with `J27016`
  below. A method whose result type is named `record` is read as a
  record at every release (`SPC-0430`).
- **Script routing and Kotlin flags**: `builtin_syntax_checks`
  (`crates/vlie-parser/src/analysis/mod.rs`) returns the Kotlin checks
  for `Language::KotlinScript` as for `Language::Kotlin`, so `.kts`
  files run every CST version gate. `TargetVersions` models
  `--enable-preview` and `-XDforcePreview` for Java, and in
  `kotlin_features` the language features that `-XXLanguage:+Feature`,
  `-XXLanguage:-Feature`, `-progressive` and opt-in flags such as
  `-Xwhen-guards` turn on or off
  (`crates/vlie-common/src/kotlin_features.rs`).

## Behaviour

### Java feature table and preview gating

`JAVA_FEATURES` (`crates/vlie-common/src/version.rs:145-363`) is the
single table defining every gated `JavaFeature`'s finalizing `release`,
`preview` release window, diagnostic `code`, display `name`, and
`every_use` flag:

- `gate` / `gate_reported_at` (`analysis/java/version_gates.rs:40-105`)
  evaluates `feature.status_in(context.target_versions)` and suppresses
  duplicate reports of the same `(kind, feature_name)` within a file
  (matching `javac`'s once-per-file reporting, except
  `StaticMembersOfInnerClasses`, which reports each member):
- `FeatureStatus::Final`: accepted with no diagnostic.
- `FeatureStatus::Preview` at the compiling JDK’s feature version (or
  under `java_force_preview`): emits `J27011 JPreviewFeatureDisabled`
  when `java_preview` is `false`; accepts when `java_preview` is `true`,
  and emits `PreviewFeatureUse` on each use when `java_force_preview` is
  also `true`.
- `FeatureStatus::Absent`, or `FeatureStatus::Preview` at a release
  other than the compiling JDK’s feature version: emits the feature's
  below-minimum-version code (matching `javac`, which permits preview
  features only at its own latest release).

### Java version gates (`REQ-8170`, `REQ-9414`)

Dedicated `J27NNN` checks in
`crates/vlie-parser/src/analysis/java/version_gates.rs`:

| Code   | Name                                        | Trigger node / shape                                                                                                                                      | Final in | Preview in |
| ------ | ------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | ---------- |
| J27001 | `JTextBlockBelowMinVersion`                 | `LITERAL_EXPR` with `TEXT_BLOCK`, or `\s` escape in `STRING_LITERAL` / `CHAR_LITERAL`                                                                     | Java 15  | 13, 14     |
| J27002 | `JRecordBelowMinVersion`                    | `RECORD_DECL`                                                                                                                                             | Java 16  | 14, 15     |
| J27003 | `JSealedClassBelowMinVersion`               | `sealed` or `non-sealed` in `MODIFIER_LIST` of `CLASS_DECL` or `INTERFACE_DECL`                                                                           | Java 17  | 15, 16     |
| J27004 | `JPatternMatchingInstanceofBelowMinVersion` | `TYPE_PATTERN` with `NAME` directly under `INSTANCEOF_EXPR`                                                                                               | Java 16  | 14, 15     |
| J27005 | `JSwitchExpressionBelowMinVersion`          | `SWITCH_EXPR`                                                                                                                                             | Java 14  | 12, 13     |
| J27006 | `JPatternMatchingSwitchBelowMinVersion`     | `TYPE_PATTERN` with `NAME` owned by `SWITCH_CASE` or `SWITCH_RULE`                                                                                        | Java 21  | 17–20      |
| J27007 | `JRecordPatternsBelowMinVersion`            | Outermost `RECORD_PATTERN`                                                                                                                                | Java 21  | 19, 20     |
| J27008 | `JUnderscoreAsIdentifier`                   | `_` as identifier or unnamed declaration below Java 22 (Java 9–21; Java 8 allows it)                                                                      | Java 22  | 21         |
| J27009 | `JModuleImportsBelowMinVersion`             | `IMPORT_MODULE_DECL` (`import module M;`)                                                                                                                 | Java 25  | 23, 24     |
| J27010 | `JCompactSourceFileBelowMinVersion`         | Implicit top-level `CLASS_DECL` without `class` keyword or `NAME`, reported at its first top-level method, field, constructor, or initializer             | Java 25  | 21–24      |
| J27011 | `JPreviewFeatureDisabled`                   | Any `Preview` feature at the compiling JDK’s feature version (or `-XDforcePreview`) without `--enable-preview`                                            | —        | —          |
| J27012 | `JUnderscoreNotAllowed`                     | `_` at Java 22+ outside unnamed local/catch/lambda/pattern positions (`REQ-7653`; valid unnamed `_` is accepted; `_[]` reports `JUnderscoreWithBrackets`) | Java 22  | —          |
| J27013 | `JPrimitivePatternsUnsupported`             | Primitive `TYPE_PATTERN` outside a `RECORD_PATTERN` (JEP 530; preview through Java 27); type-dependent uses are gated in `vlie-analysis` (`SPC-1480`)     | Preview  | 23–27      |
| J27014 | `JFeatureBelowMinVersion`                   | Shared gate (`FeatureGateCheck`) for 13 syntax-checked `JAVA_FEATURES` entries below                                                                      | varies   | varies     |

Features gated by `FeatureGateCheck` (`J27014`):
`PrivateInterfaceMethods` (9), `PrivateSafeVarargs` (9),
`DiamondWithAnonymousClass` (9), `TryResourceVariables` (9), `Modules`
(9), `VarLambdaParameters` (11), `SwitchMultipleCaseLabels` (14),
`SwitchRules` (14), `LocalTypeDeclarations` (16),
`StaticMembersOfInnerClasses` (16; also reports `JModifierNotAllowed`
for `static` nested classes), `CaseNull` (21),
`FlexibleConstructorBodies` (25), and `JavaBaseTransitive` (25). Two
additional semantic entries (`ReifiableTypesInstanceof` 16,
`UnconditionalInstanceofPattern` 21) live in `JAVA_FEATURES` for later
stages.

Java restricted-identifier release warnings
(`crates/vlie-parser/src/analysis/java/restricted.rs`):

- `J27015` (`RestrictedTypeNameBelowRelease`): `var` as type name below
  Java 10, `yield` below Java 14.
- `J27016` (`FutureRestrictedTypeName`): `record` below Java 16,
  `sealed`/`permits` below Java 17.
- `J27017` (`UnderscoreIdentifierBelowRelease9`): `_` used as identifier
  at Java 8.
- `J27018` (`FutureYieldStatement`): unqualified `yield(...)` call below
  Java 14.

### Kotlin version gates (`REQ-7220`, `REQ-7655`, `REQ-8170`, `REQ-9414`)

Kotlin gates compare the resolved `KotlinVersion` against the feature's
stable `sinceVersion` (`REQ-7220`), and admit a construct below it when
the file's kotlinc arguments opt into the feature: `-Xwhen-guards`
(`WhenGuards`), `-Xnested-type-aliases` (`NestedTypeAliases`),
`-Xmulti-dollar-interpolation` (`MultiDollarInterpolation`),
`-Xcontext-parameters` for a context list naming its parameters
(`ContextParameters`), `-Xcontext-receivers` for a list of bare receiver
types (`ContextReceivers`), `-Xmulti-dollar-interpolation`,
`-Xnon-local-break-continue`, `-Xexplicit-backing-fields`,
`-Xname-based-destructuring` (`=only-syntax`, `=name-mismatch`,
`=complete`), `-Xlocal-type-aliases`, `-Xcollection-literals`, or
`-XXLanguage:+Feature` for any of them. A feature no released version
turns on (`LocalTypeAliases`, `CollectionLiterals`, `ContractSyntaxV2`)
is reported at every version until its flag or switch enables it. Shared
syntax shapes gate at the stable feature's release (for example,
`KT_CONTEXT_RECEIVER_LIST` gates at 2.4 for `ContextParameters`,
`REQ-7655`). Whenever `JavaVersion::LATEST` or `KotlinVersion::LATEST`
advances, gates sitting at `LATEST` are re-checked for newly eligible
features.

| Code   | Name                                                | Trigger node / shape                                                                                                                                          | Fires when target is                            | Req        |
| ------ | --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------- | ---------- |
| K27001 | `KSealedInterfaceBelowMinVersion`                   | `KT_CLASS_DECL` (interface, `sealed`)                                                                                                                         | Kotlin < 1.5                                    | `REQ-6851` |
| K27002 | `KValueClassBelowMinVersion`                        | `KT_CLASS_DECL` (`value`)                                                                                                                                     | Kotlin < 1.5                                    | `REQ-6852` |
| K27003 | `KFunInterfaceBelowMinVersion`                      | `KT_CLASS_DECL` (interface, `fun`)                                                                                                                            | Kotlin < 1.4                                    | `REQ-6853` |
| K27004 | `KDataObjectBelowMinVersion`                        | `KT_OBJECT_DECL` (`data`)                                                                                                                                     | Kotlin < 1.9                                    | `REQ-6854` |
| K27005 | `KWhenGuardBelowMinVersion`                         | `KT_WHEN_GUARD`                                                                                                                                               | Kotlin < 2.2, no `-Xwhen-guards`                | `REQ-6855` |
| K27006 | `KContextReceiverBelowMinVersion`                   | `KT_CONTEXT_RECEIVER_LIST`                                                                                                                                    | Kotlin < 2.4, no matching opt-in                | `REQ-6856` |
| K27007 | `KDefinitelyNonNullTypeBelowMinVersion`             | `KT_DEFINITELY_NON_NULL_TYPE`                                                                                                                                 | Kotlin < 1.7                                    | `REQ-6857` |
| K27008 | `KRangeUntilOperatorBelowMinVersion`                | `KT_RANGE_EXPR` with a `RANGE_UNTIL` token (`..<`)                                                                                                            | Kotlin < 1.8                                    | `REQ-6858` |
| K27009 | `KNestedTypeAliasBelowMinVersion`                   | `KT_TYPEALIAS_DECL` under `KT_CLASS_BODY`                                                                                                                     | Kotlin < 2.3, no `-Xnested-type-aliases`        | `REQ-6859` |
| K27010 | `KTrailingCommaBelowMinVersion`                     | trailing `COMMA` in a parameter, argument, type, destructuring, index, context, collection-literal, lambda, or `when`-condition list                          | Kotlin < 1.4                                    | `REQ-6862` |
| K27011 | `KMultiDollarInterpolationBelowMinVersion`          | `INTERPOLATION_PREFIX` under `KT_STRING_TEMPLATE_EXPR`                                                                                                        | Kotlin < 2.2, no `-Xmulti-dollar-interpolation` | `REQ-6863` |
| K27012 | `KJvmAnnotationInInterfaceCompanionBelowMinVersion` | `@JvmStatic` or `@JvmField` annotation (any entry of a bracketed list) on a direct member or property accessor of a companion object declared in an interface | Kotlin < 1.3                                    | `REQ-6877` |
| K27013 | `KBreakContinueInInlineLambdaBelowMinVersion`       | A jump that crosses only inline lambdas (`vlie-cfg`)                                                                                                          | Kotlin < 2.2, no `-Xnon-local-break-continue`   | `REQ-6850` |
| K27014 | `KExplicitBackingFieldBelowMinVersion`              | `KT_BACKING_FIELD`                                                                                                                                            | Kotlin < 2.4, no `-Xexplicit-backing-fields`    | `REQ-6957` |
| K27015 | `KLocalTypeAliasNotEnabled`                         | `KT_TYPEALIAS_DECL` in a body                                                                                                                                 | No `-Xlocal-type-aliases`                       | `REQ-6879` |
| K27016 | `KCollectionLiteralNotEnabled`                      | `KT_COLLECTION_LITERAL_EXPR` outside an annotation                                                                                                            | No `-Xcollection-literals`                      | `REQ-6881` |
| K27017 | `KContractSyntaxNotEnabled`                         | The `[...]` of a `contract` clause                                                                                                                            | No `-XXLanguage:+ContractSyntaxV2`              | `REQ-6883` |
| K27018 | `KNameBasedDestructuringBelowMinVersion`            | `KT_DESTRUCTURING_DECL` with `[` or parenthesized `val`/`var` components                                                                                      | Kotlin < 2.5, no `-Xname-based-destructuring`   | `REQ-8175` |

`CompanionObjectInInvalidContext` (`K14002`) has no version condition
and accepts companion objects inside interfaces at every Kotlin target
(`REQ-6252`).

### Release-dependent conditions on other checks

- `VarCheck` (`analysis/java/var.rs`) applies `J02001`–`J02003` from
  Java 10+ (`JavaVersion::restricts_type_name("var")`).
- `ModifierListCheck` reports `abstract strictfp` (`J02014`) and
  `native strictfp` (`J02009`) on methods at every Java release (JLS
  8.4.3).
- `RedundantStrictfp` (`analysis/java/modifier.rs:286-328`) is gated via
  `vlie_salsa::check_enabled`, defaulting to enabled from Java 17+.
- `queries::syntax_diagnostics` (`SPC-0470`) rewrites
  `JExtraneousSemicolon` to `JExtraneousSemicolonBeforeImport` below
  Java 21.

### Testing and fixture coverage (`REQ-9414`)

- **Boundary unit tests**: Every version-gated check carries unit tests
  on both sides of its version threshold using `check_java_with_version`
  and `check_kotlin_with_version`
  (`crates/vlie-parser/src/analysis/mod.rs:757-801`).
- **Gold fixtures**: Java version gates (`J27001`–`J27014`) carry gold
  fixtures under `tests/diagnostics/java/27-version-gates/` at both
  rejecting and accepting target levels. Kotlin version gates carry
  boundary unit tests in
  `crates/vlie-parser/src/analysis/kotlin/version_gates.rs` and
  `feature_gates.rs`, and gold fixtures under
  `tests/diagnostics/kotlin/27-version-gates/`, a rejecting and an
  accepting one for each of `K27001`–`K27014` and `K27018` (`SPC-1780`).
- **Default-target fixture rule**: Default-target fixtures run at the
  recorded javac’s feature version when a javac verdict is present,
  otherwise `JavaVersion::LATEST`, and `KotlinVersion::LATEST`.
- **Name-based destructuring**: the full form `(val x = y) = ...` and
  the bracket form `val [x, y] = ...`
  (`LanguageFeature::NameBasedDestructuring`, since Kotlin 2.5) are
  gated by `K27018` below Kotlin 2.5 unless `-Xname-based-destructuring`
  (`=only-syntax`, `=name-mismatch`, or `=complete`) or
  `-XXLanguage:+NameBasedDestructuring` enables the feature. The short
  form `val (name = a) = ...` (`EnableNameBasedDestructuringShortForm`)
  has no stable version and stays ungated.

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.
