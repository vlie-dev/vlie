---
artifact: requirements
topic: kotlin-diagnostics-overriding
revised: 2026-12-31
---

# Kotlin Diagnostics Overriding requirements

## REQ-6201

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inheritance_cycles.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/CyclicInheritance_acyclic_chain.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/CyclicInheritance_extends_cycle_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/CyclicInheritance_longer_cycle.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/CyclicInheritance_self_cycle.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/CyclicInheritance_two_types.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/CyclicInheritance_unresolved_supertype.kt]

When a Kotlin class, interface, or object resolves back to itself
through its supertype chain, the semantic analysis MUST report K13001
CyclicInheritance.

## REQ-6202

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/supertype_list.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_annotation_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_enum_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_final_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_java_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_nested_companion_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_nested_sealed_interface_negative.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_outer_companion_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_outer_companion_interface.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_recovery.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/HeaderTypesSkipNestedNamesakes.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ManyClassesInSupertypeList_alias_of_any.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ManyClassesInSupertypeList_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ManyClassesInSupertypeList_final_second_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ManyClassesInSupertypeList_object.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ManyClassesInSupertypeList_second_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NullableSupertype_constructor_call.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NullableSupertype_final_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NullableSupertype_written_type.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SingletonInSupertype_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SingletonInSupertype_companion_object.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SingletonInSupertype_object.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeAppearsTwice_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeAppearsTwice_class_twice.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeAppearsTwice_interface_twice.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeAppearsTwice_type_alias.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeHeaderChecksOuterNamesake.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeInitializedInInterface_class_initialized.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeInitializedInInterface_final_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeInitializedInInterface_unresolved_supertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeNotAClassOrInterface_local_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeNotAClassOrInterface_outer_name_in_nested_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeNotAClassOrInterface_type_parameter.kt]

When a Kotlin supertype list holds a nullable supertype, the semantic
analysis MUST report K13013 KNullableSupertype; an object, K13014
KSingletonInSupertype; a type parameter, K13015
KSupertypeNotAClassOrInterface; a final class, an enum class or an
annotation class, K13016 KFinalSupertype; a second class or object,
K13017 KManyClassesInSupertypeList; a supertype listed twice, K13018
KSupertypeAppearsTwice; and when an interface initializes a supertype,
K13002 KSupertypeInitializedInInterface.

## REQ-6203

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_signatures.rs,
  tests/crates/vlie-analysis-tests/tests/it/member_signatures.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplemented_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplemented_mapped_supertypes.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/MappedJvmSuperScope.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_beside_outer_namesake.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_binary_package_private.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_nested_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_no_such_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_no_supertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_other_signature.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_overload_without_override.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_package_private_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_raw_java_supertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_same_erasure.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_same_package_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_unresolved_supertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/RdReceiverMappedDefaults.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeHeaderSkipsNestedNamesake.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/TypeParameterBoundsOfOverridden.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/VarOverriddenByVal_constructor_property.kt]

When a Kotlin override member has the signature of no member of its
source and class-path supertypes and of no Any member, and every
supertype is readable, the semantic analysis MUST report K13003
NothingToOverride.

## REQ-6204

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs,
  tests/crates/vlie-analysis-tests/tests/it/member_signatures.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_java_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_recovery.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OpenGenericOverloadBesideFinalOverloadIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverloadsDifferingInTypeParameterBounds.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridingFinalMember_final_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridingFinalMember_final_property.kt]

When a member that a Kotlin override overrides directly, in a source or
class-path supertype, is final, the semantic analysis MUST report K13004
OverridingFinalMember.

## REQ-6205

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inherited_conflicts.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inherited_members.rs,
  tests/crates/vlie-analysis-tests/tests/it/member_signatures.rs,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-specialized-nullability.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractDelegatingBaseExtraAbstractIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractDelegatingBaseSubclassIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplemented_abstract_class_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplemented_abstract_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplemented_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplemented_jdk_supertypes.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ConcreteDelegatingClassMissingOtherAbstractIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedInheritedGenericInterfaceIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedDelegatedMapAndGenericForwarding.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/MemberMissingBesideDelegation.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_jar_supertypes.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_other_signature.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_package_private_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_same_erasure.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_same_package_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SubclassOfJavaInterfaceDelegateIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/VarOverriddenByVal_constructor_property.kt]

When a concrete Kotlin class or object with a fully readable supertype
closure leaves an inherited abstract signature without an
implementation, the semantic analysis MUST report K13005
AbstractMemberNotImplemented.

