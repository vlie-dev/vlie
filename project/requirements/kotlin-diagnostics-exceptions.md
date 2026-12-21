---
artifact: requirements
topic: kotlin-diagnostics-exceptions
revised: 2026-12-19
---

# Kotlin Diagnostics Exceptions requirements

## REQ-6701

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/23-exceptions/ThrowBooleanValue.kt, tests/diagnostics/kotlin/23-exceptions/ThrowIntLiteral.kt, tests/diagnostics/kotlin/23-exceptions/ThrowStringLiteral.kt]

When a Kotlin throw operand is a numeric literal or a non-null final builtin value type whose supertypes exclude Throwable, the type inference MUST report K23001 ThrowableTypeMismatch.
