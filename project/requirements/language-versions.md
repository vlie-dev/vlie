---
artifact: requirements
topic: language-versions
revised: 2026-12-30
---

# Language Versions requirements

## REQ-1170

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-core-tests/tests/versions.rs]

Target language versions MUST be resolved per file, so modules of one
workspace can target different Java and Kotlin versions.

## REQ-1171

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-core-tests/tests/versions.rs]

When no version can be detected for a file, its target MUST default to
the latest supported version, Java 27 and Kotlin 2.5.

## REQ-1172

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-core-tests/tests/versions.rs]

A version gate MUST NOT change what the parser accepts; the parser
builds the same tree for a gated construct at every target version.

## REQ-1173

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/crates/vlie-core-tests/tests/versions.rs]

Vlie MUST NOT refuse to analyze a project that declares a language
version below the supported floor, Java 8 or Kotlin 2.0. It MUST analyze
a project that declares an older Kotlin version by the rules of 2.0 and
MUST NOT report that the version is too old. Vlie does not promise that
the result matches the compiler of the declared version.

## REQ-1174

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-core-tests/tests/versions.rs]

The syntax analysis MUST receive a target version resolved through the
project-model Salsa input for the file it checks, not a global constant.

## REQ-1175

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/old_kotlin_libraries.rs]

The oldest supported Kotlin language version MUST NOT limit the compiled
libraries Vlie reads. Class files, `@Metadata` annotations and
`.kotlin_module` files written by any Kotlin release from 1.0 on MUST be
read, and no reader may refuse or skip metadata because its version is
old.

## REQ-1176

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/gradle_public/kotlin_model.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/compilations.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/pom_models.rs,
  tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs,
  tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs]

The project model MUST record the version of the Kotlin compiler that
builds each module of a Gradle or Maven project, from the Kotlin plugin
of the build or the compiler version the build sets, and each Kotlin
compilation MUST carry it. Where the build doesn't state it, the version
MUST be unknown.

## REQ-1177

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-core-tests/tests/java_nullability.rs,
  tests/crates/vlie-core-tests/tests/kotlinc_changes.rs,
  tests/crates/vlie-inference-branch-coverage-tests/src/kotlin_domains.rs,
  tests/crates/vlie-inference-branch-coverage-tests/src/kotlin_subjects.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ConflictingModifiers_inline_value_before_compiler_2_1_20.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/DuplicateSuspendModifier_type_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_update_before_compiler_2_0_10.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_before_compiler_2_3.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_lambda_to_sealed_java_interface_before_compiler_2_5.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_types_of_declarations_in_compiler_2_0_10.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_types_of_expressions_before_compiler_2_0_20.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-unread-annotation_before_compiler_2_3_20.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatchBasedOnExplicitTypeArgumentsForJava_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_before_compiler_2_3.kt,
  tests/diagnostics/kotlin/12-nullability/ReceiverMutabilityMismatchBasedOnJavaAnnotations_before_compiler_2_3_20.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jakarta_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_java-scope-defaults_before_compiler_2_0_20.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_returned_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchWhenFlexibilityChanges_sam_constructor_before_compiler_2_0_20.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_inherited_default_before_compiler_2_1_20.kt,
  tests/diagnostics/kotlin/17-smart-casts/EqualityOfTypeParameter_before_compiler_2_4.kt,
  tests/diagnostics/kotlin/17-smart-casts/WhenSubjectAssignedInCondition_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_inlined_default_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_called_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_called_in_compiler_2_2.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/IllegalDeclarationInWhenSubject_destructuring_before_compiler_2_0_20.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/IllegalDeclarationInWhenSubject_variable_in_compiler_2_0_10.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/InitializerRequiredForDestructuringDeclaration_when_subject_in_compiler_2_0_10.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_approximated_statement_in_compiler_2_1_10.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_captured_statement_before_compiler_2_1_20.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_captured_statement_in_compiler_2_1_20.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_compound_statement_at_language_version_2_0.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_narrowed_class_statement_in_compiler_2_1_10.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_type_parameter_expression_in_compiler_2_1_10.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhen_type_parameter_statement_before_compiler_2_1_20.kt,
  tests/crates/vlie-inference-flow-attribution-tests/src/when_facts.rs]

A diagnostic that kotlinc reports from one of its releases on, at an
unchanged language version, MUST be withheld from a compilation with an
older compiler. It MUST be reported for that release and a newer one,
and for an unknown compiler unless every compiler that accepts the
language version is older.

## REQ-1980

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

`syntax_check_diagnostics` MUST evaluate each version gate against the
Java and Kotlin target versions resolved for the checked file, so
modules of one workspace with different targets each get their own
verdict.

## REQ-1994

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/AbstractStrictfp_release_8.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractStrictfp_release_17.java]

When a Java method combines `abstract` and `strictfp`, the syntax
analysis MUST report J02014 AbstractStrictfp at every target Java
version.

## REQ-6224

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/diagnostic_availability_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/kotlin_constant_concat_cost.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/kotlin_constant_evaluation.rs,
  tests/diagnostics/kotlin/15-annotations/IntrinsicConstantsAreClean.kt,
  tests/crates/vlie-core-tests/tests/versions.rs,
  tests/crates/vlie-gold-tests/tests/it/header.rs,
  tests/crates/vlie-gold-tests/tests/it/writer_and_decoding.rs,
  tests/crates/vlie-core-tests/tests/version.rs,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_release_26.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_release_27.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_release_26_negative.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_release_27_negative.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_release_26_selector.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_release_27_selector.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_release_26_selector_negative.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_release_27_selector_negative.java]

Vlie MUST support target language levels up to Java 27 and Kotlin 2.5
across lexing, parsing, version gates, semantic analysis, type
inference, and standard library/JDK metadata.

## REQ-7220

- class: functional
- status: approved
- revised: 2026-12-20
- verification: judgement
- verifier: person

Each language-version gate MUST set its default minimum version to the
release in which the gated construct became stable, not the release in
which it appeared as a preview or experimental feature. When a
compilation's resolved Kotlin compiler options (`KotlincOptions`)
explicitly enable a preview or experimental language feature flag that
`kotlinc` accepts (such as `-Xcontext-parameters`, `-Xwhen-guards`,
`-Xnested-type-aliases`, or `-Xcontext-receivers`), the corresponding
gate MUST admit that opt-in construct below the stable threshold.

## REQ-7221

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: judgement
- verifier: person
- tests: [tests/crates/vlie-core-tests/tests/versions.rs]

Each language-version gate's minimum version MUST be backed by a primary
source or a strong secondary source, such as an official release note or
a JEP number.

## REQ-7653

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When `_` is used as an unnamed variable or pattern on a Java target of
22 or later, the analyzer MUST NOT report it as an illegal identifier.

## REQ-7654

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Each gate threshold MUST equal the reference compiler's own threshold:
javac `Source.java` `Feature.minLevel` for Java and
`LanguageFeature.sinceVersion` for Kotlin.

## REQ-7655

- class: functional
- status: approved
- revised: 2026-12-20
- verification: static

A Kotlin feature whose `sinceVersion` is null, such as
`ContextReceivers`, `LocalTypeAliases`, or `FullValueClasses`, MUST NOT
receive a version gate of its own; a syntax shape it shares with a
stable feature is gated by default at that feature's `sinceVersion`—as
`KT_CONTEXT_RECEIVER_LIST` is gated at Kotlin 2.4 for
`ContextParameters`—unless `KotlincOptions` explicitly enables
`-Xcontext-parameters` (for named or anonymous context parameters) or
`-Xcontext-receivers` (for legacy unnamed context receivers).
