---
artifact: requirements
topic: kotlin-diagnostics-resolution
revised: 2026-12-30
---

# Kotlin Diagnostics Resolution requirements

## REQ-5851

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/AnnotatedTypeRef_context_parameter.kt,
  tests/diagnostics/kotlin/06-resolution/AnnotatedTypeRef_function_parameter.kt,
  tests/diagnostics/kotlin/06-resolution/AnnotatedTypeRef_plain_parameter.kt,
  tests/diagnostics/kotlin/06-resolution/AnnotatedUnresolvedType.kt,
  tests/diagnostics/kotlin/06-resolution/AnonymousObjectClassifierScope.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeAnonymous.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeAnonymousInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/HeaderOnlyNestedNameIsUnresolved.kt,
  tests/diagnostics/kotlin/06-resolution/MemberAliasExpansionScope.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/HeaderScopeKeepsBodyNames.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorModifier_unresolved_type.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_unresolved_supertype.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_unresolved_nullable_and_qualified.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_unresolved_in_bound_and_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_typealias_recovery_resolves_nothing.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_syntax_error_in_type_position.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_type-parameter-as-qualifier.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_type-parameter-named-as-package.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_local_type_alias_names_a_type.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_cyclic_type_aliases.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_failed_alias_in_use.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_context_sensitive_tested_type.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_alias_of_an_interface.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_alias_as_qualifier.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_receivers_around_local_class.kt,
  tests/diagnostics/kotlin/06-resolution/QuotedTypeParametersAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/OversizedTypeAliasRecovery.kt]

When a named Kotlin type reference in a type position is not a type
parameter or classifier in scope there and resolves to no declaration,
the semantic analysis MUST report K06001 UnresolvedTypeRef. A class's
own nested classifiers are not in scope in its header. A modeled member
typealias with a failed expansion cannot be recovered merely by finding
its declaration name. An anonymous object body sees the classifiers it
declares or inherits. Its superclass constructor argument expressions
see inherited classifiers, while written supertype names retain the
outer header scope. With context-sensitive resolution enabled, a bare
name an `is` check or `is` condition tests is in scope when the tested
value's type nests it.

## REQ-5852

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/UnresolvedLabel_return_label_targets.kt,
  tests/crates/vlie-parser-tests/tests/it/kotlin_label_targets.rs]

When a Kotlin labeled return names a label that matches no explicit
label, no implicit label of a function literal or an anonymous function
and no name of a function around it, the semantic analysis MUST report
K06002 UnresolvedLabel. A function literal or an anonymous function with
an explicit label has no implicit one.

## REQ-5853

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a qualified Kotlin type reference names an entry of an enum
declaration, the semantic analysis MUST report K06003 EnumEntryAsType.

