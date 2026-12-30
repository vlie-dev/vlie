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
  [tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_catch_nothing.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_catch_nullable.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_catch_parameter.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_catch_user_class.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_anonymous_object.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_value_read_once.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_jdk_exception.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_int_literal.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_unresolved_supertype.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_elvis_narrowed.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_is_check_narrowed.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_safe_call_narrowed.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_nothing_operand.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_nothing_value.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_null_literal.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_nullable_throwable.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_string_literal.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_this_narrowed.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_unresolved_type.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_user_class.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_user_subclass.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_typealias_supertype.kt]

When a Kotlin `throw` operand or `catch` parameter type is not a subtype
of `kotlin.Throwable`, including a nullable `Throwable?` operand and
`null`, the type inference MUST report K23001 ThrowableTypeMismatch. A
`throw` operand that a smart cast may have narrowed, and an unresolved
or error type or a class with an unresolved supertype, MUST stay silent.
