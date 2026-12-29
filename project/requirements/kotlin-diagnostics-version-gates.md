---
artifact: requirements
topic: kotlin-diagnostics-version-gates
revised: 2026-12-23
---

# Kotlin Diagnostics Version Gates requirements

## REQ-6851

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs,
  crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/SealedInterfaceBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/SealedInterfaceAtStable.kt]

When a Kotlin sealed interface appears while the target language version
is below 1.5, the syntax analysis MUST report K27001
SealedInterfaceBelowMinVersion.

## REQ-6852

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/ValueClassBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/ValueClassAtStable.kt]

When a Kotlin value class appears while the target language version is
below 1.5, the syntax analysis MUST report K27002
ValueClassBelowMinVersion.

## REQ-6853

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/FunInterfaceBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/FunInterfaceAtStable.kt]

When a Kotlin fun interface appears while the target language version is
below 1.4, the syntax analysis MUST report K27003
FunInterfaceBelowMinVersion.

## REQ-6854

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/DataObjectBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/DataObjectAtStable.kt]

When a Kotlin data object appears while the target language version is
below 1.9, the syntax analysis MUST report K27004
DataObjectBelowMinVersion.

## REQ-6855

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/WhenGuardBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/WhenGuardBelowMinVersion_early_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/WhenGuardBelowMinVersion_unguarded_when.kt,
  tests/diagnostics/kotlin/27-version-gates/WhenGuardBelowMinVersion_when_guard_without_opt_in.kt]

When a Kotlin when guard appears while the target language version is
below 2.2 and the file's Kotlin compiler options do not enable
`-Xwhen-guards`, the syntax analysis MUST report K27005
WhenGuardBelowMinVersion.

## REQ-6856

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_early_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_language_switch.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_legacy_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_legacy_receiver_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_named_context_parameters_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_named_parameter_on_receiver_flag.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_opt_in_2_2.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_ordinary_parameter.kt]

When a Kotlin context-receiver or context-parameter list appears while
the target language version is below 2.4, the syntax analysis MUST
report K27006 ContextReceiverBelowMinVersion unless the file's Kotlin
compiler options enable the corresponding opt-in flag
(`-Xcontext-parameters` or `-XXLanguage:+ContextParameters` for named or
anonymous parameters, or `-Xcontext-receivers` for legacy unnamed
context receivers).

## REQ-6857

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/DefinitelyNonNullTypeBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/DefinitelyNonNullTypeAtStable.kt]

When a Kotlin definitely non-nullable type appears while the target
language version is below 1.7, the syntax analysis MUST report K27007
DefinitelyNonNullTypeBelowMinVersion.

## REQ-6858

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/RangeUntilBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/RangeUntilAtStable.kt]

When the Kotlin range-until operator appears while the target language
version is below 1.8, the syntax analysis MUST report K27008
RangeUntilOperatorBelowMinVersion.

## REQ-6859

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion_early_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion_nested_type_alias_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion_top_level_type_alias.kt]

When a Kotlin typealias is declared inside a class, interface, or object
body while the target language version is below 2.3 and the file's
Kotlin compiler options do not enable `-Xnested-type-aliases`, the
syntax analysis MUST report K27009 NestedTypeAliasBelowMinVersion.

## REQ-6850

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_binary_inline.kt,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_early_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_inline_continue_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_local_loop_jumps.kt,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_unknown_target.kt]

When a Kotlin `break` or `continue` leaves an inline lambda to reach its
loop while the target language version is below 2.2, the flow analysis
MUST report K27013 BreakContinueInInlineLambdaBelowMinVersion unless the
file's Kotlin compiler options enable `-Xnon-local-break-continue`.

