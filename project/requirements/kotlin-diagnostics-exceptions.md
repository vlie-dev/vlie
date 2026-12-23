---
artifact: requirements
topic: kotlin-diagnostics-exceptions
revised: 2026-12-23
---

# Kotlin Diagnostics Exceptions requirements

## REQ-6701

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/kotlin/23-exceptions/CatchParameterNotThrowable.kt, tests/diagnostics/kotlin/23-exceptions/ThrowBooleanValue.kt, tests/diagnostics/kotlin/23-exceptions/ThrowIntLiteral.kt, tests/diagnostics/kotlin/23-exceptions/ThrowNullLiteral.kt, tests/diagnostics/kotlin/23-exceptions/ThrowNullableThrowable.kt, tests/diagnostics/kotlin/23-exceptions/ThrowStringLiteral.kt, tests/diagnostics/kotlin/23-exceptions/ThrowUserClassNotThrowable.kt, tests/diagnostics/kotlin/23-exceptions/ThrowIllegalStateExceptionIsClean.kt, tests/diagnostics/kotlin/23-exceptions/ThrowUserSubclassIsClean.kt]

When a Kotlin `throw` operand or `catch` parameter type is not a subtype of `kotlin.Throwable`, including a nullable `Throwable?` operand and `null`, the type inference MUST report K23001 ThrowableTypeMismatch. An unresolved or error type MUST stay silent.