## REQ-5854

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/kotlin_api.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnstableReceiverNeedsSmartcast.kt,
  tests/diagnostics/kotlin/10-type-inference/KotlinRawStarAndFunctionSamNearMissFires.kt,
  tests/crates/vlie-declaration-tests/tests/it/kotlin_metadata_alias_lowering.rs,
  tests/crates/vlie-declaration-tests/tests/it/kotlin_type_aliases.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/declaration_erasure_and_scope.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/scope_resolution.rs,
  tests/diagnostics/kotlin/06-resolution/AnvilReceiverLegacyDefaultForwarders.kt,
  tests/diagnostics/kotlin/06-resolution/AnvilReceiverMiscControls.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionBinaryCallablesUnavailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionCompetingOverloads.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionCompetingOverloadsAvailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionDefaultsToLanguageVersion.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionEnumEntries.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionGetterOnlyWriteAndReference.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionHiddenOverride.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionObjectMemberImport.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionSourceCallablesUnavailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionStdlibAvailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionStdlibUnavailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionSupertypeConstructors.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionTypeAliasExpansion.kt,
  tests/diagnostics/kotlin/06-resolution/CallableReferenceLhsNotAClass_unknown_constructor.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionLateinitGetterIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionBoundExtensionReceiverResultIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_function_typed_property_call.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionTypeExtensionReceiverResultIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/JavaEnumEntriesIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/JavaEnumEntriesIsReadOnly.kt,
  tests/diagnostics/kotlin/06-resolution/JavaEnumEntriesShadowedByFieldIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/KspReceiverLexical.kt,
  tests/diagnostics/kotlin/06-resolution/LeakCanaryReceiverCallbacks.kt,
  tests/diagnostics/kotlin/06-resolution/LeakCanaryReceiverNested.kt,
  tests/diagnostics/kotlin/06-resolution/NestedClassViaInstance_qualified_nested_class_constructor_calls.kt,
  tests/diagnostics/kotlin/06-resolution/NestedMappingReceivers.kt,
  tests/diagnostics/kotlin/23-exceptions/ThrowableTypeMismatch_catch_throwable_subtype.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_selector_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_and_implication.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_identity_boundaries.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_alias_written_by_closure.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_qualified_and_unstable_flow.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorModifierRequired_unknown_operand.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_nested_safe_cast_proves_nothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/BareGenericAliasCastsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-atom-object-argument-missing-member.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaBodyConstructsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaBodyConstructsRejectWrongMembers.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaConstructorArgumentsConstrainBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCrossBodyDelegation.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaReceiverFixationThroughBody.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaDelegateAccessRejectWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaVariantReceiverRejectWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedCallbackReceiverIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNestedCallbackReceiverReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaForwardedCallbackInputReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaExplicitStubReceiverUnknown.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaConstructorArgumentsRejectWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRelatedBuilderVariablesAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRelatedBuilderVariablesRejectWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsRejectWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/StoredExtensionReferenceIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/MappedJvmSuperScope.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_postponed-atom-receiver-missing-member.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_type_alias_expression_identity.kt,
  tests/diagnostics/kotlin/10-type-inference/AnvilReceiverSequenceSeed.kt,
  tests/diagnostics/kotlin/10-type-inference/CallableReferenceCalledOnAReceiver.kt,
  tests/diagnostics/kotlin/10-type-inference/CallableReferenceHasItsReflectionMembersIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_type_alias_declaration_identity.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_type_alias_argument_and_nullability_are_kept.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_unresolved_member.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_unresolved_bare_name.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_type_alias_member_use.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_library_type_alias_unknown_member.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_library_type_alias_member_use.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_init_block_sees_constructor_parameters.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_callable_reference_type_parameter.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_callable_reference_primitive_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_callable_reference_local_extension.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_callable_reference_intersection_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_callable_reference_inferred_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_callable_reference_implicit_type_parameter.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_callable_reference_function_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_callable_reference_array_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasBodyTypesKeepArgumentsIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/TimerTaskReceiverIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaAssignmentRejectsWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRejectedCandidateRejectsWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNullableOpenArgumentsReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCommittedCallsReject.kt,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs]

When a Kotlin callee, bare name, qualifier segment, member access, or
callable reference resolves to no candidate in a complete resolution
tower, the type inference MUST report K06004 UnresolvedReference.

## REQ-5855

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_value_class.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_sibling_recovery.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_same_name_factory_function.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_java_record.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_java_class_file.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_interface.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_enum_class.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_builtin_any.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_abstract_class.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_kinds_are_values.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_companion_value_is_not_its_class_type_flagged.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_companion_value_has_companion_type.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_unit_as_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_builtin_as_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_as_local_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_as_expression_body.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_as_argument.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_builtin_companion_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_bare_companion_value.kt,
  tests/diagnostics/kotlin/06-resolution/NestedClassViaInstance_classifier_in_parentheses_is_a_qualifier.kt,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_public.rs]

When a Kotlin name in bare value position resolves only to a classifier
that is not an object, type inference MUST treat the classifier as a
value only through its companion object and MUST report K06009
NoCompanionObject (REQ-9947) when the classifier is proven to have none.
Type inference MUST NOT report K06005 ResolutionToClassifier for that
condition, because `kotlinc` 2.x reports `NO_COMPANION_OBJECT` for a
standalone classifier and reserves `RESOLUTION_TO_CLASSIFIER` for call
resolution.

## REQ-5856

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin nested class is reached, as a reference or a constructor
call, through a receiver that is an instance value rather than a static
type reference, the type inference MUST report K06006
NestedClassViaInstance.

