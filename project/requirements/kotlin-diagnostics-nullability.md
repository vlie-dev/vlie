---
artifact: requirements
topic: kotlin-diagnostics-nullability
revised: 2026-12-20
---

# Kotlin Diagnostics Nullability requirements

## REQ-6151

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/NullableCallToNonNullIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/NullableMemberCallToNonNullIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericNullableResultIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericTargetFallbackMismatch.kt,
  tests/diagnostics/kotlin/11-call-application/JavaOverrideSpecializedNullability.kt,
  tests/diagnostics/kotlin/12-nullability/JavaNotNullTypeVariable.kt]

When a Kotlin initializer that is a call has a nullable type assignable
to the non-null declared type except for nullability, the type inference
MUST report K12001 NullabilityMismatch.

## REQ-6152

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/NullExpressionBodyForNonNullReturnTypeIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/NullLiteralForNonNullLocalIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/NullLiteralForNonNullPrimitiveIsFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeInSafeCast.kt]

When a null literal is the initializer, returned value, or expression
body for a Kotlin declared type that is non-null, the type inference
MUST report K12002 NullForNonNullType.

## REQ-6153

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/SuperQualifiedSafeCallIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/SuperSafeCallIsFlagged.kt]

When a Kotlin safe call has super, plain or labeled, as its receiver,
the type inference MUST report K12003 UnexpectedSafeCall.

## REQ-6154

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeCallOnNullableParamIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeMethodCallOnNullableIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericTargetFallbackMismatch.kt,
  tests/diagnostics/kotlin/12-nullability/EnclosingBuiltinMemberDoesNotShadowExtensionIsClean.kt,
  tests/diagnostics/kotlin/12-nullability/NonNullReceiverExtensionCallIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/JavaAnnotationFamilyNullability.kt,
  tests/diagnostics/kotlin/12-nullability/JavaNullableBounds.kt,
  tests/diagnostics/kotlin/12-nullability/NullableReceiverExtensionCallIsClean.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeExtensionPropertyDispatch.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDoWhileBreakExit.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDoWhileConditionExit.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDoWhileReachableExits.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDoWhileExitNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastInlineLoopExitsIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastInlineLoopExitsIsFlagged.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastLoopCompoundConditionsIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastWhileConjunctionReassignmentIsClean.kt,
  tests/diagnostics/kotlin/46-nullness/JavaGenericMemberPlatformReads.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastWhileConjunctionNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDeadLoopJoin.kt,
  tests/diagnostics/kotlin/12-nullability/InferCheckNotNull.kt,
  tests/diagnostics/kotlin/12-nullability/InferCheckNotNullStdlibIsClean.kt]

When a Kotlin member call or property access without a safe call or
non-null assertion has a local or parameter receiver whose flow-narrowed
type is nullable, the type inference MUST report K12004 UnsafeCall. A
completed generic call with known inferred type arguments and a nullable
result MUST also report K12004 when accessed without a safe call or
non-null assertion. A member extension property whose selected implicit
dispatch receiver is nullable MUST also report K12004 when no safe
declaration applies.

## REQ-6155

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeArithmeticOnNullableIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeComparisonOnNullableIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeIndexOnNullableIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/BuiltInArithmeticFollowsKotlinPromotion.kt]

When the left operand of a Kotlin arithmetic or ordering operator, or
the base of an index, has a flow-narrowed nullable type and no operator
extension in scope accepts that type, the type inference MUST report
K12005 UnsafeOperatorCall.

## REQ-6156

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeImplicitInvokeOnNullableIsFlagged.kt]

When Kotlin code invokes a local whose flow-narrowed type is a nullable
function type without an explicit invoke, the type inference MUST report
K12006 UnsafeImplicitInvokeCall.

## REQ-6158

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeCallOnNullableParamIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeMethodCallOnNullableIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeInfixCallOnNullableLocalIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/NullableReceiverExtensionCallIsClean.kt]

When a Kotlin infix call has a receiver whose flow-narrowed type is
nullable, type inference MUST report K12008 UnsafeInfixCall instead of
K12004 unless an in-scope extension of that name accepts the actual
nullable receiver.

## REQ-6159

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/IteratorOnNullableParamIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/IteratorOnNullableVarIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/IteratorOnNullableWithLabelIsFlagged.kt]

When a Kotlin for loop iterates a local or parameter whose flow-narrowed
type is nullable, the type inference MUST report K12009
IteratorOnNullable.

## REQ-6160

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/ComponentFunctionOnNullableParamIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/ComponentFunctionOnNullableTripleIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/ComponentFunctionOnNullableVarIsFlagged.kt]

When a Kotlin destructuring declaration destructures a local or
parameter whose flow-narrowed type is nullable, the type inference MUST
report K12010 ComponentFunctionOnNullable once for the declaration.

## REQ-6161

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeCallableReferenceOnNullableParamIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCallableReferenceOnNullableVarIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCallableReferenceToMethodOnNullableParamIsFlagged.kt]

When a Kotlin bound callable reference is taken on a local or parameter
receiver whose flow-narrowed type is nullable, the type inference MUST
report K12011 UnsafeCallableReference.

## REQ-6191

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/RedundantNullableSingleIsClean.kt,
  tests/diagnostics/kotlin/12-nullability/RedundantNullableDoubleIsWarned.kt,
  tests/diagnostics/kotlin/12-nullability/RedundantNullableTripleIsWarned.kt,
  tests/diagnostics/kotlin/12-nullability/RedundantNullableReceiverFunctionTypeIsWarned.kt,
  tests/diagnostics/kotlin/12-nullability/RedundantNullableSuspendParenIsWarned.kt,
  tests/diagnostics/kotlin/12-nullability/RedundantNullableDoesNotSuppressErrors.kt,
  tests/diagnostics/kotlin/12-nullability/RedundantNullableExtensionReceiverIsWarned.kt,
  tests/diagnostics/kotlin/12-nullability/RedundantNullableSuspendReceiverIsWarned.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/DuplicateLabelWarningDoesNotSuppressErrors.kt]

When a Kotlin type carries more than one nullability marker, the parser
MUST report the warning K12012 NullableTypeMultiple at each redundant
marker.

## REQ-6192

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/JavaAnnotationFamilyNullability.kt,
  tests/diagnostics/kotlin/46-nullness/JavaGenericMemberPlatformReads.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_asserted_value.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_binary_return.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_call_receiver.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_disabled.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_expression_body.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_field_receiver.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_incompatible_target.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_indexed_write.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_inferred_result.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_initializer.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_iterator_receiver.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_library_extension_field.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_nullable_target.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_reassigned.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_returned.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_safe_receiver.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_suppressed_by_all.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_suppressed_by_foreign_names.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_unresolved_value.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_warning_enhancement.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_when_platform_branches.kt,
  tests/diagnostics/kotlin/06-resolution/ClassLiteralJavaPropertyTypesAsClassClean.kt,
  tests/diagnostics/kotlin/10-type-inference/DeclaredReturnTypeGuidesGenericCalls.kt,
  tests/diagnostics/kotlin/11-call-application/JavaOverrideSpecializedNullability.kt,
  tests/diagnostics/kotlin/11-call-application/HiddenReceiverPropertyGetterClean.kt,
  tests/diagnostics/kotlin/10-type-inference/SamConstructorLambdasTakeTheInterfacesParameters.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericRigidAndTargetFallbackIsClean.kt]

When a Java platform-typed value flows into a non-null Kotlin receiver,
initializer, reassignment, or return position, the type inference MUST
report the configurable warning K46001 PlatformTypeCoercion.
