---
artifact: requirements
topic: kotlin-diagnostics-type-compatibility
revised: 2026-12-20
---

# Kotlin Diagnostics Type Compatibility requirements

## REQ-5951

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/diagnostics/kotlin/06-resolution/ClasspathMappedFunctionIsNoProperty.kt, tests/diagnostics/kotlin/06-resolution/ClasspathMethodWithParametersIsNoProperty.kt, tests/diagnostics/kotlin/08-type-compatibility/BooleanInitializedWithStringIsFlagged.kt, tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionMemberKeepsDeclaredTypeIsClean.kt, tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionMemberKeepsDeclaredTypeIsFlagged.kt, tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_script_initializer.kt, tests/diagnostics/kotlin/08-type-compatibility/PackageQualifiedPropertyHasItsDeclaredType.kt, tests/diagnostics/kotlin/08-type-compatibility/AnonymousFunToSuspendFunctionTypeIsFlagged.kt, tests/diagnostics/kotlin/08-type-compatibility/LambdaLiteralResultTakesExpectedTypeIsClean.kt, tests/diagnostics/kotlin/10-type-inference/OperatorResultsAreTypedFromTheirFunctions.kt, tests/diagnostics/kotlin/10-type-inference/CallsOfFunctionValuesTakeTheirReturnType.kt, tests/diagnostics/kotlin/10-type-inference/CallableReferencesAdaptToTheExpectedType.kt, tests/diagnostics/kotlin/10-type-inference/ExtensionWinsOverAnEnclosingMemberOnAReceiver.kt, tests/diagnostics/kotlin/10-type-inference/InvokeOperatorTypesItsLambdaArguments.kt, tests/diagnostics/kotlin/10-type-inference/LocalFunctionOverloadsAreToldApart.kt, tests/diagnostics/kotlin/10-type-inference/CallableReferencesHaveTheirFunctionsType.kt, tests/diagnostics/kotlin/10-type-inference/BuiltInArithmeticFollowsKotlinPromotion.kt, tests/diagnostics/kotlin/10-type-inference/FullyQualifiedStaticMembersAreTyped.kt]

When a Kotlin initializer's resolved type is not assignable to the property's resolved declared type for a reason other than nullability, the type inference MUST report K08001 TypeMismatch.
