---
artifact: requirements
topic: kotlin-diagnostics-version-gates
revised: 2026-12-19
---

# Kotlin Diagnostics Version Gates requirements

## REQ-6851

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin sealed interface appears while the target language version is below 1.5, the syntax analysis MUST report K27001 SealedInterfaceBelowMinVersion.

## REQ-6852

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin value class appears while the target language version is below 1.5, the syntax analysis MUST report K27002 ValueClassBelowMinVersion.

## REQ-6853

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin fun interface appears while the target language version is below 1.4, the syntax analysis MUST report K27003 FunInterfaceBelowMinVersion.

## REQ-6854

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin data object appears while the target language version is below 1.9, the syntax analysis MUST report K27004 DataObjectBelowMinVersion.

## REQ-6855

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/WhenGuardBelowMinVersion.kt, tests/diagnostics/kotlin/27-version-gates/WhenGuardOptIn.kt]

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

When a Kotlin definitely non-nullable type appears while the target language version is below 1.7, the syntax analysis MUST report K27007 DefinitelyNonNullTypeBelowMinVersion.

## REQ-6858

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the Kotlin range-until operator appears while the target language version is below 1.8, the syntax analysis MUST report K27008 RangeUntilOperatorBelowMinVersion.

## REQ-6859

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs, crates/vlie-parser/src/analysis/kotlin/version_gates.rs, tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion.kt, tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasOptIn.kt]

When a Kotlin typealias is declared inside a class, interface, or object body while the target language version is below 2.3 and the file's Kotlin compiler options do not enable `-Xnested-type-aliases`, the syntax analysis MUST report K27009 NestedTypeAliasBelowMinVersion.
