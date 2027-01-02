---
artifact: requirements
topic: kotlin-diagnostics-call-application
revised: 2026-12-30
---

# Kotlin Diagnostics Call Application requirements

## REQ-6101

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/RecursionInInline_call-tower-review-diagnostics.kt,
  tests/diagnostics/kotlin/11-call-application/RecursionInInline_recovery.kt,
  tests/diagnostics/kotlin/11-call-application/RecursionInInline_unknown-callee.kt]

When a call inside a Kotlin inline function resolves to that same
enclosing function, the type inference MUST report K11001
RecursionInInline at the call.

## REQ-6102

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/CannotBeImported_java_static_excludes_instance.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverGenericBeanAssertionInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/JasyncReceiverTransaction.kt,
  tests/diagnostics/kotlin/06-resolution/MiskReceiverScopes.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInheritedSetter.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInvalidSetter.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_trailing-lambda-after-arguments-infers-return-type.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversReflectiveInvocation.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversRegistration.kt,
  tests/diagnostics/kotlin/11-call-application/ContextAnonymousFunctionValue.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_factory-function-takes-leading-vararg.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_factory-function-takes-trailing-lambda.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-errors.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_trailing-lambda-after-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_constructor-beside-factory-function.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_constructor-too-many-args.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_factory-function-beside-interface-arity.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_function-value-invoke-over-unfit-extension.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_generic-companion-call-overloaded-reference.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_hidden-receiver-property-getter-near-miss.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_hidden-receiver-property-getter-sibling-near-miss.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_inherited-default-override.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_inherited-invoke-of-implicit-factory-result.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_missing-required-after-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_package-qualified-constructor-beside-function.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_unclosed-list-too-few.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_unknown-receiver-ignores-plain-function.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_unknown-receiver.kt,
  tests/diagnostics/kotlin/11-call-application/JasyncReceiverArrays.kt,
  tests/diagnostics/kotlin/11-call-application/KspReceiverGradle.kt,
  tests/diagnostics/kotlin/11-call-application/ReviewReceiverCallFailures.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_leading-vararg-then-named.kt,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs]

When every candidate of a Kotlin call fails argument mapping with too
many arguments or a missing required parameter (across fixed, defaulted,
and vararg parameters), the type inference MUST report K11002
InvalidArgumentCount.

A written or implicit value receiver with an unresolved type, reachable
upper bound, or incomplete inheritance hierarchy leaves extension
selection inconclusive. An incomplete enclosing implicit receiver also
leaves a bare recovery extension call inconclusive. The type inference
MUST NOT report K11002 from recovery extension candidates alone in these
cases.

Where a constructible class shares the callee's name, its constructors
are candidates too, and the type inference MUST NOT report a call from
the functions' parameters alone.