## REQ-6206

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inherited_conflicts.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inherited_members.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ConcreteDelegatingClassMissingOtherAbstractIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegateReplacesOnlyItsOwnSignature.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ImplementationsConflictBesideDelegation.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_abstract_superclass.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_class_and_interface.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_generic_supertypes.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_two_defaults.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_two_implementations.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_two_interfaces.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/JavaSharedDefaultThroughAbstractSuperclass.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverloadsInheritedByObjectIsClean.kt]

When a Kotlin class or object declares no member of a signature and
inherits for it two implementations, or an interface implementation and
an abstract member of another interface with no superclass member, the
semantic analysis MUST report K13006 InheritedMemberConflict. An
interface property without a getter is not implemented. Members of an
interface whose type arguments a class gives count as members of that
class, so one implementation among them settles the abstract members.
Enum and expect classes MUST NOT report K13006.

A delegate MUST supply only the signatures it implements. Two delegates
supplying the same signature MUST trigger K13006 unless the class
overrides that member.

## REQ-6207

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_signatures.rs,
  tests/crates/vlie-analysis-tests/tests/it/member_signatures.rs,
  tests/crates/vlie-testsuite/tests/it/compilation_views.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplemented_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BuiltinOverrideReturnsWithoutStdlibAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnInPlatformView.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnsWithoutStdlib.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedMemberReplacesSuperclassMember.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/JavaGenericMethodOverrideReturn.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/JavaGenericPlatformReturnOverrideIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NullableReturnOverridesJavaTypeParameterIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnTypeMismatch_any_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnTypeMismatch_binary_mapped_arguments.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnTypeMismatch_block_body_unit.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnTypeMismatch_return_type.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnsWithUnresolvedHierarchyAreClean.kt]

When a Kotlin override function's return type is not a subtype of the
return type of a member it overrides directly, the semantic analysis
MUST report K13007 OverrideReturnTypeMismatch.

## REQ-6208

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_signatures.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BuiltinOverrideReturnsWithoutStdlibAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnInPlatformView.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnsWithoutStdlib.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_class_and_interface.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridePropertyTypeMismatch_property_type.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridePropertyTypeMismatch_var_narrowed.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnsWithUnresolvedHierarchyAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/VarOverriddenByVal_constructor_property.kt]

When a Kotlin override property's type is not a subtype of the
overridden property's type, or a var overriding a var changes the type,
the semantic analysis MUST report K13008 OverridePropertyTypeMismatch.

## REQ-6209

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/VarOverriddenByVal_body_property.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/VarOverriddenByVal_constructor_property.kt]

When a Kotlin override val property, in a class body or a primary
constructor, overrides a var property, the semantic analysis MUST report
K13009 VarOverriddenByVal.

## REQ-6210

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverride_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuspendOverrideMismatch_plain_over_suspend.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuspendOverrideMismatch_suspend_over_plain.kt]

When a Kotlin override function's suspend modifier differs from that of
a member of the same signature it overrides, the semantic analysis MUST
report K13010 SuspendOverrideMismatch.

## REQ-6211

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_defaults.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_class_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_interface_member.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_no_override.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_object_literal.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_override_without_default.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_overrides_nothing.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_recovery.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultValueInOverride_unresolved_supertype.kt]

When a parameter of a Kotlin override function declares a default value,
the semantic analysis MUST report K13011 DefaultValueInOverride at that
parameter, unless a named class or object declares a function that
overrides nothing.

## REQ-6212

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/constructor_delegation_to_primary.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/super_calls.rs,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallWithDefaultParameters_past_inherited_abstract.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallWithDefaultParameters_trailing_lambda.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallWithDefaultParameters_trailing_lambda_fills_last.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectErrors.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectHeaderAndLabel.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectUsesOwnSupertypesIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflict_binary.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/PrimaryConstructorDelegationCallExpected_enum_no_delegation.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/PrimaryConstructorDelegationCallExpected_super_delegation.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_empty_vararg.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_inherited_default_before_compiler_2_1_20.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_missing_argument.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_omitted_default.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_overloads.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_selected_overload.kt]

When a Kotlin super call leaves out an argument of a method that has a
default value, HIR analysis MUST report K13012
KSuperCallWithDefaultParameters. A vararg that gets no value and a
parameter without a default count as left out. A default declared only
by an overridden function MUST count toward K13012 for compilers from
2.1.20 and MUST be excluded for earlier compilers.

When a secondary constructor in a class with a primary constructor does
not delegate through this, the semantic analysis MUST report K13019
KPrimaryConstructorDelegationCallExpected.
