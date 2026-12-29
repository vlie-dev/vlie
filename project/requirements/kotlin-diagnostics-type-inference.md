---
artifact: requirements
topic: kotlin-diagnostics-type-inference
revised: 2026-12-28
---

# Kotlin Diagnostics Type Inference requirements

## REQ-6051

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/SelfRecursiveImplicitReturnIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/PropertyTypeNestingItselfIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/SelfRecursiveMethodImplicitReturnIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/MutuallyRecursiveImplicitReturnsAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/CrossFileMutuallyRecursiveImplicitReturnsAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/IndirectRecursiveImplicitReturnsAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/CrossFileIndirectRecursiveImplicitReturnsAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/CallToAnOverloadWithDeclaredTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/EditDeclaringOneReturnTypeBreaksTheCycle.kt,
  crates/vlie-infer/src/lib.rs,
  crates/vlie-analysis/tests/jobs_invariance.rs,
  tests/diagnostics/kotlin/10-type-inference/TargetedGenericOverloadProbeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/GenericSelfRecursiveImplicitReturnIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/CallsReachingAnImplicitReturnCycleAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/SafeCallReachingAnImplicitReturnCycleIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/CallFormsReachingAnImplicitReturnCycleAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/CrossFileCallIntoAnImplicitReturnCycleIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/OperatorsReachingAnImplicitReturnCycleAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/InitializersReachingAnImplicitReturnCycleAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/DefaultValuesAndAccessorsReadTheirDeclarationsSignature.kt,
  tests/diagnostics/kotlin/10-type-inference/ReferencesToAnImplicitReturnCycleAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ReadsOfAPoisonedLocalAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ConventionsThatReadNoImplicitReturnAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/ScalarOperandsTakeExtensionOperators.kt,
  tests/diagnostics/kotlin/10-type-inference/ValuesAreCalledThroughTheirInvoke.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitPropertyCycleIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitPropertyWrittenGetterIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NestedMemberImplicitReturnCycleIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ObjectExpressionImplicitReturnTypesAreFlagged.kt]

When computing an omitted Kotlin return type depends on that same
declaration's inferred return type, directly or through mutual
recursion, the type inference MUST report K10001
RecursionInImplicitTypes. It MUST also report K10001 at each expression
that takes its type from a function whose omitted return type depends,
directly or transitively, on such a cycle: a call, an operator that
calls the function by convention, a callable reference, and a use of a
local that holds one of them. This covers function bodies, property
initializers and accessors, `init` blocks, and parameter default values.
A bare or qualified read of an implicitly typed top-level property or a
property of a class declared outside a body MUST report K10001 when the
property result forwards a type that depends on such a cycle. A read
that closes a cycle during type inference of its own property MUST also
report K10001. A written getter type or a result computed independently
of the recursive read supplies a type to other uses.

## REQ-6052

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/ClassMethodThrowBodyIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ThrowBodyIsFlagged.kt,
  tests/diagnostics/kotlin/12-nullability/NullInferredReturnTypeDoesNotFlagEk1202.kt,
  tests/diagnostics/kotlin/10-type-inference/ObjectExpressionMemberNothingBodyIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingCallBodiesAreFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/OverrideThrowBodyTakesTheOverriddenReturnTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/ObjectExpressionImplicitReturnTypesAreFlagged.kt]

When a Kotlin expression-bodied function with no declared return type
has a body whose type is Nothing, the type inference MUST report K10002
ImplicitNothingType.

## REQ-6053

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/UnknownTypesReportNoMissingInformation.kt,
  tests/diagnostics/kotlin/10-type-inference/GenericSourceExtensionReceiverInformsIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/BoundedTypeParameterReceiverInfersIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NullArgumentInformsTypeParameterIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/ExplicitCallTypeArgumentsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NullAgainstNullableTypeParameterBoundsNothingIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/TrailingLambdaAfterArgumentsInfersReturnTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/MappedOverloadedTrailingLambdaIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NullableAnyBoundHasNoInformationFires.kt,
  tests/diagnostics/kotlin/10-type-inference/NullableAnyBoundInformedByArgumentIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/BoundRewrittenFromInformedVariableIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/InferenceCauseNoInformationFires.kt,
  tests/diagnostics/kotlin/10-type-inference/InvokedValueGivesBranchesTheirTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/InvokedValueGivesConstructorArgumentItsTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/InvokedValueWithoutTheVariableFires.kt,
  tests/diagnostics/kotlin/10-type-inference/NestedPartialCallBesideLambdaIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NestedPartialCallNoInformationFires.kt,
  crates/vlie-infer/src/infer/kotlin/tests.rs,
  crates/vlie-infer/src/infer/kotlin/completion.rs,
  crates/vlie-infer/src/walk/tests.rs,
  tests/diagnostics/kotlin/10-type-inference/PostponedCallAtomsNoInformation.kt,
  tests/diagnostics/kotlin/10-type-inference/PostponedAtomPartialInstantiation.kt,
  tests/diagnostics/kotlin/10-type-inference/PostponedAtomFailedSuspension.kt]

