---
artifact: requirements
topic: kotlin-diagnostics-nullability
revised: 2026-12-31
---

# Kotlin Diagnostics Nullability requirements

## REQ-6151

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_java-generic-target-fallback-mismatch.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_java-generic-nullable-result.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_unknown-result.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_nullable-member-call-to-non-null.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_nullable-call-to-non-null.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_java-not-null-type-variable.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-specialized-nullability.kt]

When a Kotlin initializer that is a call has a nullable type assignable
to the non-null declared type except for nullability, the type inference
MUST report K12001 NullabilityMismatch.

## REQ-6152

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/NullForNonNullType_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_null-literal-for-non-null-primitive.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_null-literal-for-non-null-local.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_null-expression-body-for-non-null-return-type.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_binary-type.kt,
  tests/crates/vlie-declaration-tests/tests/it/bytecode_bound_variables.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_provider/bytecode.rs,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_jsr305-unknown-meta.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_jsr305-unknown-default.kt,
  tests/crates/vlie-analysis-tests/tests/it/java_nullability.rs,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-overrides-kotlin-generic-nullability.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-specialized-nullability.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_unresolved_type_in_safe_cast.kt]

When a null literal is the initializer, returned value, or expression
body for a Kotlin declared type that is non-null, the type inference
MUST report K12002 NullForNonNullType. The same code MUST report at a
null argument with a concrete non-null expected parameter type of the
single mapped recovery candidate, including the element of a vararg.

## REQ-6153

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnexpectedSafeCall_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/UnexpectedSafeCall_super-qualified-safe-call.kt,
  tests/diagnostics/kotlin/12-nullability/UnexpectedSafeCall_super-safe-call.kt]

When a Kotlin safe call has super, plain or labeled, as its receiver,
the type inference MUST report K12003 UnexpectedSafeCall.

## REQ-6154

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/ClassifierQualifierSmartCasts.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_classifier_qualifier_distinct_receivers.kt,
  tests/diagnostics/kotlin/06-resolution/KspReceiverLexical.kt,
  tests/diagnostics/kotlin/06-resolution/LeakCanaryReceiverNested.kt,
  tests/diagnostics/kotlin/06-resolution/NullableAliasLocalUseIsFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitItOnAReceiverFires.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasBodyTypesKeepArgumentsIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_java-generic-target-fallback-mismatch.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-tower.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-type-parameter-to-string-safe-let.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-type-parameter-unsafe-member.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_binary-member.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_binary-record-accessor.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_enclosing-builtin-member-extension.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_infer-check-not-null-stdlib.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_infer-check-not-null.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-annotation-family-nullability.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-nullable-bounds.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_non-null-receiver-extension-call.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-keys-and-completed-function-results.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-receiver-extension-call.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_on-nullable-param.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unknown-receiver.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unsafe-extension-property-dispatch.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unsafe-method-call-on-nullable.kt,
  tests/diagnostics/kotlin/17-smart-casts/AliasIdentityWritesAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/AliasStableAtItsGuardIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedInferredAliasNearMissIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_reported_once.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_enclosing_receiver_only.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_mutable_lambda_receiver_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableReceiverNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_lambda_to_library_function.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_local_function_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_nested_lambda_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/NullOnlyEqualitySmartcasts.kt,
  tests/diagnostics/kotlin/17-smart-casts/TypeMismatch_cast_exception_flow.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_and_implication.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_as_receiver.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_at_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_identity_boundaries.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_mutable_source.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_written_by_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_written_by_closure_nullable_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion_do_while_skipped_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_break_before_assertion_inline_loop_exit_before_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_captured_inferred_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_dead_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_disjunction_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_do_while_reachable_exits.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_elvis_boolean_and_safe_call_boundaries.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_empty_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_inline_loop_exit_after_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_back_edge_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_compound_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_qualified_and_unstable_flow.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_reassigned_local.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_read_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_short_circuit_and_elvis_in_dead_code.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_alternative_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_boolean_subject.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_when_join_without_else.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_while_conjunction_reassignment.kt,
  tests/diagnostics/kotlin/46-nullness/JavaGenericMemberPlatformReads.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nested-result-sequence-map-not-null.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unsafe-call-on-nullable-map-element.kt,
  tests/crates/vlie-inference-call-completion-tests/src/receiver_boundaries.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch/values.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs]

When a Kotlin member call or property access without a safe call or
non-null assertion has a local or parameter receiver whose flow-narrowed
type is nullable, the type inference MUST report K12004 UnsafeCall for
an access to a resolved member or an extension that requires a non-null
receiver. Recovery through a selected lexical receiver-function value
MUST also report K12004 when only a non-null version of the written
receiver fits its receiver slot. An unresolved member MUST NOT produce
K12004 solely because its receiver is nullable. A completed generic call
with known inferred type arguments and a nullable result MUST also
report K12004 when accessed without a safe call or non-null assertion. A
member extension property whose selected implicit dispatch receiver is
nullable MUST also report K12004 when no safe declaration applies.

A resolved property, an explicit cast or a fully attributed branch
result with a grounded nullable type MUST report K12004 when
dereferenced without a safe call and no selected extension accepts the
nullable receiver.

