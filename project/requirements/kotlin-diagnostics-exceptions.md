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
- tests:
  [tests/diagnostics/kotlin/23-exceptions/CatchNothingParameterNotThrowable.kt,
  tests/diagnostics/kotlin/23-exceptions/CatchNullableParameterNotThrowable.kt,
  tests/diagnostics/kotlin/23-exceptions/CatchParameterNotThrowable.kt,
  tests/diagnostics/kotlin/23-exceptions/CatchUserClassNotThrowable.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowAnonymousObjectNotThrowable.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowBooleanValue.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowIllegalStateExceptionIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowIntLiteral.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowMissingSupertypeIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowNarrowedByElvisIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowNarrowedByIsCheckIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowNarrowedBySafeCallIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowNothingOperandIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowNothingValueIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowNullLiteral.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowNullableThrowable.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowStringLiteral.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowThisNarrowedIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowUnresolvedTypeIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowUserClassNotThrowable.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowUserSubclassIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowViaTypealiasSupertypeIsClean.kt]

When a Kotlin `throw` operand or `catch` parameter type is not a subtype
of `kotlin.Throwable`, including a nullable `Throwable?` operand and
`null`, the type inference MUST report K23001 ThrowableTypeMismatch. A
`throw` operand that a smart cast may have narrowed, and an unresolved
or error type or a class with an unresolved supertype, MUST stay silent.