When a Kotlin generic call with no expected-type context, whose
arguments all have known types, leaves a type parameter with no binding
from its arguments or from body-driven builder solving, the type
inference MUST report K10003 NoInformationForTypeParameter. A relation
between two otherwise uninformed variables of joined Kotlin calls MUST
leave both variables eligible for this diagnostic after joint
completion.

## REQ-6054

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/ChainedBoundsContradictionFires.kt,
  tests/diagnostics/kotlin/10-type-inference/ChainedBoundsConsistentIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NullableChainedBoundsContradictionFires.kt,
  tests/diagnostics/kotlin/10-type-inference/NullableChainedBoundsConsistentIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBoundsFires.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBoundsIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/DeclaredVarianceContradictionIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ForkPointIntersectionCallIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/ForkPointSmartCastPreferenceIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/CyclicSiblingBoundsForkDoesNotCrash.kt,
  tests/diagnostics/kotlin/10-type-inference/InferenceCauseIncompatibleBoundsFires.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericNullFallback.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericNullableFallbackIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericRigidAndTargetFallbackIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/JoinedCapturedArgumentsContradictFires.kt,
  tests/diagnostics/kotlin/10-type-inference/SafeCallForwardsBoundedCallbackInPlatformView.kt,
  crates/vlie-infer/src/infer/forks.rs,
  crates/vlie-infer/src/infer/kotlin/tests.rs,
  crates/vlie-infer/src/infer/kotlin/readiness.rs,
  crates/vlie-infer/src/walk/tests.rs]

When the bounds on a Kotlin inference variable for a call with only
concrete argument types have no consistent instantiation, the type
inference MUST report K10004 IncompatibleInferenceBounds.

## REQ-6055

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBoundsFires.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBoundsFires_002.kt,
  tests/diagnostics/kotlin/10-type-inference/SelfBoundedTypeParameterIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/StarProjectedReceiverCallIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NumericComparableBoundsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/SelfBoundedSupertypeArgumentsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/InferenceCauseViolatesBoundsFires.kt,
  tests/diagnostics/kotlin/10-type-inference/NestedPartialCallViolatesBoundsFires.kt,
  tests/diagnostics/kotlin/10-type-inference/CapturedTypeViolatesBoundFires.kt,
  crates/vlie-infer/src/walk/tests.rs,
  crates/vlie-infer/src/subtype_checker/tests.rs,
  crates/vlie-infer/src/infer/kotlin/capture/tests.rs,
  crates/vlie-infer/src/infer/kotlin/bounds_check.rs,
  crates/vlie-infer/src/infer/forks.rs]

When a solved Kotlin type argument is not a subtype of its type
parameter's concrete resolved declared bound, the type inference MUST
report K10005 InferredTypeViolatesBounds at most once for that type
parameter.

## REQ-6056

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/CannotInferParameterTypeFires.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterTypeFires_002.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterTypeFires_003.kt,
  tests/diagnostics/kotlin/10-type-inference/LambdaInNestedCallTakesOuterTargetIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/LambdaOperandsTakeTheOperatorsParameterTypes.kt,
  tests/diagnostics/kotlin/10-type-inference/StarProjectedListForEachFires.kt,
  tests/diagnostics/kotlin/10-type-inference/StarProjectedListForEachIsClean.kt]

When a Kotlin lambda parameter has no declared type, neither the lambda
nor a call it is nested in as an argument has an expected type, and the
parameter's type stays wholly unconstrained after inference, the type
inference MUST report K10006 CannotInferParameterType at that parameter.

## REQ-6057

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/BuilderInferenceMultiLambdaFires.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderInferenceMultiLambdaFires_002.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderInferenceMultiLambdaFires_003.kt]

When a Kotlin builder-inference call with no expected-type context
passes more than one builder-shaped lambda for the same unbound type
parameter, the type inference MUST report K10007
BuilderInferenceMultiLambdaRestriction at each builder lambda after the
first.

## REQ-6058

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/BuilderInferenceStubReceiverEscapesFires.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderInferenceStubReceiverEscapesFires_002.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderInferenceStubReceiverEscapesFires_003.kt]

When a value whose type contains a postponed builder type variable is
passed to a call that does not consume it as a constraint, or is
returned from the builder lambda, the type inference MUST report K10008
BuilderInferenceStubReceiverEscapes.

## REQ-6059

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/BuilderInferenceAnonymousTypeFires.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderInferenceAnonymousTypeFires_002.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderInferenceAnonymousTypeFires_003.kt]

When a postponed Kotlin builder type parameter solves to an
anonymous-object type, the type inference MUST report K10009
BuilderInferenceAnonymousType.
