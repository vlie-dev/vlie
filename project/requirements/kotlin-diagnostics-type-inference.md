---
artifact: requirements
topic: kotlin-diagnostics-type-inference
revised: 2026-12-29
---

# Kotlin Diagnostics Type Inference requirements

## REQ-6051

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_scalar-operands-take-extension-operators.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_targeted-generic-overload-probe.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_values-are-called-through-their-invoke.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_anonymous-function.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-calls-reaching-an-implicit-return-cycle-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-cross-file-call-into-an-implicit-return-cycle.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-default-values-and-accessors-read-their-declarations-signature.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-initializers-reaching-an-implicit-return-cycle-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-nested-member-implicit-return-cycle.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-operators-reaching-an-implicit-return-cycle-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-reads-of-a-poisoned-local-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-references-to-an-implicit-return-cycle-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle-safe-call-reaching-an-implicit-return-cycle.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-into-cycle.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-to-an-overload-with-declared-type.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_extension-receiver.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_generic-self-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_implicit-property-written-getter.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_implicit-result-overloaded-function-receivers.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_indirect-recursion-edit-declaring-one-return-type-breaks-the-cycle.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_indirect-recursion-indirect-recursive-implicit-returns-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_indirect-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_member-self-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_mutual-recursion-cross-file-mutually-recursive-implicit-returns-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_mutual-recursion-mutually-recursive-implicit-returns-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_mutual-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_object-mutual-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_self-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_unknown-callee.kt,
  tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs]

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
  [tests/diagnostics/kotlin/10-type-inference/ImplicitNothingBodySpacingIsFlagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingType_binary-nothing-return.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingType_class-method-throw-body.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingType_implicit-nothing-call-bodies-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingType_object-expression-member-nothing-body.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingType_override-throw-body-takes-the-overridden-return-type.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingType_recovery.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingType_throw-body.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_object-mutual-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_unknown-callee.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_null-inferred-return-type-does-not-flag-ek1202.kt]

When a Kotlin expression-bodied function with no declared return type
has a body whose type is Nothing, the type inference MUST report K10002
ImplicitNothingType.

## REQ-6053

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-call-completion-tests/src/suspension.rs,
  tests/crates/vlie-inference-call-completion-tests/src/targets.rs,
  tests/crates/vlie-inference-receiver-constraints-tests/src/receiver_call_constraints.rs,
  tests/crates/vlie-inference-receiver-constraints-tests/src/receiver_call_constraints/binding_reduction.rs,
  tests/crates/vlie-inference-receiver-constraints-tests/src/receiver_call_constraints/invocation_constraints.rs,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_ordinary-lambda-receiver-binding.kt,
  tests/diagnostics/kotlin/10-type-inference/KotlinInferenceOverloadNearMissesFire.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_invoked-value-parameter-branches.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_invoked-value-parameter.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_invoked-value-unconstrained.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_lambda-decides-the-receiver-of-another.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_anonymous-object-inference-002.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_anonymous-object-inference-003.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_anonymous-object-inference-basic-basic.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_anonymous-object-inference-basic.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_anonymous-object-inference-recovery.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-multi-lambda-002.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-multi-lambda-003.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-multi-lambda-004.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-multi-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-stub-receiver-escapes-002.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_discarded-builder-call-informed.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_discarded-unconstrained-builder-call.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_explicit-call-type-arguments-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_generic-factory-nested-lambda-targets.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_generic-source-extension-receiver-informs.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_inference-cause-no-information.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_multiple-builder-lambdas-builder-inference-multi-lambda-003.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_multiple-builder-lambdas-builder-inference-multi-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_multiple-builder-lambdas-recovery.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nested-partial-call-beside-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nested-partial-call-expected-type.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_null-argument-informs-type-parameter.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_ordinary-lambda-receiver-unconstrained.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nullable-any-bound-has-no-information.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-atom-failed-suspension.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-atom-partial-instantiation.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-no-information.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-value-usage-003.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-value-usage-basic-basic.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-value-usage-basic.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-value-usage-recovery.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_recovery.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_unknown-argument.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_unknown-types-report-no-missing-information.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaBuildeeSupertypeInPropertiesIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaTypedWildcardAndExtensionProperty.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCompoundCallbackInputs.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaBoundCallableReferenceInBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaUninformedGenericBase.kt,
  tests/diagnostics/kotlin/10-type-inference/ProjectedSelfBoundMemberInference.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_projected_nonrecursive_receiver_bound.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursiveConstructorExtensionReceiver.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_non-recursive-comparable-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/DependentCapturedEnumExtension.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaConstructorArgumentsConstrainBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCrossBodyDelegation.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaImplicitFunctionReceiverConstrainBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaDelegateConventionConstraints.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRelatedBuilderVariablesUninformed.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaClasspathEmptyBuilderFires.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaClasspathMultiLambdaAndNestedBuildersIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/RdDelegatedCollectionConstructors.kt,
  tests/diagnostics/kotlin/10-type-inference/RdGeneratedSerializerRegistry.kt,
  tests/diagnostics/kotlin/10-type-inference/UnknownArgumentReportsNoMissingInformation.kt,
  tests/diagnostics/kotlin/10-type-inference/UnknownFunctionValueReportsNoMissingInformation.kt,
  tests/diagnostics/kotlin/11-call-application/ReviewReceiverCallFailures.kt,
  tests/crates/vlie-inference-tests/tests/it/kotlin_policy_boundary.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_policy.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_completion.rs,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_nullable-any-bound-informed-by-argument.kt,
  tests/diagnostics/kotlin/10-type-inference/LeakCanaryReceiverConstructors.kt,
  tests/diagnostics/kotlin/10-type-inference/NestedGenericVarargCommonSupertype.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_bounded-type-parameter-receiver-infers.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_bound-rewritten-from-informed-variable.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_binary-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/ImplicitNothingType_null-against-nullable-type-parameter-bounds-nothing.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_trailing-lambda-after-arguments-infers-return-type.kt,
  tests/diagnostics/kotlin/10-type-inference/DelegateLocalFactoryExpectedTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/DelegateShadowingFactoryExpectedTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/GenericConstructorInfersClassTypeArgsIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/GenericConstructorUnconstrainedTypeArgFires.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_mapped-overloaded-trailing-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/BranchArgumentsElvisLabeledLazyAndGenericCastIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/UnitContextualCompletion.kt,
  tests/diagnostics/kotlin/10-type-inference/StandaloneBranchCompletion.kt,
  tests/diagnostics/kotlin/10-type-inference/OperatorAssignmentValueTargets.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderCallsBoundTypeVariable.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderInferenceOfCallReceiverIsClean.kt,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/diagnostics/kotlin/10-type-inference/PclaCommittedCallsReject.kt]