## REQ-5857

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/FunctionExpected_invoke_non_callable_local_val.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_non_invokable_value_does_not_hide_function.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_property_that_cant_be_invoked.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_uncallable_local_hides_no_function.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_values_whose_invoke_takes_no_lambda_hide_no_function.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_values_with_no_invoke_hide_no_function.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_values_with_no_invoke_hide_no_receiver_function.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_local_extension_functions_take_their_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_qualified_call_beside_same_named_value.kt,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs]

When a Kotlin call's callee is a value whose fully known type is neither
a function type nor reachable by any invoke member or extension, the
type inference MUST report K06007 FunctionExpected.

## REQ-5858

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/member_signatures.rs,
  tests/crates/vlie-inference-bodies-tests/src/former_body_inference/mixed_language.rs,
  tests/crates/vlie-inference-bodies-tests/src/former_body_inference/overloads_and_callbacks.rs,
  tests/crates/vlie-tests/tests/it/kotlin_source_sets.rs,
  tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_multifile_overload.rs,
  tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  tests/diagnostics/kotlin/03-imports-and-packages/ConflictingImport_continues_after_conflict.kt,
  tests/diagnostics/kotlin/06-resolution/BinaryRecursiveBoundOverloadsAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/CallableReferenceExtensionReceiverSpecificity.kt,
  tests/diagnostics/kotlin/06-resolution/CallableReferencesInStringParsingAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/ContravariantCallableReferenceConjunctionIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionReceiverExtensionAmbiguity.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionReceiverExtensionOverloads.kt,
  tests/diagnostics/kotlin/06-resolution/JavaEnumSetFixedArityOfIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/JavaGenericSamListPlusReferenceIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/JvmPrimitiveOverloadSpecificity.kt,
  tests/diagnostics/kotlin/06-resolution/LeakCanaryReceiverCallbacks.kt,
  tests/diagnostics/kotlin/06-resolution/LocalCallableReferenceReceiverSpecificity.kt,
  tests/diagnostics/kotlin/06-resolution/LowPriorityFunctionBesideConstructorIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LowPriorityMemberYieldsToFartherFunctionIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LowPriorityYieldsInEveryScopeIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/NullIndexedAssignmentSelectsNullableOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_review.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_review_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_collection_bound_receiver_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_collection_bound_receiver_intersect.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_distinct_source_library_import.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_duplicate_import_paths.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_equally_specific_extensions.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_expect_actual_alias_signature.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_expect_actual_callable_identity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_expect_actual_callable_identity_own_file.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_expect_actual_typealias_identity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_function_typed_overload_is_more_specific.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_library_extension_receiver_overloads.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_overload_prefers_fewer_omitted_defaults.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_refining_output_genuine_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_refining_output_identity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_reordered_overloads_are_ambiguous.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_star_import_tiers.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_star_imported_binary.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_star_imported_object.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_star_imported_operand.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_star_imported_tested_type.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_star_imported_type.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_specific_overload_beats_self_bounded_one.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_string_contains_char.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_string_contains_regex.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_string_contains_string.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadedReferenceAfterSafeCall.kt,
  tests/diagnostics/kotlin/06-resolution/PropertyReferenceDelegateOverloadsAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/PropertyReferenceReceiversSelectOverloadsAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/RecursiveBinaryBoundOverloadsAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/TrimReferencesOnInferredCollectionReceivers.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_bounded_receiver_java_interop.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_library_extension_array_bound_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_library_extension_array_sort.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_library_extension_double_extrema.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_library_extension_int_extrema.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_library_extension_other_extrema.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_library_extension_regex_split.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_bounded_receiver_recovery_and_mismatch.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_call_tower_review_cascade.kt,
  tests/diagnostics/kotlin/06-resolution/UnsignedRangeEndpointToStringIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ValueClassOverrideIsOneMember.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_sum-of-callback-inputs.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_generic-companion-call-overloaded-reference.kt,
  tests/diagnostics/kotlin/10-type-inference/UnsolvedCallableTargetInUnitElvisIsClean.kt,
  tests/layers/types/kotlin/CallTowerLibrarySpecificity.kt,
  tests/layers/types/kotlin/FunctionReceiverExtensionOverloads.kt,
  tests/layers/types/kotlin/GenericCompanionCallOverloadedReference.kt,
  tests/layers/types/kotlin/CollectionBoundReceiverIntersect.kt,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/callable_references.rs]

