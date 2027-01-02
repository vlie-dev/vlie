---
id: SPC-0180
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1170,
    REQ-1171,
    REQ-1172,
    REQ-1173,
    REQ-1174,
    REQ-1175,
    REQ-1176,
    REQ-1177,
    REQ-6252,
    REQ-7220,
    REQ-7221,
    REQ-7654,
    REQ-8169,
    REQ-6224,
  ]
---

# Target language versions and version gating

## Status

| Field                | Value                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | Live                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Owning crates        | `vlie-core` (`version.rs`, `kotlin_features.rs`, `kotlinc_changes.rs`), `vlie-salsa` (`inputs.rs`, `lib.rs`), `vlie-workspace` (`bootstrap/model.rs`, `bootstrap/synced.rs`, `config.rs`), `vlie-syntax-check-java` (`version_gates.rs`, `var.rs`, `modifier.rs`), `vlie-syntax-check-kotlin` (`version_gates.rs`, `syntax_shape.rs`), `vlie-analysis-hir-java` (`java/version_gates.rs`), `vlie-analysis-modules` (`module_graph/diagnostics.rs`) |

## Scope

This specification defines the Java and Kotlin language versions Vlie
models, how target versions and preview/compiler settings resolve per
file and per compilation, and how syntax and semantic version gates
enforce release thresholds (`J27NNN`, `K27NNN`, and version-conditional
checks). Diagnostic descriptors live in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`, and `.vlie.toml`
parsing is specified in SPC-0770.

## Boundary

### Supported version range (`crates/base/vlie-core/src/version.rs`)

| Language | Floor                      | Default and latest                           | Gate thresholds in code                                                                            |
| -------- | -------------------------- | -------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| Java     | 8 (`JavaVersion::MIN`)     | 27, latest supported (`JavaVersion::LATEST`) | 9, 10 (restricted `var`), 11, 14, 15, 16, 17 (`strictfp` lint), 21, 22, 25, preview-only (JEP 530) |
| Kotlin   | 2.0 (`KotlinVersion::MIN`) | 2.5, latest stable (`KotlinVersion::LATEST`) | 2.2, 2.3, 2.4, 2.5                                                                                 |

`JavaVersion::MIN` (8) and `KotlinVersion::MIN` (2.0) are the oldest
supported versions, as the
[reference compilers](SPC-0790-gold-test-harness.md#reference-compilers)
section states, not hard rejects: a project targeting an older release
still opens and is analyzed (REQ-1173). Whenever `JavaVersion::LATEST`
or `KotlinVersion::LATEST` advances, gates sitting at `LATEST` must be
re-checked for newly eligible features.

A `KotlinVersion` never holds a version below 2.0. `KotlinVersion::new`,
through which every declared version is read (`.vlie.toml`, build
scripts, synced build models, `-language-version` and `-api-version`),
raises an older one to 2.0, so no consumer checks for it and no
diagnostic reports that a version is too old. A project that declares an
older version is analyzed by the rules of 2.0, and the result isn't
promised to match the compiler of the declared version.

The floor applies to the language version of the analyzed sources only.
Compiled libraries are read whatever Kotlin release built them, from 1.0
on: class files, `@Metadata` annotations and `.kotlin_module` files
(REQ-1175).

### `TargetVersions`

`JavaVersion`, `KotlinVersion`, `KotlinCompilerVersion`,
`KotlinFeatures`, and `TargetVersions` live in `vlie-core` so
`vlie-sync-dispatch`, `vlie-salsa`, `vlie-workspace`,
`vlie-parse-queries`, and `vlie-analysis` share them without a crate
dependency cycle. `vlie_core::TargetVersions` carries eight per-file
fields (defaulting to Java 27, Kotlin 2.5, preview off, compiler JDK 27,
no Kotlin language-feature overrides, and an unknown Kotlin compiler):

- `java: JavaVersion` — target Java language level (`--release` else
  `-source`).
- `kotlin: KotlinVersion` — target Kotlin language level
  (`major.minor`), extracted from `kotlin_language_version` or
  `kotlin_version` (including 3-part SemVer releases such as `"2.1.20"`
  or `"2.1.0-RC"`) via `KotlinVersion::of_release`.
- `java_preview: bool` — whether `--enable-preview` is active.
- `java_force_preview: bool` — whether `-XDforcePreview` treats every
  feature as a preview.
- `java_release: bool` — whether `java` came from `--release` (which
  also restricts the platform API via `ct.sym`, REQ-9773) rather than
  `-source` alone.
- `java_compiler: JavaVersion` — feature version of the compiling JDK
  (`max_class_major = java_compiler + 44`), populated per compilation in
  workspace bootstrap from the compilation's toolchain JDK
  (`java_home`'s `release` file, read by `jdk_feature_version`: the
  first number of `JAVA_VERSION`, or the second after `1.`, whatever
  early-access, build or vendor suffix follows, as in `"26-ea+12"`,
  `"17.0.9-graal"` and `"1.8.0_402"`), defaulting to the detected JDK's
  feature version (falling back to `JavaVersion::LATEST`), and preserved
  across `.vlie.toml` `[project]` overrides (`apply_language_versions`).
  `java_compiler` determines the class-file version ceiling and the
  compiler minimum for source and target checks (SPC-1833), as well as
  the release in which preview language features may be enabled. An
  unpinned legacy build's compatibility level leaves the class-file
  ceiling intact. Java typing rules follow javac 27.
- `vlie_core::kotlinc_arguments` splits every kotlinc command line, for
  these fields and for `KotlincOptions` alike: an argument that takes a
  value has it after `=` or as the next word, whatever that word is, and
  a `--` in the place of an argument ends the arguments. The internal
  feature switch consumes the entire signed name after `:` or in the
  next word, including any malformed `=` suffix.
- `kotlin_features: KotlinFeatures` — a `Copy` bit set of Kotlin
  language features turned on or off by name (parsed from `kotlinc`'s
  `-XXLanguage:+Feature` / `-XXLanguage:-Feature` or the two-word
  `-XXLanguage +Feature` / `-XXLanguage -Feature` compiler arguments via
  `KotlinFeatures::from_compiler_args`; a named switch beats
  `-progressive` and the feature's opt-in flag wherever they stand, and
  the last valid setting of each wins. Malformed feature names are
  ignored. The boolean `-progressive` accepts `=true` and `=false`,
  while feature opt-in switches are bare words; `-progressive` turns on
  each listed bug fix that has a default-on language version) or by a
  kotlinc opt-in flag (`-Xwhen-guards`,
  `-Xdata-flow-based-exhaustiveness`, `-Xnested-type-aliases`,
  `-Xcontext-sensitive-resolution`, `-Xintrinsic-const-evaluation`,
  `-Xcontext-parameters`, `-Xcontext-receivers`,
  `-Xmulti-dollar-interpolation`, `-Xnon-local-break-continue`,
  `-Xexplicit-backing-fields`, `-Xname-based-destructuring` (requiring
  `only-syntax`, `name-mismatch`, or `complete` after `=` or in the next
  word), `-Xlocal-type-aliases`, `-Xcollection-literals`), for the
  features listed in `KOTLIN_FEATURES`: the bug fixes
  `ForbidParenthesizedLhsInAssignments`,
  `ForbidGetSetValueWithTooManyParameters` (default from 2.4),
  `ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects` (default from
  2.5),
  `ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces`
  and `ProhibitNothingAsCatchParameter` (both default from 2.1), the
  behavior change `DontMakeExplicitNullableJavaTypeArgumentsFlexible`
  (default from 2.4), which `-progressive` leaves off as kotlinc does,
  and the language features `WhenGuards` (default from 2.2),
  `DataFlowBasedExhaustiveness` (2.3), `NestedTypeAliases` (2.3),
  `ContextParameters` (2.4), `ContextReceivers` (never on by default),
  `MultiDollarInterpolation` (2.2), `BreakContinueInInlineLambdas`
  (2.2), `AllowReturnInExpressionBodyWithExplicitType` (2.3),
  `ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases` (2.5),
  `ExplicitBackingFields` (2.4), `IntrinsicConstEvaluation` (2.5),
  `UnstableSmartcastOnDelegatedProperties` (2.3, a bug fix),
  `NameBasedDestructuring` (2.5), and the experimental
  `LocalTypeAliases`, `CollectionLiterals`, `ContractSyntaxV2` and
  `ContextSensitiveResolutionUsingExpectedType`, which no released
  version turns on. The set is preserved across `.vlie.toml` `[project]`
  overrides (`apply_language_versions`).
  `TargetVersions::kotlin_feature_enabled(feature)` returns `true` when
  the feature is explicitly enabled or on by default from a version at
  most `kotlin` and not explicitly disabled, driving `LevelRule::Gated`
  diagnostic levels via `vlie_salsa::diagnostic_level` (`SPC-0230`).
- `kotlin_compiler: Option<KotlinCompilerVersion>` — the version of the
  kotlinc that builds the file, with its patch number and whether it is
  a pre-release, or `None` where the build doesn't state it. It says
  which compiler runs, while `kotlin` says which language version that
  compiler applies, and it isn't raised to the oldest supported version
  (REQ-1176).

## Behaviour

A compilation view uses its parsed Kotlin invocation for language
version and feature switches. When the invocation omits a language
level, bootstrap consults the module compiler settings. Maven supplies
Kotlin plugin and configuration values from the effective POM, and the
`kotlin.compiler.languageVersion` and `kotlin.compiler.apiVersion`
properties stand in for a plugin configuration that omits them.

### Per-file and per-compilation version resolution

Target versions resolve per `FileId` (and per compilation view when a
physical file participates in multiple compilations) through the
`LanguageVersions` Salsa input (REQ-1170, REQ-1174):

```mermaid
flowchart TD
 P[".vlie/project.json (per-compilation / module release, source, preview, toolchain)"] --> B["vlie-workspace::apply_workspace_scan"]
 C["vlie-sync-dispatch::detect_project (convention regex scan)"] --> B
 B --> T["vlie-workspace::apply_language_versions (.vlie.toml [project] replaces default only)"]
 T --> LV["vlie_salsa::LanguageVersions (BTreeMap<FileId, TargetVersions> + default)"]
 LV --> R["vlie_salsa::resolve_target_versions(db, file_id)"]
 R --> S["vlie-parse-queries::syntax_check_diagnostics / vlie-analysis semantic & module checks"]
 R --> A["vlie_ide_code_actions::code_actions language level bounds (SPC-0370)"]
