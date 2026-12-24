---
artifact: requirements
topic: kotlin-diagnostics-annotations
revised: 2026-12-19
---

# Kotlin Diagnostics Annotations requirements

## REQ-6301

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/15-annotations/ConstructorCallIsFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/MemberFunctionCallIsFlagged.kt,
  tests/diagnostics/kotlin/15-annotations/PropertyReadIsFlagged.kt]

When a receiverless Kotlin use site reaches a source API marked with an
error-level opt-in requirement and no enclosing opt-in or propagated
marker covers it, the semantic analysis MUST report K15001
OptInUsageError.