When two or more Kotlin overload candidates are applicable to a call's
inferred argument types and Kotlin's specificity rules yield no unique
most specific candidate, the type inference MUST report K06008
OverloadResolutionAmbiguity. Repeated paths to the same declaration,
including its compiled facade and a paired expect/actual callable, MUST
contribute one candidate. An extension whose resolved receiver does not
accept the parameterized function signature of the actual receiver MUST
NOT contribute to ambiguity, including function aliases and
function-type bounds. Semantic analysis reports classifier ambiguity at
a type, annotation, or context-sensitive type test when the winning
scope contains multiple distinct classifiers. A conflicting explicit
import is reported at the import under K03005.

When star imports of a file give a Kotlin classifier name several
different classes or typealiases and no nearer scope declares it, Vlie
MUST report K06008 once at each use of the name that kotlinc reports as
ambiguous.

## REQ-5860

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ExpressionExpectedPackageFound_package_in_expression_position.kt,
  tests/diagnostics/kotlin/06-resolution/PackageSpellingOfComputedReceiverIsClean.kt]

When a Kotlin dotted path in value position names a package as a whole
and no type, the semantic analysis MUST report K06010
ExpressionExpectedPackageFound.

## REQ-5861

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ActualExtensionPropertyOfAnotherReceiverFiresOnce.kt,
  tests/diagnostics/kotlin/06-resolution/BareMemberExtensionTakesImplicitReceiver.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionOnImplicitDispatchReceiverOfOtherReceiverFires.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionPropertyFromAnotherFileOnOtherReceiverFires.kt,
  tests/diagnostics/kotlin/06-resolution/GenericReceiverExtensionChains.kt,
  tests/diagnostics/kotlin/06-resolution/InheritedMemberExtensionsOfOtherReceiversFire.kt,
  tests/diagnostics/kotlin/06-resolution/MemberExtensionOfGenericReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/MemberExtensionTakesDispatchArgument.kt,
  tests/diagnostics/kotlin/06-resolution/StandaloneReferenceIsReflective.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_actual_of_another_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_of_another_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_of_another_receiver_safe_call.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extensions_of_other_receivers_fire_none_applicable.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_receiver_meets_type_parameter_bounds.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_receiver_type_argument.kt,
  tests/diagnostics/kotlin/10-type-inference/DependentCapturedEnumExtension.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_wrong_receiver_extension.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_default_import_of_another_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/WrongReceiverCandidateResult.kt,
  tests/diagnostics/kotlin/06-resolution/WrongReceiverThroughSafePropertyAccess.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderReceiverFixesTypeVariable.kt,
  tests/diagnostics/kotlin/11-call-application/StarProjectedReceiverBoundedByTypeParameterIsClean.kt,
  tests/crates/vlie-tests/tests/it/multiplatform.rs]

When an access through a receiver, a property read or write or a call,
finds no member and no extension in scope that takes the receiver, the
type inference MUST report K06011 UnresolvedReferenceWrongReceiver when
exactly one extension of the name is in a scope other than the default
imports, and K11003 InapplicableCandidate when several are. A property
access MUST count the extension properties and functions of the name,
and a call the extension functions. Extensions of the name that only
default imports bring in MUST leave the access to K06004
UnresolvedReference.

## REQ-5862

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/callable_references.rs]

When an unqualified Kotlin callable reference names an annotation class
constructor, the type inference MUST report K06012
CallableReferenceLhsNotAClass.

## REQ-5863

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/06-resolution,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a named Kotlin import resolves to a class present in the classpath
index whose class file fails to parse, the import map MUST report K06013
DeserializationError.

## REQ-5864

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_query_api/class_loading.rs,
  tests/diagnostics/kotlin/06-resolution/MissingDependencyClass_unused_import_negative.kt,
  tests/diagnostics/kotlin/06-resolution/MissingDependencyClass_superclass.kt,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin class inherits a loadable classpath class whose immediate
superclass or interface is absent from both source and the classpath of
the reading file's compilation, inheritance analysis MUST report K06014
MissingDependencyClass at the subclass header. An unused import MUST NOT
report K06014.