## REQ-6103

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverNearMiss.kt,
  tests/diagnostics/kotlin/06-resolution/AnonymousFunctionReceiverOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/AnonymousFunctionReceiverShapeExtraParameter.kt,
  tests/diagnostics/kotlin/06-resolution/AnonymousFunctionReceiverShapeIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ConstructorCallbackRecoveryIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LeakCanaryReceiverCallbacks.kt,
  tests/diagnostics/kotlin/06-resolution/LeakCanaryReceiverNested.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_function_typed_overload_is_more_specific.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_library_extension_receiver_overloads.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_inapplicable-argument.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_java-generic-binary-overload-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_generic-bound-failure-beside-other-arity.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_partial-completion-nested-call.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterReceiverFixation.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedCallbackReceiverReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedCollectionCallbacksReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCommittedCallsReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaLabeledOuterReceiverReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaReceiverFixationThroughBodyReject.kt,
  tests/diagnostics/kotlin/11-call-application/AddAllOfMappedLambdaIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/BoundNamingAnotherTypeParameterIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/CallableReferenceDropsDefaultsIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversIr.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversPhases.kt,
  tests/diagnostics/kotlin/11-call-application/ContravariantReceiverBoundedByTypeParameterIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_bound-object-reference-predicate.kt,
  tests/pipeline/kotlin/01-expressions/expr_multiline_type_arguments.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_byte-literal-out-of-range.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_callable-ref-arity-mismatch.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_callable-ref-recovery.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_explicit-empty-parameter-list-takes-no-parameter.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_explicit-member-type-argument-mismatch.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_explicit-receiver.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_extension-invoke-of-a-function-value.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generic-call-callable-ref-joint-output-solve.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generic-call-extension-bound-callable-ref.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generic-call-inapplicable-overloaded-callable-ref.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generic-call-overloaded-bound-callable-ref.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generic-callback-labeled-return.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-errors.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_inherited-function-sam-parameter.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_integer-literal-takes-integral-parameter-type.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-generic-member-platform-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-generic-setter-flexible-listener.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-generic-setter-incompatible-listener.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-nullability-merge.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-specialized-nullability.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_mixed-java-mapped-kotlin-type-mismatch.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_nested-partial-call-match.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_receiver-spread-of-non-array.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_rigid-type-variable-argument-skips-function-typed-overload.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_stdlib-default-with-wrong-type.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_two-overloads-none-applicable.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_wrong-type-named-after-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_constructor-too-many-args.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_default-call-with-unknown-initializer.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_explicit-type-argument-recovery-and-mapping.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_generic-library-call-with-one-arity-match.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_source-overloads-with-defaults-are.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_stdlib-replace-char-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_stdlib-replace-explicit-argument.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_stdlib-replace-first-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_stdlib-replace-string-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_stdlib-split-vararg-defaults-are.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_string-replace-char-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_string-replace-explicit.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_string-replace-first-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_string-replace-text-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_unknown-receiver-member-call.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_unrelated_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/NullOnlyEqualitySmartcasts.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_mutable_source.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_written_by_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_qualified_and_unstable_flow.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableBranchValueNeedsSmartcast.kt,
  tests/layers/types/kotlin/SingletonQualifiedCallableReferences.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-overrides-kotlin-generic-nullability.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alias_carries_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alias_in_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_object_initializer_write.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-mapped-member-nullability.kt,
  tests/diagnostics/kotlin/11-call-application/ObjectReferenceIsBound.kt,
  tests/diagnostics/kotlin/11-call-application/NullableLambdaResultOfNestedCall.kt,
  tests/diagnostics/kotlin/11-call-application/InheritedFunctionValueSuspendSamConversion.kt,
  tests/diagnostics/kotlin/10-type-inference/OverloadedCallableReferencesWidenGenericResult.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_stdlib-reordered-arguments-are.kt,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/callable_references.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk_call.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs]

When no candidate of a scope-resolved Kotlin call passes applicability
on the mapped argument types, type inference MUST report K11003
InapplicableCandidate if a non-generic candidate, multiple generic
candidates, a generic candidate with resolved explicit type arguments
matching its type-parameter count, or a single classpath generic
candidate receiving a judgeable callable-reference argument accepts the
call's argument mapping, or when an overloaded callable reference with
complete known candidates fits no overload of a concrete expected
callable type. A direct lambda argument with a known incompatible
written input count is inapplicable, even when its body has an error. It
takes its extension receiver from the contextual function type. A
function value produced by a branch may instead use its first value
parameter for the receiver. If just one source generic candidate needs
inference and accepts the call's argument mapping, generic inference
owns constraint diagnostics. A selected call whose deferred value
argument is incompatible after builder completion MUST report K11003 at
that call. A proper argument constraint that contradicts a consistent
builder body component MUST make that candidate inapplicable and MUST
NOT be committed to the enclosing component during recovery. A
scope-resolved Kotlin candidate whose supplied arguments map to its
value parameters MUST remain eligible when all unbound parameters are
defaulted (including inherited defaults on overrides) or empty varargs.

## REQ-6104

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_wrong-type-named-after-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_constructor-too-many-args.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_library-extension-named-arguments-are.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_library-extension-unknown-named-argument.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_on-member.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_recovery.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_second-arg.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_unknown-callee.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_unknown-function-parameter.kt]

When a named argument's label matches no declared parameter of the
single Kotlin candidate (or of every candidate at the same argument
index and label) of a call, the type inference MUST report K11004
UnknownNamedArgument.

## REQ-6105

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/ArgumentPassedTwice_by-name.kt,
  tests/diagnostics/kotlin/11-call-application/ArgumentPassedTwice_library-extension-repeated-named-argument.kt,
  tests/diagnostics/kotlin/11-call-application/ArgumentPassedTwice_on-member.kt,
  tests/diagnostics/kotlin/11-call-application/ArgumentPassedTwice_positional-then-named.kt,
  tests/diagnostics/kotlin/11-call-application/ArgumentPassedTwice_recovery.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_wrong-type-named-after-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_constructor-too-many-args.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_missing-required-after-default.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_library-extension-named-arguments-are.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_unknown-callee.kt]

