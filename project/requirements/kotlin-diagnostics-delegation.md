---
artifact: requirements
topic: kotlin-diagnostics-delegation
revised: 2026-12-29
---

# Kotlin Diagnostics Delegation requirements

## REQ-6351

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/interface_delegation.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/diagnostics/kotlin/16-delegation/DelegationInExpectClass_class_delegate.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationInInterface_class_delegate.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationNotToInterface_final_class.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationNotToInterface_open_class.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationNotToInterface_value_class.kt]

When a Kotlin by delegation specifier's delegate type resolves to a
class or value class, the semantic analysis MUST report K16001
DelegationNotToInterface.

## REQ-6352

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/interface_delegation.rs,
  tests/diagnostics/kotlin/16-delegation/DelegationInInterface_class_delegate.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationInInterface_interface_delegation.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationInInterface_later_specifier.kt]

When a Kotlin interface's supertype list contains a by delegation
specifier, the semantic analysis MUST report K16002
DelegationInInterface.

## REQ-6353

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/AbstractDelegatedProperty_abstract_property.kt,
  tests/diagnostics/kotlin/16-delegation/AccessorForDelegatedProperty_getter_body.kt,
  tests/diagnostics/kotlin/16-delegation/ConstDelegatedProperty_const_property.kt,
  tests/diagnostics/kotlin/16-delegation/ConstDelegatedProperty_modifier_named_argument.kt,
  tests/diagnostics/kotlin/16-delegation/DelegatedPropertyInInterface_analysis_continues.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationScopeRecovery.kt]

When a Kotlin delegated property is in an interface, the semantic
analysis MUST report K16003 KDelegatedPropertyInInterface; when it is
abstract, K16008 KAbstractDelegatedProperty; expect, K16009
KExpectedDelegatedProperty; when it has an accessor with a body, K16010
KAccessorForDelegatedProperty; const, K16011 KConstDelegatedProperty;
annotated Volatile, K16012 KVolatileDelegatedProperty; and when it is a
local or script property named with an underscore, K16013
KUnnamedDelegatedProperty, once for each facet that applies.

## REQ-6354

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/DelegateAnnotationTargetHasNoDelegate_local_class_property.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateAnnotationTargetHasNoDelegate_unresolved_annotation.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateAnnotationTargetHasNoDelegate_val_property.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateAnnotationTargetHasNoDelegate_var_property.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationScopeRecovery.kt]

When a Kotlin member or top-level property without a by clause carries a
resolved annotation with the delegate use-site target, the semantic
analysis MUST report K16004 DelegateAnnotationTargetHasNoDelegate.

## REQ-6355

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/interface_delegation.rs,
  tests/diagnostics/kotlin/16-delegation/DelegationInExpectClass_class_delegate.kt,
  tests/diagnostics/kotlin/16-delegation/DelegationInExpectClass_expect_class.kt]

When a Kotlin expect class's supertype list contains a by delegation
specifier, the semantic analysis MUST report K16005
DelegationInExpectClass.

## REQ-6356

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/DelegateOperatorMissing_independent_delegates.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateOperatorMissing_library_delegate.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateOperatorMissing_no_get_value.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateOperatorNoneApplicable_extension_receivers.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateOperatorNoneApplicable_wrong_arity.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateOperatorReturnTypeMismatch_mismatched_result.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaDelegateThisIsUninformed.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateDirectionalGetterConstraint.kt]

When a local Kotlin delegated property's resolved delegate type has no
getValue, or for a var no setValue, the type inference MUST report
K16006 KDelegateOperatorMissing; when it has one that no call fits by
arity, K16014 KDelegateOperatorNoneApplicable; and when the result of
getValue isn't a subtype of the property's written type, K16015
KDelegateOperatorReturnTypeMismatch.

## REQ-6357

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/DelegatedPropertyMemberOperatorMissing_nested_class.kt,
  tests/diagnostics/kotlin/16-delegation/DelegatedPropertyMemberOperatorMissing_no_get_value.kt,
  tests/diagnostics/kotlin/16-delegation/MemberExtensionOverNullableColumnReferenceIsClean.kt,
  tests/diagnostics/kotlin/16-delegation/LazyPairOfInferredListsIsClean.kt,
  tests/diagnostics/kotlin/16-delegation/DelegatedPropertyMemberOperatorNoneApplicable_wrong_arity.kt]

When a member delegated property of a Kotlin class at any nesting depth
has a resolved delegate type with no getValue, or for a var no setValue,
the type inference MUST report K16007
KDelegatedPropertyMemberOperatorMissing; when it has one that no call
fits by arity, K16016 KDelegatedPropertyMemberOperatorNoneApplicable;
and when the result of getValue isn't a subtype of the property's
written type, K16017 KDelegatedPropertyMemberOperatorReturnTypeMismatch.
