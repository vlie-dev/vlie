---
artifact: requirements
topic: kotlin-diagnostics-type-compatibility
revised: 2026-12-20
---

# Kotlin Diagnostics Type Compatibility requirements

## REQ-5951

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/kotlin/06-resolution/ClasspathMappedFunctionIsNoProperty.kt, tests/diagnostics/kotlin/06-resolution/ClasspathMethodWithParametersIsNoProperty.kt, tests/diagnostics/kotlin/08-type-compatibility/BooleanInitializedWithStringIsFlagged.kt, tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionMemberKeepsDeclaredTypeIsClean.kt, tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionMemberKeepsDeclaredTypeIsFlagged.kt, tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_script_initializer.kt, tests/diagnostics/kotlin/08-type-compatibility/AnonymousFunToSuspendFunctionTypeIsFlagged.kt, tests/diagnostics/kotlin/08-type-compatibility/LambdaLiteralResultTakesExpectedTypeIsClean.kt]

When a Kotlin initializer's resolved type is not assignable to the property's resolved declared type for a reason other than nullability, the type inference MUST report K08001 TypeMismatch.