When a named argument or trailing lambda in a Kotlin call targets a
parameter already bound by a positional or another named argument, the
type inference MUST report K11005 ArgumentPassedTwice.

## REQ-6106

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/diagnostics/kotlin/11-call-application/AnvilReceiverBinaryCollection.kt,
  tests/diagnostics/kotlin/11-call-application/AnvilReceiverMappedCollection.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_mixed-java-mapped-kotlin-type-mismatch.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_constructor-too-many-args.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowed_inherited-java-bytecode.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowed_java-bytecode-named-arg-falls-back-to-kotlin-extension.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowed_on-java-method-second-arg.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowed_on-java-method-via-interface.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowed_on-java-method.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowed_recovery.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_java-override-of-kotlin-function.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_unknown-callee.kt]

When a Kotlin call passes a named argument to a candidate declared in
Java (source file or bytecode without Kotlin metadata) without
accessible Kotlin parameter names, and no applicable Kotlin candidate
accepts the call, the type inference MUST report K11006
NamedArgumentsNotAllowed. A Java override of a Kotlin function, a mapped
builtin's member included, MUST map named arguments using that
function's parameter names.

## REQ-6107

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_binary-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_mixing-named-and-positional-on-member.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_mixing-named-and-positional-three-args.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_mixing-named-and-positional.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_out-of-position.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_positional-in-the-parentheses.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_recovery.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_trailing-lambda-after-named-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_unknown-callee.kt]

When a positional argument inside the parentheses of a Kotlin call
follows a named argument that isn't in its own parameter's position, the
type inference MUST report K11007 MixingNamedAndPositionalArguments at
the positional argument. A lambda after the parentheses is not a
positional argument.

## REQ-6108

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-specialized-nullability.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_wrong-type-named-after-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_constructor-too-many-args.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_binary-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/NonVarargSpread_fixed-param.kt,
  tests/diagnostics/kotlin/11-call-application/NonVarargSpread_fixed-parameter.kt,
  tests/diagnostics/kotlin/11-call-application/NonVarargSpread_non-trailing-vararg-and-spread.kt,
  tests/diagnostics/kotlin/11-call-application/NonVarargSpread_on-member.kt,
  tests/diagnostics/kotlin/11-call-application/NonVarargSpread_recovery.kt,
  tests/diagnostics/kotlin/11-call-application/RecursionInInline_call-tower-review-diagnostics.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_unknown-callee.kt]

When a spread argument in a Kotlin call to a single resolvable candidate
(or to a call whose candidates declare no vararg parameter or all reject
the spread as non-vararg) falls outside that candidate's vararg
parameter, the type inference MUST report K11008 NonVarargSpread.

## REQ-6109

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_wrong-type-named-after-default.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_constructor-too-many-args.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_binary-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/SpreadOfNullableArray_fixed-then-vararg.kt,
  tests/diagnostics/kotlin/11-call-application/SpreadOfNullableArray_nullable-array.kt,
  tests/diagnostics/kotlin/11-call-application/SpreadOfNullableArray_on-member.kt,
  tests/diagnostics/kotlin/11-call-application/SpreadOfNullableArray_recovery.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_unknown-callee.kt]

When a spread argument targeting a Kotlin candidate's vararg parameter
has a nullable array type, the type inference MUST report K11009
SpreadOfNullableArray.

## REQ-6110

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/TailRecursionInTry_member-function.kt,
  tests/diagnostics/kotlin/11-call-application/TailRecursionInTry_no-return.kt,
  tests/diagnostics/kotlin/11-call-application/TailRecursionInTry_nowarn.kt,
  tests/diagnostics/kotlin/11-call-application/TailRecursionInTry_recursive-try-return.kt,
  tests/diagnostics/kotlin/11-call-application/TailRecursionInTry_suppressed.kt,
  tests/diagnostics/kotlin/11-call-application/TailRecursionInTry_unknown-callee.kt]

When a tailrec Kotlin function calls itself inside a try block, the flow
analysis MUST report K11010 TailRecursionInTry.

## REQ-6111

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_missing-required-after-default.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_binary-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgument_unknown-callee.kt,
  tests/diagnostics/kotlin/11-call-application/VarargOutsideParentheses_recovery.kt]

When a trailing lambda outside parentheses in a Kotlin call targets a
vararg parameter on every candidate, the type inference MUST report
K11011 VarargOutsideParentheses.