When a Kotlin generic call with no expected-type context, whose
arguments all have known types, leaves a type parameter with no binding
from its arguments or from body-driven builder solving, the type
inference MUST report K10003 NoInformationForTypeParameter. A relation
between two otherwise uninformed variables of joined Kotlin calls MUST
leave both variables eligible for this diagnostic after joint
completion. A nontrivial enclosing declared upper bound passed to a
nested argument through a lower or equality constraint MUST inform the
linked variables. A recursive receiver capture supplied as a dependent
method type parameter's bound MUST also inform that parameter. A
recursive invariant class parameter whose own declared upper bound names
that class and itself MUST supply a captured argument during full
completion where no ordinary argument or target supplies a constraint.
An otherwise unconstrained or contravariant relation MUST NOT supply
that information. Fixing an informed common type from call-site bounds
MUST propagate its constraints to all nested variables it determines,
including compound generic vararg element types.

## REQ-6054

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/it/kotlin_solver_forks.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_policy_boundary.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_policy.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_fixation_readiness.rs,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_unknown-argument.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversRegistration.kt,
  tests/diagnostics/kotlin/11-call-application/LambdaResultBoundByGenericClassIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_binary-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/KotlinCaptureStarSiblingAndOnlyInputTypesFires.kt,
  tests/diagnostics/kotlin/10-type-inference/KotlinCaptureStarSiblingAndOnlyInputTypesIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_safe-call-forwarded-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_recovery.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback-java-generic-rigid-and-target-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_nullable-chained-bounds-contradiction.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_nullable-chained-bounds-consistent.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_joined-captured-arguments-distinct.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_java-generic-null-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_inference-cause-incompatible-bounds.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_inconsistent-invariant-arguments.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_fork-point-intersection-clean.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_fork-point-intersection-call.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_declared-variance-contradiction.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_cyclic-sibling-bounds-fork.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_consistent-invariant-arguments.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_chained-bounds-contradiction.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_consistent-bounds-across-mapped-calls.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_chained-bounds-consistent.kt,
  tests/diagnostics/kotlin/10-type-inference/ForkhandlesReceiverInferenceBounds.kt,
  tests/diagnostics/kotlin/10-type-inference/ForkhandlesReceiverInferenceOverloadedInfix.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaUpperUnitCallbackResult.kt,
  tests/diagnostics/kotlin/10-type-inference/LambdaReturnOverloadIntegerContext.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedRevisableCallbackResult.kt,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs]

When the bounds on a Kotlin inference variable for a call with only
concrete argument types have no consistent instantiation, the type
inference MUST report K10004 IncompatibleInferenceBounds.