## REQ-6155

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_built-in-arithmetic-follows-kotlin-promotion.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unknown-receiver.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeOperatorCall_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeOperatorCall_unsafe-arithmetic-on-nullable.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeOperatorCall_unsafe-comparison-on-nullable.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_back_edge_types.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeOperatorCall_unsafe-index-on-nullable.kt]

When the left operand of a Kotlin arithmetic or ordering operator, the
target of an increment or decrement, or the base of an index has a
flow-narrowed nullable type and no operator extension in scope accepts
that type, the type inference MUST report K12005 UnsafeOperatorCall.

## REQ-6156

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeImplicitInvokeCall_unsafe-implicit-invoke-on-nullable.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_lambda_to_library_function.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_lambda_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_lambda_write_and_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_local_function_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_reported_once.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_written_by_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeImplicitInvokeCall_narrowed_receiver.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeImplicitInvokeCall_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeImplicitInvokeCall_selected_nullable_operator_result.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unknown-receiver.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-errors.kt,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch/implicit.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch/values.rs,
  tests/crates/vlie-inference-call-completion-tests/src/receiver_applicability.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation/captured_flow.rs,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_star_function_supertype.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeImplicitInvokeCall_nullable_local_falls_back_to_function.kt]

When Kotlin code invokes a local or grounded expression whose
flow-narrowed type is a nullable function type without an explicit
invoke and no applicable declaration accepts the nullable receiver, the
type inference MUST report K12006 UnsafeImplicitInvokeCall.

## REQ-6158

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-receiver-extension-call.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_on-nullable-param.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unknown-receiver.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unsafe-method-call-on-nullable.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeInfixCall_binary-infix.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeInfixCall_on-nullable-local.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeInfixCall_recovery.kt,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch/values.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs]

When a Kotlin infix call has a receiver whose flow-narrowed type is
nullable, type inference MUST report K12008 UnsafeInfixCall instead of
K12004 unless an in-scope extension of that name accepts the actual
nullable receiver.

## REQ-6159

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceNullableCalls.kt,
  tests/diagnostics/kotlin/12-nullability/IteratorOnNullable_param.kt,
  tests/diagnostics/kotlin/12-nullability/IteratorOnNullable_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/IteratorOnNullable_var.kt,
  tests/diagnostics/kotlin/12-nullability/IteratorOnNullable_with-label.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unknown-receiver.kt]

When a Kotlin for loop iterates a local or parameter whose flow-narrowed
type is nullable and no applicable iterator extension accepts the
receiver, type inference MUST report K12009 IteratorOnNullable.

## REQ-6160

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceNullableCalls.kt,
  tests/diagnostics/kotlin/12-nullability/ComponentFunctionOnNullable_param.kt,
  tests/diagnostics/kotlin/12-nullability/ComponentFunctionOnNullable_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/ComponentFunctionOnNullable_triple.kt,
  tests/diagnostics/kotlin/12-nullability/ComponentFunctionOnNullable_var.kt,
  tests/diagnostics/kotlin/12-nullability/TypedReceiverConformanceInvalidComponents.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unknown-receiver.kt]

When a Kotlin destructuring declaration destructures a local or
parameter whose flow-narrowed type is nullable, and at least one
component requires a non-null receiver, type inference MUST report
K12010 ComponentFunctionOnNullable once for the declaration. An
applicable nullable-receiver extension satisfies its component.

## REQ-6161

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeCall_unknown-receiver.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCallableReference_on-nullable-param.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCallableReference_on-nullable-var.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCallableReference_recovery.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCallableReference_to-method-on-nullable-param.kt]

When a Kotlin bound callable reference is taken on a local or parameter
receiver whose flow-narrowed type is nullable, the type inference MUST
report K12011 UnsafeCallableReference.

## REQ-6191

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_nowarn.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_redundant-nullable-does-not-suppress-errors.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_redundant-nullable-double.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_redundant-nullable-extension-receiver.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_redundant-nullable-receiver-function-type.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_redundant-nullable-single.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_redundant-nullable-suspend-paren.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_redundant-nullable-suspend-receiver.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_redundant-nullable-triple.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/DuplicateLabel_beside_errors.kt,
  tests/diagnostics/kotlin/12-nullability/NullableTypeMultiple_suppressed.kt]

When a Kotlin type carries more than one nullability marker, the parser
MUST report the warning K12012 NullableTypeMultiple at each redundant
marker.

## REQ-6192

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/NestedMappingReceivers.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_class_literal_java_property_types_as_class.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback-java-generic-rigid-and-target-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_declared-return-type-guides-generic-calls.kt,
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
  tests/diagnostics/kotlin/46-nullness/ToStringInheritedFromObjectIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-specialized-nullability.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-annotation-family-nullability.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_hidden-receiver-property-getter.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_sam-constructor-lambdas-take-the-interfaces-parameters.kt]

When a Java platform-typed value flows into a non-null Kotlin receiver,
initializer, reassignment, or return position, the type inference MUST
report the configurable warning K46001 PlatformTypeCoercion. The result
of a member that a class inherits from `java.lang.Object` and
`kotlin.Any` declares is no platform type.