## REQ-6862

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/feature_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/TrailingCommaBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/TrailingCommaAtStable.kt,
  tests/diagnostics/kotlin/27-version-gates/TrailingCommaNearMiss.kt,
  tests/diagnostics/kotlin/27-version-gates/TrailingCommaContextBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/TrailingCommaContextAtStable.kt,
  tests/diagnostics/kotlin/27-version-gates/IndexTrailingComma.kt,
  tests/layers/cst/kotlin/IndexTrailingComma.kt]

When a Kotlin trailing comma appears before the closing delimiter of an
argument, parameter, type-argument, type-parameter, destructuring,
index, context, collection-literal, lambda-parameter, or
`when`-condition list while the target language version is below 1.4,
the syntax analysis MUST report K27010 TrailingCommaBelowMinVersion once
at the comma.

## REQ-6863

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/feature_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_early_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_multi_dollar_interpolation_below_2_2.kt,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_multi_dollar_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_ordinary_string.kt]

When a Kotlin string carries a multi-dollar interpolation prefix
(`$$"..."`) while the target language version is below 2.2 and the
file's Kotlin compiler options do not enable
`-Xmulti-dollar-interpolation`, the syntax analysis MUST report K27011
MultiDollarInterpolationBelowMinVersion once at the prefix.

## REQ-6877

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/JvmAnnotationInInterfaceCompanionBelowStable.kt,
  tests/diagnostics/kotlin/27-version-gates/JvmAnnotationInInterfaceCompanionAtStable.kt]

When `@JvmStatic` or `@JvmField` annotates a direct member of an
interface's companion object or an accessor of one of its properties,
including as any entry of a bracketed annotation list, while the target
language version is below 1.3, the syntax analysis MUST report K27012
JvmAnnotationInInterfaceCompanionBelowMinVersion once per annotation, at
the annotation entry.

## REQ-6957

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/feature_gates.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/27-version-gates/ExplicitBackingFieldBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/ExplicitBackingFieldBelowMinVersion_backing_field_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ExplicitBackingFieldBelowMinVersion_early_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ExplicitBackingFieldBelowMinVersion_implicit_field.kt]

When a Kotlin property declares an explicit backing field while the
target language version is below 2.4, the syntax analysis MUST report
K27014 ExplicitBackingFieldBelowMinVersion unless the file's Kotlin
compiler options enable `-Xexplicit-backing-fields`.

## REQ-6879

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/feature_gates.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/01-syntax/LocalTypeAliasOptIn.kt,
  tests/diagnostics/kotlin/27-version-gates/LocalTypeAliasNotEnabled_feature_enabled.kt,
  tests/diagnostics/kotlin/27-version-gates/LocalTypeAliasNotEnabled_local_type_alias_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/LocalTypeAliasNotEnabled_top_level_type_alias.kt]

When a Kotlin typealias is declared in a function, lambda, or
initializer block, the syntax analysis MUST report K27015
LocalTypeAliasNotEnabled unless the file's Kotlin compiler options
enable `-Xlocal-type-aliases`.

## REQ-6881

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/feature_gates.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/01-syntax/CollectionLiteralOptIn.kt,
  tests/diagnostics/kotlin/27-version-gates/CollectionLiteralNotEnabled_annotation_literal.kt,
  tests/diagnostics/kotlin/27-version-gates/CollectionLiteralNotEnabled_collection_literal_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/CollectionLiteralNotEnabled_feature_enabled.kt]

When a Kotlin collection literal appears outside an annotation argument
and an annotation class's parameter default, the syntax analysis MUST
report K27016 CollectionLiteralNotEnabled unless the file's Kotlin
compiler options enable `-Xcollection-literals`.

## REQ-6883

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/feature_gates.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/01-syntax/ContractClausesAreClean.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_body_contract.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_contract_clause_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_feature_enabled.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_no_contract_import.kt]

When a Kotlin function or accessor has a `contract [...]` clause in a
file that imports from `kotlin.contracts`, the syntax analysis MUST
report K27017 ContractSyntaxNotEnabled unless the file's Kotlin compiler
options enable the `ContractSyntaxV2` language feature.
