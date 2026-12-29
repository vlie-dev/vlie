---
artifact: requirements
topic: kotlin-diagnostics-type-compatibility
revised: 2026-12-29
---

# Kotlin Diagnostics Type Compatibility requirements

## REQ-5951

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ClasspathMappedFunctionIsNoProperty.kt,
  tests/diagnostics/kotlin/06-resolution/ClasspathMethodWithParametersIsNoProperty.kt,
  tests/diagnostics/kotlin/08-type-compatibility/BooleanInitializedWithStringIsFlagged.kt,
  tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionMemberKeepsDeclaredTypeIsClean.kt,
  tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionMemberKeepsDeclaredTypeIsFlagged.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_script_initializer.kt,
  tests/diagnostics/kotlin/08-type-compatibility/PackageQualifiedPropertyHasItsDeclaredType.kt,
  tests/diagnostics/kotlin/08-type-compatibility/AnonymousFunToSuspendFunctionTypeIsFlagged.kt,
  tests/diagnostics/kotlin/08-type-compatibility/LambdaLiteralResultTakesExpectedTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/OperatorResultsAreTypedFromTheirFunctions.kt,
  tests/diagnostics/kotlin/10-type-inference/CallsOfFunctionValuesTakeTheirReturnType.kt,
  tests/diagnostics/kotlin/10-type-inference/CallableReferencesAdaptToTheExpectedType.kt,
  tests/diagnostics/kotlin/10-type-inference/ExtensionWinsOverAnEnclosingMemberOnAReceiver.kt,
  tests/diagnostics/kotlin/10-type-inference/InvokeOperatorTypesItsLambdaArguments.kt,
  tests/diagnostics/kotlin/10-type-inference/LocalFunctionOverloadsAreToldApart.kt,
  tests/diagnostics/kotlin/10-type-inference/CallableReferencesHaveTheirFunctionsType.kt,
  tests/diagnostics/kotlin/10-type-inference/BuiltInArithmeticFollowsKotlinPromotion.kt,
  tests/diagnostics/kotlin/10-type-inference/FullyQualifiedStaticMembersAreTyped.kt,
  tests/diagnostics/kotlin/08-type-compatibility/NestedMemberBodiesAreFlagged.kt,
  tests/diagnostics/kotlin/08-type-compatibility/NestedMemberBodiesAreClean.kt,
  tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionMemberParametersAreItsOwn.kt,
  tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionThisInExtensionIsFlagged.kt,
  tests/diagnostics/kotlin/08-type-compatibility/CatchParameterHasItsCaughtTypeIsFlagged.kt,
  tests/diagnostics/kotlin/08-type-compatibility/VarargParameterIsAnArrayIsClean.kt,
  tests/diagnostics/kotlin/08-type-compatibility/VarargParameterIsAnArrayIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/NullArgumentInformsTypeParameterIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ExplicitCallTypeArgumentsAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/InvokedValueTakesItsFunctionTypeResultIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/InvokedValueTakesItsFunctionTypeResultIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitItLambdaInTypedLocalIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompleteLambdaResultKeepsItsTypeArgumentsIsFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/InitBlockSeesConstructorParametersIsFlagged.kt,
  tests/diagnostics/kotlin/08-type-compatibility/ObjectExpressionInitializationBodiesAreFlagged.kt,
  tests/diagnostics/kotlin/08-type-compatibility/PrimitiveArrayPrintsAsKotlinArrayClass.kt,
  tests/diagnostics/kotlin/08-type-compatibility/ShadowingMethodTypeParam.kt,
  tests/diagnostics/kotlin/06-resolution/JavaPropertyComesBeforeAnExtension.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/IncrementResultSmartCast.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/IncrementResultSmartCastIsFlagged.kt]

When a Kotlin initializer's resolved type is not assignable to the
property's resolved declared type for a reason other than nullability,
the type inference MUST report K08001 TypeMismatch. A Java platform type
is no exception: `String!` for `Int` is a mismatch, and K46001 isn't
reported for it.
