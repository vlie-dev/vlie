---
artifact: requirements
topic: kotlin-diagnostics-version-gates
revised: 2026-12-29
---

# Kotlin Diagnostics Version Gates requirements

## REQ-6851

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt]

The syntax analysis MUST NOT report a sealed interface for the language
version of its file, because every supported version has the feature.
K27001 is retired and MUST NOT be reused.

## REQ-6852

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt]

The syntax analysis MUST NOT report a value class for the language
version of its file, because every supported version has the feature.
K27002 is retired and MUST NOT be reused.

## REQ-6853

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt]

The syntax analysis MUST NOT report a functional interface for the
language version of its file, because every supported version has the
feature. K27003 is retired and MUST NOT be reused.

## REQ-6854

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt]

The syntax analysis MUST NOT report a data object for the language
version of its file, because every supported version has the feature.
K27004 is retired and MUST NOT be reused.

## REQ-6855

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/version_gates.rs,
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
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/version_gates.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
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
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt]

The syntax analysis MUST NOT report a definitely non-nullable type for
the language version of its file, because every supported version has
the feature. K27007 is retired and MUST NOT be reused.

## REQ-6858

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt]

The syntax analysis MUST NOT report the range-until operator for the
language version of its file, because every supported version has the
feature. K27008 is retired and MUST NOT be reused.

## REQ-6859

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/version_gates.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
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
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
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
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt,
  tests/diagnostics/kotlin/27-version-gates/IndexTrailingComma.kt,
  tests/layers/cst/kotlin/IndexTrailingComma.kt]

The syntax analysis MUST NOT report a trailing comma for the language
version of its file, because every supported version has the feature.
K27010 is retired and MUST NOT be reused.

## REQ-6863

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/feature_gates.rs,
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
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/27-version-gates/DeclaredVersion14.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion19.kt,
  tests/diagnostics/kotlin/27-version-gates/DeclaredVersion20.kt]

The syntax analysis MUST NOT report `@JvmStatic` or `@JvmField` on a
member of an interface's companion object for the language version of
its file, because every supported version has the feature. K27012 is
retired and MUST NOT be reused.

## REQ-6957

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/feature_gates.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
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
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/feature_gates.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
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
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/feature_gates.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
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
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/feature_gates.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/01-syntax/ContractClausesAreClean.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_body_contract.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_commented_and_backticked_contract_import.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_commented_and_backticked_contract_import_enabled.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_contract_clause_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_feature_enabled.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_no_contract_import.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_non_contract_import_near_miss.kt]

When a Kotlin function or accessor has a `contract [...]` clause in a
file that imports from `kotlin.contracts`, the syntax analysis MUST
report K27017 ContractSyntaxNotEnabled unless the file's Kotlin compiler
options enable the `ContractSyntaxV2` language feature.
