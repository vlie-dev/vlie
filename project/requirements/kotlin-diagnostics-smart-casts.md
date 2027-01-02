---
artifact: requirements
topic: kotlin-diagnostics-smart-casts
revised: 2026-12-30
---

# Kotlin Diagnostics Smart Casts requirements

## REQ-6401

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/JavaBytecodeUnannotatedParamAcceptsNullableVar.kt,
  tests/diagnostics/kotlin/17-smart-casts/JavaSourceUnannotatedParamAcceptsNullableVar.kt,
  tests/diagnostics/kotlin/17-smart-casts/KotlinBinaryDefaultAndVarargSmartcastDemand.kt,
  tests/diagnostics/kotlin/17-smart-casts/LambdaReturnOwnershipSmartcastDemand.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_implicit_invoke.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_constructor_property_invoke.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_enclosing_receiver_only.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_mutable_lambda_receiver_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_intermediate_chain.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_named_nullable_argument.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_non_null_parameter.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_non_null_parameter_named.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_non_null_type_test.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_nullable_use.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_nullable_use_in_java_call.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_qualified_leaf.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_qualified_leaf_safe_cast.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_this_qualified.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_unqualified_read.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_unqualified_read_and_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/QualifiedStablePropertyCallApplicability.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_null_result.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_null_result_safe_call_result_proves_nothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_call_result.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableReceiverNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableReceiverTakenByDeclaredTypeIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableSmartcastNotDemandedByNullableOrPlatformTarget.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableSuperclassArgument.kt,
  tests/layers/types/kotlin/UnstableArgumentScopeTower.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentOfLocalCallableIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentOfLocalCallableNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentTakenInOuterScopeIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableBranchValueNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableBranchValueTakenByDeclaredTypeIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_qualified_and_unstable_flow.kt,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application/receiver_stability.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/when_facts.rs]

When a Kotlin read needs a smart cast on a member property declared var,
the type inference MUST report K17001
MutablePropertySmartcastImpossible. A use that takes the declared type
of the property needs no smart cast, also when the property gives a
branching expression its value, and a function further out that takes it
MUST be called before a nearer one that doesn't.

## REQ-6402

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossible_explicit_default_getter.kt,
  tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossible_nullable_when_subject.kt,
  tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossible_this_qualified.kt,
  tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossible_unqualified_read.kt,
  tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossible_unqualified_read_and_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_implicit_invoke.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_qualified_and_unstable_flow.kt,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application/receiver_stability.rs]

When a Kotlin read needs a smart cast on a val member property with a
custom getter, the type inference MUST report K17002
CustomGetterSmartcastImpossible. An explicit default getter without a
body preserves the stability of a final val.

## REQ-6403

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossible_this_qualified.kt,
  tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossible_unqualified_read.kt,
  tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossible_unqualified_read_and_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableSmartcastNotDemandedByNullableOrPlatformTarget.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_implicit_invoke.kt,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation.rs]

When a Kotlin read needs a smart cast on a delegated val member property
without a custom getter, the type inference MUST report K17003
DelegatedPropertySmartcastImpossible.

## REQ-6404

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/diagnostics/kotlin/06-resolution/KspReceiverLexical.kt,
  tests/diagnostics/kotlin/17-smart-casts/KotlinBinaryDefaultAndVarargSmartcastDemand.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_implicit_invoke.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenDelegatedPropertyReadIntoItsLoopVariableIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenNullablePropertyToStringIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossible_abstract_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossible_interface_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossible_open_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossible_override_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableSmartcastNotDemandedByNullableOrPlatformTarget.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossible_this_qualified.kt]

When a Kotlin read needs a smart cast on an open or abstract val member
property with no custom getter or delegate, the type inference MUST
report K17004 OpenPropertySmartcastImpossible. A property of an
interface is open, and an `override` property is open unless it is
`final` or its class can't be subclassed.