## REQ-6055

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/diagnostics/kotlin/10-type-inference/ActualOverrideGenericBoundsInPlatformView.kt,
  tests/diagnostics/kotlin/10-type-inference/UnitContextualCompletion.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_argument-outside-class-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_binary-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_captured-type-violates-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_expected-result-outside-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_inference-cause-violates-bounds.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_nested-bounded-callback-vararg.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_nested-partial-call-satisfies-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_numeric-comparable-bounds-are.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_self-bounded-supertype-arguments-are.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_self-bounded-type-parameter.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_star-projected-receiver-satisfies-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_unknown-argument.kt,
  tests/diagnostics/kotlin/10-type-inference/NonNullPartInfersItsTypeParameterIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NullableLambdaResultOfJavaCallIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NullableReceiverSelectsNullableTransformIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/LambdaResultBoundByGenericClassIsClean.kt,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_capture_approximation.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_capture_constraints.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_policy_boundary.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_policy.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_solved_bounds.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_solver_forks.rs]

When a solved Kotlin type argument is not a subtype of its type
parameter's concrete resolved declared bound, the type inference MUST
report K10005 InferredTypeViolatesBounds at most once for that type
parameter.

## REQ-6056

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/restored/walk_call.rs,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_lambda-in-nested-call-takes-outer-target.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_lambda-operands-take-the-operators-parameter-types.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_recovery.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_star-projected-for-each-untyped-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_star-projected-for-each.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_untyped-local-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_untyped-member-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_kotlin-callback-competing-any.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_java-sam-competing-object-overloads.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_generic-factory-nested-lambda-targets.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/ExtensionLambdaReceiverParameter.kt,
  tests/diagnostics/kotlin/10-type-inference/OperatorAssignmentValueTargets.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_untyped-multiple-lambda-parameters.kt]

When a Kotlin lambda parameter has no declared type, neither the lambda
nor a call it is nested in as an argument has an expected type, and the
parameter's type stays wholly unconstrained after inference, the type
inference MUST report K10006 CannotInferParameterType at that parameter.
For a contextual receiver function value, including a branch result,
type inference MUST supply the receiver's type to the first written
positional parameter if the total input count matches and the lambda
writes the receiver as a parameter.

## REQ-6057

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-multi-lambda-002.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-multi-lambda-003.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaClasspathMultiLambdaAndNestedBuildersIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-multi-lambda.kt]

When multiple builder-shaped lambda arguments contribute to the same
Kotlin type parameter, type inference MUST solve their joint constraints
and report K10003 only if the parameter cannot be inferred. The legacy
K10007 restriction is no longer emitted in supported language versions.

## REQ-6058

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-receiver-constraints-tests/src/postponed_bindings.rs,
  tests/crates/vlie-inference-receiver-constraints-tests/src/receiver_call_constraints.rs,
  tests/crates/vlie-inference-receiver-constraints-tests/src/receiver_call_constraints/binding_reduction.rs,
  tests/crates/vlie-inference-receiver-constraints-tests/src/receiver_call_constraints/invocation_constraints.rs,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_builder-inference-stub-receiver-escapes-002.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-value-usage-003.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-value-usage-basic.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRelatedBuilderVariablesAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedCallbackReceiverIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedCallbackReceiverReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedCollectionCallbacks.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedCollectionCallbacksReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaForwardedCallbackInputReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCompoundCallbackInputs.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaBoundCallableReferenceInBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedRevisableCallbackResult.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaTypedWildcardAndExtensionProperty.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaUpperUnitCallbackResult.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaExplicitStubReceiver.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaExplicitStubReceiverNearMiss.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaExplicitStubReceiverUnknown.kt]

When a postponed builder value is passed to another call or returned
from the builder lambda, type inference MUST use the ordinary constraint
solver to determine whether the call is valid. Following K2, inference
MUST report K10008 at the explicit receiver of a selected callable when
its original inference variable remains unfixed after receiver
semi-fixation, including a variable exposed through a flexible lower
bound, a definitely non-null type or an intersection. Delegate
convention operators and the synthetic `iterator()` of a Kotlin `for`
loop are exempt. Written iteration calls and selected prefix and postfix
updates check the explicit receiver. Passing or returning an open
builder value instead contributes ordinary constraints. A bare callback
input with a shallow lower or equal dependency on an enclosing builder
variable MUST use the proper input type available at the time its body
is attributed. A matching lower-grounded solution fixes the enclosing
variable for subsequent body calls. A proper upper-only solution
supplies the callback's input while permitting later lower bounds on the
enclosing variable. The attributed lookup type MUST preserve the open
variable in callback input value types, including forwarded local reads,
until the enclosing solution is published. The partial solve MUST
incorporate a nested builder's return target containing an enclosing
inference variable and its accumulated bounds. A sole open dependency
supplies a callback input as an open variable, so forwarding it through
further calls preserves the relation. A nominal input or function-shaped
result may carry open enclosing variables into a nested callback. Its
expected shape MUST remain available through attribution and joint
completion.

## REQ-6059

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_anonymous-object-inference-002.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_anonymous-object-inference-003.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_anonymous-object-inference-basic.kt]

When a builder type parameter receives an anonymous-object argument,
type inference MUST solve the ordinary type constraints. The legacy
K10009 restriction on anonymous builder type arguments is no longer
emitted in supported language versions.
