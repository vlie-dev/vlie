---
artifact: requirements
topic: kotlin-diagnostics-general
revised: 2026-12-19
---

# Kotlin Diagnostics General requirements

## REQ-6220

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Vlie MUST provide Kotlin quick fixes for core compiler errors, Kotlin-specific semantic refactorings, and Kotlin advisory inspections with deterministic, validated workspace edits.

## REQ-7300

- class: functional
- status: approved
- revised: 2026-09-27
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs]

When Vlie reports a Kotlin compiler-level error or warning, the report MUST agree with the Kotlin specification on whether the code is in error.