```

- **Default to `LATEST`**: When no version is detected for a file
  (including catch-all-only files), bootstrap records no per-file
  override so it inherits `LanguageVersions::default` — Java 27 and
  Kotlin 2.5 unless overridden by `.vlie.toml` `[project]` (REQ-1171,
  REQ-3311). The detected compiler version is retained across
  configuration reloads; the default compiler is the greater of that
  version and the resolved Java target. A build-declared target or
  pinned toolchain keeps its per-file override. Defaulting undetected
  files to `LATEST` rather than the floor avoids misfiring version gates
  on valid modern code, accepting that an undetected older project
  receives no version-gate diagnostics.
- **Incremental invalidation boundary**: Parsing is completely release-
  and preview-independent (green trees never depend on
  `TargetVersions`), so changing a module's release or `java_preview`
  flag reruns version gates without re-parsing. Because all per-file
  overrides live in one `LanguageVersions` Salsa input
  (`BTreeMap<FileId, TargetVersions>`), modifying one module's version
  invalidates version-reading queries across the workspace; split
  `LanguageVersions` into per-module inputs if profiling shows
  workspace-wide invalidation matters.
- **Restricted type identifiers**: `JavaVersion::restricts_type_name`
  tracks JLS 3.9 restricted type identifiers (`var` at 10, `yield` at
  14, `record` at 16, `sealed`/`permits` at 17); below those releases
  they remain ordinary identifiers.

### Java feature table and version gates

`run_parser`, `parse_java`, and `parse_kotlin`
(`crates/syntax/vlie-parse-queries/src/queries.rs:62-86`) deliberately
take no target version so every gated construct produces the identical
lossless CST at every target, preserving the resilience invariant that a
CST is always built; version gates only add diagnostics (REQ-1172).
Revisit version-independent parsing only if two releases of a language
give identical source text incompatible parses that one CST cannot
represent.

Every Java feature threshold lives once in `JAVA_FEATURES`
(`crates/base/vlie-core/src/version.rs`), matching `javac`'s
`Source.Feature` final release and preview windows (REQ-7220, REQ-7221,
REQ-7654). The primitive-pattern window is Java 23–27. Both
[JDK 26 `Source.Feature`](https://github.com/openjdk/jdk/blob/jdk-26%2B35/src/jdk.compiler/share/classes/com/sun/tools/javac/code/Source.java)
and
[JDK 27 `Source.Feature`](https://github.com/openjdk/jdk/blob/jdk-27%2B35/src/jdk.compiler/share/classes/com/sun/tools/javac/code/Source.java)
set `PRIMITIVE_PATTERNS` to `JDK23`, and their respective
[`Preview`](https://github.com/openjdk/jdk/blob/jdk-26%2B35/src/jdk.compiler/share/classes/com/sun/tools/javac/code/Preview.java)
[implementations](https://github.com/openjdk/jdk/blob/jdk-27%2B35/src/jdk.compiler/share/classes/com/sun/tools/javac/code/Preview.java)
classify it as preview. The other gated features retain their final
release and preview windows.

- **Preview semantics**: A feature in `FeatureStatus::Preview` at the
  compiling JDK's own release (or under `-XDforcePreview`) is allowed
  with `--enable-preview` (emitting `PreviewFeatureUse` warnings when
  `-XDforcePreview` is set) and reports `J27011 PreviewFeatureDisabled`
  when preview is off. At any other release, a preview window reports
  the feature's below-minimum-version code (matching `javac`).
  `JavaFeature::parsed_in` reports whether `javac`'s parser reads a
  feature's syntax under a file's `TargetVersions`: `true` when the
  feature is `FeatureStatus::Final`, or `FeatureStatus::Preview` at
  `versions.java == versions.java_compiler`, and `false` otherwise.
- **Once-per-file deduplication**: Matching `javac`, syntax gates emit
  at most once per `(code, feature_name)` per file, except features
  marked `every_use: true` (`StaticMembersOfInnerClasses`).

#### Java dedicated-code gates (`crates/syntax/vlie-syntax-check-java/src/version_gates.rs`)

| Code                | Diagnostic                                                                         | Feature                                                                                                                          | Final release (preview)           |
| ------------------- | ---------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- | --------------------------------- |
| `J27001`            | `TextBlockBelowMinVersion`                                                         | Text blocks and `\s` escape                                                                                                      | 15 (13–14)                        |
| `J27002`            | `RecordBelowMinVersion`                                                            | Records                                                                                                                          | 16 (14–15)                        |
| `J27003`            | `SealedClassBelowMinVersion`                                                       | `sealed` / `non-sealed` modifiers                                                                                                | 17 (15–16)                        |
| `J27004`            | `PatternMatchingInstanceofBelowMinVersion`                                         | Type patterns in `instanceof`                                                                                                    | 16 (14–15)                        |
| `J27005`            | `SwitchExpressionBelowMinVersion`                                                  | Switch expressions                                                                                                               | 14 (12–13)                        |
| `J27006`            | `PatternMatchingSwitchBelowMinVersion`                                             | Patterns in `switch` (syntax) and non-legacy switch selectors (HIR analysis, `vlie-analysis-hir-java/src/java/version_gates.rs`) | 21 (17–20)                        |
| `J27007`            | `RecordPatternsBelowMinVersion`                                                    | Record patterns in `instanceof` or `switch`                                                                                      | 21 (19–20)                        |
| `J27008` / `J27012` | `UnderscoreAsIdentifier` / `UnderscoreNotAllowed` (plus `JUnderscoreWithBrackets`) | `_` keyword (9+) and unnamed variables/patterns                                                                                  | 22 (21)                           |
| `J27009`            | `ModuleImportsBelowMinVersion`                                                     | `import module M;`                                                                                                               | 25 (23–24)                        |
| `J27010`            | `CompactSourceFileBelowMinVersion`                                                 | Implicitly declared classes / compact source files                                                                               | 25 (21–24)                        |
| `J27011`            | `PreviewFeatureDisabled`                                                           | Preview feature used without `--enable-preview`                                                                                  | compiling JDK / `-XDforcePreview` |
| `J27013` (JEP 530)  | `JPrimitivePatternsUnsupported`                                                    | Primitive types in `instanceof` / `switch` patterns                                                                              | Preview-only (23–27)              |

#### Java shared-code (`J27014 JFeatureBelowMinVersion`) gates

`FeatureGateCheck` (`vlie-syntax-check-java/src/version_gates.rs`) and
HIR-analysis file checks
(`vlie-analysis-hir-java/src/java/version_gates.rs`) enforce the
remaining `JAVA_FEATURES` rows:

- **Java 9**: `PrivateInterfaceMethods`, `PrivateSafeVarargs`,
  `DiamondWithAnonymousClass`, `TryResourceVariables`, `Modules` (plus
  `ImportDeprecationElided` marker).
- **Java 11**: `VarLambdaParameters`.
- **Java 14**: `SwitchMultipleCaseLabels`, `SwitchRules` (preview
  12–13).
- **Java 16**: `LocalTypeDeclarations` (preview 15),
  `StaticMembersOfInnerClasses` (preview 15, every use),
  `ReifiableTypesInstanceof` (preview 14–15, semantic check
  `JavaReifiableInstanceofTypeCheck`).
- **Java 21**: `CaseNull` (preview 17–20),
  `UnconditionalInstanceofPattern` (semantic check
  `JavaUnconditionalInstanceofPatternCheck`).
- **Java 25**: `FlexibleConstructorBodies` (preview 22–24),
  `JavaBaseTransitive` (preview 24).

#### Java theme 27 warnings, legacy keywords, and preview APIs (`J27015`–`J27024`)

Theme 27 also includes version-sensitive warnings and preview-API checks
registered in `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`:

- **Forward-compatibility warnings**:
  `J27015 RestrictedTypeNameBelowRelease`,
  `J27016 FutureRestrictedTypeName`,
  `J27017 UnderscoreIdentifierBelowRelease9`,
  `J27018 FutureYieldStatement`, and `J27023 RestrictedTypeReference`.
- **Legacy keyword errors**: `J27020 JAssertAsIdentifier` (Java 1.4+)
  and `J27021 JEnumAsIdentifier` (Java 5+).
- **Preview API and lint diagnostics**: `J27019 PreviewApiDisabled`,
  `J27022 PreviewFeatureUse` (`-Xlint:preview`), and
  `J27024 PreviewApiReflectiveUse` (`-Xlint:preview`).

### Kotlin version gates (`crates/syntax/vlie-syntax-check-kotlin/src/version_gates.rs` and `feature_gates.rs`)

| Code     | Diagnostic                                   | Fires when target is                            | Notes                                                                                      |
| -------- | -------------------------------------------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `K27005` | `WhenGuardBelowMinVersion`                   | Kotlin < 2.2, no `-Xwhen-guards`                | `KT_WHEN_GUARD`                                                                            |
| `K27009` | `NestedTypeAliasBelowMinVersion`             | Kotlin < 2.3, no `-Xnested-type-aliases`        | `KT_TYPEALIAS_DECL` with parent `KT_CLASS_BODY`                                            |
| `K27006` | `ContextReceiverBelowMinVersion`             | Kotlin < 2.4, no matching opt-in                | `KT_CONTEXT_RECEIVER_LIST` (REQ-6856)                                                      |
| `K27011` | `MultiDollarInterpolationBelowMinVersion`    | Kotlin < 2.2, no `-Xmulti-dollar-interpolation` | `INTERPOLATION_PREFIX` (`$$"..."`, REQ-6863)                                               |
| `K27013` | `BreakContinueInInlineLambdaBelowMinVersion` | Kotlin < 2.2, no `-Xnon-local-break-continue`   | a jump that crosses only inline lambdas, reported by `vlie-cfg-queries` (REQ-6850)         |
| `K27014` | `ExplicitBackingFieldBelowMinVersion`        | Kotlin < 2.4, no `-Xexplicit-backing-fields`    | `KT_BACKING_FIELD` (REQ-6957)                                                              |
| `K27015` | `LocalTypeAliasNotEnabled`                   | no `-Xlocal-type-aliases`                       | `KT_TYPEALIAS_DECL` in a body (REQ-6879)                                                   |
| `K27016` | `CollectionLiteralNotEnabled`                | no `-Xcollection-literals`                      | `KT_COLLECTION_LITERAL_EXPR` outside an annotation (REQ-6881)                              |
| `K27017` | `ContractSyntaxNotEnabled`                   | no `-XXLanguage:+ContractSyntaxV2`              | the `[...]` of a `contract` clause (REQ-6883)                                              |
| `K27018` | `NameBasedDestructuringBelowMinVersion`      | Kotlin < 2.5, no `-Xname-based-destructuring`   | full-form `(val x = y) = ...` and bracket-form `val [x, y] = ...` destructuring (REQ-8175) |

- **Stable-release gating and `K27006`**: Every Kotlin gate fires by
  default against the construct's stable release (REQ-7220, REQ-7221),
  and admits it earlier only under the compilation's explicit opt-in.
  For `K27006`, `KT_CONTEXT_RECEIVER_LIST` covers both unnamed context
  receivers (`context(Type)`, experimental since 1.6.20 and never
  stabilized, admitted under `-Xcontext-receivers`) and named context
  parameters (`context(name: Type)`, stable in 2.4 and admitted earlier
  under `-Xcontext-parameters`), so 2.4 is the default threshold.
- **Name-based destructuring**: The full form `(val x = y) = ...` and
  the bracket form `val [x, y] = ...`
  (`LanguageFeature::NameBasedDestructuring`, since Kotlin 2.5) are
  gated by `K27018` below Kotlin 2.5 unless `-Xname-based-destructuring`
  (`=only-syntax`, `=name-mismatch`, or `=complete`) or
  `-XXLanguage:+NameBasedDestructuring` enables the feature. The short
  form `val (name = a) = ...` has no stable version and stays ungated.

### Changes between Kotlin compiler releases

Two kotlinc releases can disagree on one source at one language version,
because a release also changes what no language version turns on.
`KotlincChange` (`crates/base/vlie-core/src/kotlinc_changes.rs`) lists
each such change that a diagnostic depends on, with the release it
starts at (`KotlincChange::since`). A check asks
`TargetVersions::kotlinc_has(change)`, and reports what only the change
makes an error or a warning when that is `true` (REQ-1177):

- A known compiler has the change when its version is at least the
  change's. A pre-release comes before the release it leads to.
- An unknown compiler counts as the newest one that accepts the language
  version (`KotlinVersion::refused_from`), so it has every change except
  one that starts at the release that refuses the language version.
  Release 2.5.0 refuses language versions 2.0 and 2.1.

`vlie_salsa::resolve_target_versions` takes the compiler version from
the Kotlin options of the file's compilation
(`KotlincOptions::compiler_version`), which bootstrap fills from the
module's `kotlin_version` (SPC-0160). `.vlie.toml` states a language
version alone, and a project without a synced model has an unknown
compiler.

| Since  | Change                             | What it reports                                                                                                                 |
| ------ | ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| 2.0.10 | `UpdateNeedsSetter`                | `K04003` for a compound assignment, `++` and `--`; `=` at every release                                                         |
| 2.0.20 | `DestructuringInWhenSubject`       | `K22005` for a destructured subject; for another variable at every release                                                      |
| 2.0.20 | `RedundantProjectionInAnyType`     | `K09018` in a type of an expression, receiver, bound or getter; in a declaration's type at every release                        |
| 2.0.20 | `SamConstructorResult`             | `K12017`                                                                                                                        |
| 2.0.20 | `JavaScopeDefaults`                | Every report that needs contradicting defaults of one Java scope to cancel, or `@NullUnmarked`                                  |
| 2.1.20 | `WhenOverCompoundType`             | `K22006` for a `when` statement over an intersection or a captured type, and over a type parameter from language version 2.1 on |
| 2.1.20 | `InlineValueConflict`              | `K02010` for `inline value`, below language version 2.5                                                                         |
| 2.1.20 | `SuperCallInheritedDefault`        | `K13012` for a default that the called override inherits; for its own at every release                                          |
| 2.2.0  | `RepeatedSuspendInType`            | `K02001`                                                                                                                        |
| 2.2.0  | `ReturnInInlinedDefault`           | `K19003` for a `return` in a lambda argument inside a parameter's default value                                                 |
| 2.2.0  | `CalledLocalIsRead`                | `K21001` for a local that is called; for another read at every release                                                          |
| 2.2.0  | `WhenSubjectAssignedInCondition`   | The end of a later condition's smart cast once a condition of the `when` assigned the subject, as in `K12004` (SPC-0560)        |
| 2.2.0  | `JakartaAnnotations`               | Every report of a `jakarta.annotation` annotation                                                                               |
| 2.2.0  | `JavaNullabilityOfReturnedValue`   | `K12013` for the value of a `return` statement or a lambda                                                                      |
| 2.2.0  | `ExplicitNullableJavaTypeArgument` | `K12016`                                                                                                                        |
| 2.3.0  | `RedundantNullable`                | `K12012`                                                                                                                        |
| 2.3.0  | `ContextSensitiveAmbiguity`        | `K06016`                                                                                                                        |
| 2.3.20 | `JavaMutabilityAnnotations`        | Every report of `@Unmodifiable` and `@UnmodifiableView`                                                                         |
| 2.3.20 | `VertxAnnotations`                 | Every report of `io.vertx.codegen.annotations.Nullable`                                                                         |
| 2.4.0  | `TypeParameterEquality`            | Errors that need the smart cast by `==` on a left operand of a type parameter's type (SPC-0560)                                 |
| 2.5.0  | `NoSamConversionToSealedJava`      | `K08001` and `K11003` for a lambda where a `sealed` Java interface is expected                                                  |

### Version conditions on other checks

- `J02001`–`J02003` (`VarCheck`, `vlie-syntax-check-java/src/var.rs`):
  Active only when `java_version.restricts_type_name("var")` (Java >=
  10); below 10, `var` is treated as an ordinary type name.
- `ModifierListCheck` reports `abstract strictfp` (`J02014`) and
  `native strictfp` (`J02009`) on methods at every Java release (JLS
  8.4.3).
- `JRedundantStrictfp` (`modifier.rs:286`): Default-enabled from Java 17
  via `vlie_salsa::check_enabled`.
- `JExtraneousSemicolon` vs `JExtraneousSemicolonBeforeImport`
  (`vlie-parse-queries/src/queries.rs:242-255`): Error from Java 21,
  warning below 21.
- `J25011 ImportModuleNotFound`, `J25012 ImportModuleDoesNotRead`,
  `J25045 ImportModuleDoesNotReadUnnamed`
  (`emit_module_import_diagnostics` in
  `vlie-analysis/src/module_graph/diagnostics.rs`): Run only at
  Java >= 25.
- `J25016 PackageInOtherModule` (`emit_package_in_other_module` in
  `module_graph/diagnostics.rs`): Runs only at Java >= 9.
- `K20002 ReturnInFunctionWithExpressionBody` (`syntax_shape.rs`):
  `AllowReturnInExpressionBodyWithExplicitType` enables returns in
  explicitly typed expression-body functions by default from Kotlin 2.3.
  Local-property initializer returns in such functions are admitted at
  every version. For an implicit return type, local-property returns
  become errors only when both that feature and
  `ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases` (default
  from 2.5) are enabled. Both features honor named compiler switches.
  Ordinary returns in implicitly typed expression bodies remain errors
  at every version (SPC-1710).
- `K14002 CompanionObjectInInvalidContext`: Ungated across all Kotlin
  versions (REQ-6252), because companion objects inside interfaces are
  legal at every version.

## Failure paths

- **Convention detection text scan**: `detect_versions`
  (`crates/workspace/vlie-project-model/src/detector.rs`) uses regex
  matching over Gradle/Maven build files, so a version assignment in a
  comment, inactive profile, or unrelated task can match, and unquoted
  Gradle `JavaVersion.VERSION_17` enums are not parsed (synced models
  avoid this).
- **Synced Kotlin version resolution**:
  `crates/workspace/vlie-workspace/src/bootstrap/synced.rs` resolves a
  synced file's `kotlin` target from the last valid `-language-version`
  in the `kotlin_compiler_args` of the file's compilation, else of its
  module (`KotlinVersion::from_compiler_args`), then
  `kotlin_language_version`, then `kotlin_version`, each read via
  `KotlinVersion::of_release` (supporting 2-part and 3-part SemVer
  release strings) and reads `kotlin_compiler_args` into
  `kotlin_features`.
- **Kotlin API version**: A Kotlin file's effective API version is the
  `-api-version` of its compilation's kotlinc invocation
  (`KotlincOptions::api_version`, which bootstrap fills from the
  module's `kotlin_api_version` when the arguments omit it), else its
  Kotlin language version (`TargetVersions::kotlin`), matching kotlinc's
  own default. `vlie_salsa::kotlin_api_version(db, file)` is the single
  function computing this value from tracked inputs, shared by Kotlin
  callable resolution (`SPC-0600`, `SPC-0720`), the standard-library
  checks that use `StdlibFn::offered_at` (`SPC-0250`) and the JDK method
  availability table's Kotlin gate (`TargetRelease`, `SPC-0250`). Kotlin
  syntax gates continue to read `TargetVersions::kotlin` and
  `KotlinFeatures` independently of `-api-version`.
- **Opt-in Kotlin version gates**: The theme-27 gates read the
  compilation's `KotlinFeatures` as well as its `KotlinVersion`, so a
  project passing `-Xwhen-guards`, `-Xnested-type-aliases`,
  `-Xmulti-dollar-interpolation`, `-Xcontext-parameters`,
  `-Xcontext-receivers`, `-Xexplicit-backing-fields`, or
  `-Xname-based-destructuring` (or the matching `-XXLanguage:+Feature`)
  in its kotlinc arguments gets no gate diagnostic for the opted-in
  construct; `-XXLanguage:+/-Feature` also governs `LevelRule::Gated`
  descriptors.
