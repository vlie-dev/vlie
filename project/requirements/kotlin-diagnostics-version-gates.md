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
- tests: [crates/vlie-testsuite/tests/diagnostics.rs, crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/SealedInterfaceBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/SealedInterfaceAtStable.kt]

When a Kotlin sealed interface appears while the target language version is below 1.5, the syntax analysis MUST report K27001 SealedInterfaceBelowMinVersion.

## REQ-6852

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/ValueClassBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/ValueClassAtStable.kt]

When a Kotlin value class appears while the target language version is below 1.5, the syntax analysis MUST report K27002 ValueClassBelowMinVersion.

## REQ-6853

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/FunInterfaceBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/FunInterfaceAtStable.kt]

When a Kotlin fun interface appears while the target language version is below 1.4, the syntax analysis MUST report K27003 FunInterfaceBelowMinVersion.

## REQ-6854

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/DataObjectBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/DataObjectAtStable.kt]

When a Kotlin data object appears while the target language version is below 1.9, the syntax analysis MUST report K27004 DataObjectBelowMinVersion.

## REQ-6855

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/WhenGuardBelowMinVersion.kt, tests/diagnostics/kotlin/27-version-gates/WhenGuardOptIn.kt, tests/diagnostics/kotlin/27-version-gates/WhenGuardAtStable.kt]

When a Kotlin when guard appears while the target language version is below 2.2 and the file's Kotlin compiler options do not enable `-Xwhen-guards`, the syntax analysis MUST report K27005 WhenGuardBelowMinVersion.

## REQ-6856

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs, crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/ContextParametersBelowMinVersion.kt, tests/diagnostics/kotlin/27-version-gates/ContextParametersEarlyOptIn.kt, tests/diagnostics/kotlin/27-version-gates/ContextParametersLanguageSwitch.kt, tests/diagnostics/kotlin/27-version-gates/ContextParametersOptIn.kt, tests/diagnostics/kotlin/27-version-gates/ContextParametersStable.kt, tests/diagnostics/kotlin/27-version-gates/ContextReceiversDoNotAdmitNamed.kt, tests/diagnostics/kotlin/27-version-gates/ContextReceiversOptIn.kt]

When a Kotlin context-receiver or context-parameter list appears while the target language version is below 2.4, the syntax analysis MUST report K27006 ContextReceiverBelowMinVersion unless the file's Kotlin compiler options enable the corresponding opt-in flag (`-Xcontext-parameters` or `-XXLanguage:+ContextParameters` for named or anonymous parameters, or `-Xcontext-receivers` for legacy unnamed context receivers).

## REQ-6857

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/DefinitelyNonNullTypeBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/DefinitelyNonNullTypeAtStable.kt]

When a Kotlin definitely non-nullable type appears while the target language version is below 1.7, the syntax analysis MUST report K27007 DefinitelyNonNullTypeBelowMinVersion.

## REQ-6858

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/RangeUntilBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/RangeUntilAtStable.kt]

When the Kotlin range-until operator appears while the target language version is below 1.8, the syntax analysis MUST report K27008 RangeUntilOperatorBelowMinVersion.

## REQ-6859

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs, crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion.kt, tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasOptIn.kt, tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasAtStable.kt]

When a Kotlin typealias is declared inside a class, interface, or object body while the target language version is below 2.3 and the file's Kotlin compiler options do not enable `-Xnested-type-aliases`, the syntax analysis MUST report K27009 NestedTypeAliasBelowMinVersion.

## REQ-6862

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/TrailingCommaBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/TrailingCommaAtStable.kt, tests/diagnostics/kotlin/27-version-gates/TrailingCommaNearMiss.kt, tests/diagnostics/kotlin/27-version-gates/TrailingCommaContextBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/TrailingCommaContextAtStable.kt, tests/diagnostics/kotlin/27-version-gates/IndexTrailingComma.kt, tests/layers/cst/kotlin/IndexTrailingComma.kt]

When a Kotlin trailing comma appears before the closing delimiter of an argument, parameter, type-argument, type-parameter, destructuring, index, context, collection-literal, lambda-parameter, or `when`-condition list while the target language version is below 1.4, the syntax analysis MUST report K27010 TrailingCommaBelowMinVersion once at the comma.

## REQ-6863

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationAtStable.kt, tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationOptIn.kt]

When a Kotlin string carries a multi-dollar interpolation prefix (`$$"..."`) while the target language version is below 2.2 and the file's Kotlin compiler options do not enable `-Xmulti-dollar-interpolation`, the syntax analysis MUST report K27011 MultiDollarInterpolationBelowMinVersion once at the prefix.

## REQ-6877

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/JvmAnnotationInInterfaceCompanionBelowStable.kt, tests/diagnostics/kotlin/27-version-gates/JvmAnnotationInInterfaceCompanionAtStable.kt]

When `@JvmStatic` or `@JvmField` annotates a direct member of an interface's companion object or an accessor of one of its properties, including as any entry of a bracketed annotation list, while the target language version is below 1.3, the syntax analysis MUST report K27012 JvmAnnotationInInterfaceCompanionBelowMinVersion once per annotation, at the annotation entry.