## REQ-5865

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguity_component_n.kt,
  tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguity_has_next.kt,
  tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguity_iterator.kt,
  tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguity_script_hasnext.kt,
  tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguity_script_iterator.kt]

When a Kotlin delegate, for-loop, or destructuring convention function
resolves to two or more arity-applicable members in the receiver's
member closure, the type inference MUST report K06015
ConventionCallAmbiguity.

## REQ-5866

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_binary_imported_leaf_identity.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_class_member.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_compatible_ordinary_value.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_enum_companion_extension_when_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_feature_disabled.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_feature_enabled.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_local_val.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_parameter.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_recovery_after_arm.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_sealed_when_callable_names.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_sealed_when_imported_same_leaf.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_sealed_when_top_level_value_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceEnumImports.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_sealed_when_transitive_ambiguity.kt,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs]

When `ContextSensitiveResolutionUsingExpectedType` is enabled and a bare
Kotlin `when` arm names an enum constant of the subject's type or a
singleton object subtype of the subject's sealed type (direct or through
sealed intermediates), and also denotes a distinct local, parameter,
captured local, value member, or top-level property whose known type is
not a subtype of the subject type, type inference MUST report K06016
ContextSensitiveResolutionAmbiguity. For a sealed-object shorthand, a
distinct visible classifier value also conflicts when ordinary scope
supplies no value candidate and its known type is not a subtype of the
subject type. An ordinary value whose type satisfies the subject type
MUST win without ambiguity.

## REQ-5867

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/AmbiguousContextArgument_call_tower_review_context.kt]

When more than one context parameter of the nearest enclosing Kotlin
function matches a context parameter required by a called function, the
type inference MUST report K06017 AmbiguousContextArgument.

## REQ-9947

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_public.rs,
  tests/diagnostics/kotlin/06-resolution/NestedClassViaInstance_classifier_in_parentheses_is_a_qualifier.kt,
  tests/diagnostics/kotlin/06-resolution/NestedClassViaInstance_nested_class_static_chain.kt,
  tests/diagnostics/kotlin/06-resolution/NestedClassViaInstance_nested_class_via_type_name.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_bare_companion_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_builtin_companion_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_as_argument.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_as_expression_body.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_as_local_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_builtin_as_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_classifier_unit_as_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_companion_value_has_companion_type.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_companion_value_is_not_its_class_type_flagged.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_kinds_are_values.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_nested_companion_value.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_abstract_class.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_builtin_any.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_enum_class.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_interface.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_java_class_file.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_java_record.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_same_name_factory_function.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_sibling_recovery.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_no_companion_value_class.kt,
  tests/crates/vlie-tests/tests/it/multiplatform.rs]

When a Kotlin expression is a class, interface, or enum class name with
no companion object standing where a value is expected (such as
`val x = Foo` or `val x = Outer.Nested`), type inference MUST report
K06009 NoCompanionObject at that name.

A classifier that has a companion object (such as `String`) is a valid
value expression and MUST NOT trigger K06009. A member access through a
class name without a companion object MUST NOT trigger K06009 unless the
selected nested classifier itself stands in value position. `kotlinc`
reports an unresolved reference for a missing member.

## REQ-9948

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/CompanionExtensionOnClassName.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionExtensionOnClassNameBinary.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_class_name_companion_callbacks_and_java_getters.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_class_name_reaches_its_companion_past_instance_members.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_companion_nested_class.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_enum_constructor_property.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_unresolved_member_on_entry_property.kt]

When a Kotlin member read or call uses the name of a class, interface or
enum class as its receiver, as in `Foo.bar` or `J.stat()`, type
inference MUST select only among the class's static members, its nested
classifiers, and the members and extensions of its own companion object,
the inherited ones included. An instance member MUST neither answer the
access nor hide a companion member. When nothing there takes the name
and the closures of the class and of its companion are fully known, type
inference MUST report an unresolved reference at the access.

kotlinc 2.x reports `UNRESOLVED_REFERENCE` there, for a Kotlin class and
a Java one alike, because a class name is no instance of the class. A
superclass's companion object isn't reached through a subclass's name. A
Java static getter `getStat()` gives no property `stat`, since Kotlin
reads only instance getters as properties.