## REQ-6405

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/refinements/captured_writes.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/concurrent_lambdas.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/facts.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/later_writes.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/object_bodies.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/resolution_order.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/stored_types.rs,
  tests/diagnostics/kotlin/17-smart-casts/AliasIdentityWritesAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/AliasStableAtItsGuardIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedInferredAliasNearMissIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVarAssignedAndReadInSameLambda.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableBesideLocalFunction.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_alias_guarded_elsewhere.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_anonymous_object_in_place_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_anonymous_object_method_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_anonymous_object_method_write_edit.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_closure_in_anonymous_object_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_lambda_to_library_function.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_lambda_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_lambda_write_in_string_template.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_lambda_write_null_checked.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_lambda_write_type_test_demand.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_local_class_member_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_local_function_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_nested_anonymous_object_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_nested_lambda_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_nested_lambda_write_in_place.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_nullable_use.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_before_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_reported_once.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableReceiverNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_in_earlier_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_in_earlier_closure_member_read_order.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_in_in_place_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_in_later_argument.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_receiver_of_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_same_named_member_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_shadowed_in_member_body.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_breaking_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_breaking_write_completed_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_preserving_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_unknown_stored_type.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_value_stored_in_member_body.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_written_after_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_written_in_in_place_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alias_carries_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alias_in_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_explicit_null_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableBranchValueNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_and_implication.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_as_receiver.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_at_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_of_mutable_source.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_written_by_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_written_by_closure_nullable_property.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_captured_inferred_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_read_alias.kt,
  tests/diagnostics/kotlin/17-smart-casts/WriteOffTheClosurePathIsClean.kt,
  tests/layers/types/kotlin/CapturedVariableCompletedTypes.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_identity_boundaries.kt]

When a Kotlin read needs a smart cast on a local var that a closure
reassigns from outside its declaring scope, and the read comes after
that closure starts or sits inside a closure that doesn't run in place,
and a relevant reassignment can break the narrowing, type inference MUST
report K17005 CapturedVariableSmartcastImpossible. A closure is a lambda
or local function in the same body, a method of an anonymous object or
any member body of a local class declared in the body, or a closure
inside one of those member bodies. A write directly in an anonymous
object's `init` block, property initializer or accessor is not in a
closure, but it can break a smart cast in another part of the same
object. A write in a lambda argument of a call can break a smart cast in
any other function inside the operands of that call, whether or not the
lambdas run in place. A read in the supertype arguments of an anonymous
object is in a closure that doesn't run in place. A lambda argument
enters after its call's other arguments, and it runs in place when its
callee declares `callsInPlace` for it or inlines it. Any other read
keeps its smart cast. An explicit `!!` on a captured nullable local MUST
accept its declared type when the only refinement needed is
non-nullness, including after a type test. Its non-null result MUST
satisfy the consuming expression's type requirements.

A smart cast MUST remain stable when every relevant capturing
reassignment stores a subtype of its narrowed type. This rule applies to
each closure kind in body-resolution order, including member reads and
delayed lambda arguments. A candidate with no type at the read,
including an augmented assignment that selects an assignment operator,
does not establish preservation. An update operator callable on the
declared receiver MUST NOT demand its narrowing when the same operator
applies to that type. A resolved erroneous type MUST NOT add a stability
diagnostic. Flexible platform types participate in the subtype check.
The inferred type of a direct untyped copy requires variable identity
stability, independently of whether capturing writes preserve the
narrowed type.

An unstable alias MUST establish no guard fact about the alias or its
source. Candidate facts proved through another stable place or before a
closure are subject to typed read stability, including relevant writes
that can occur after the closure is declared.

## REQ-6406

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_lambda_write_null_checked.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_before_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_in_earlier_closure_member_read_order.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_in_in_place_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_breaking_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_preserving_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_value_stored_in_member_body.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_anonymous_object_method_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_explicit_null_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_lambda_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_lambda_to_library_function.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_reported_once.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_lambda_write_and_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_local_function_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_read_in_earlier_closure.kt,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation/captured_flow.rs,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_non_function_supertype.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_star_function_supertype.kt]

When a bare Kotlin call invokes a local var whose smart cast REQ-6405
judges unstable at the call, and its narrowing is required for the
callee to have a non-null function type, the type inference MUST report
K17006 SmartcastImpossibleOnImplicitInvokeReceiver. Invoking the
non-null result of an explicit assertion (`g!!()`) MUST remain valid
when the call otherwise satisfies the function type.

## REQ-6407

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/CrossModulePropertySmartcastImpossible_binary_val.kt,
  tests/diagnostics/kotlin/17-smart-casts/CrossModulePropertySmartcastImpossible_inherited_this_qualified.kt,
  tests/diagnostics/kotlin/17-smart-casts/CrossModulePropertySmartcastImpossible_plain_java_field.kt,
  tests/diagnostics/kotlin/17-smart-casts/JasyncReceiverStartup.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_implicit_invoke.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_non_null_type_test.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentTakenByDeclaredTypeIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableSubjectAsMapIndexIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_qualified_and_unstable_flow.kt]

When a Kotlin read needs a smart cast on a Kotlin property declared in
classpath bytecode rather than workspace source, the type inference MUST
report K17007 CrossModulePropertySmartcastImpossible. A call argument
needs one only when no function in scope takes its declared type: an
extension that takes that type MUST be called before a member that
doesn't.

A local or anonymous class declared in a body MUST retain the source
stability rules for that body's module.
