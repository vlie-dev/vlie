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
  [tests/diagnostics/kotlin/16-delegation/ClassDelegateIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/FinalClassDelegateIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/ValueClassDelegateIsFlagged.kt]

When a Kotlin by delegation specifier's delegate type resolves to a
class or value class, the semantic analysis MUST report K16001
DelegationNotToInterface.

## REQ-6352

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/DelegationInInterfaceIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/InterfaceDelegationAmongSupertypesIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/InterfaceToInterfaceDelegationIsFlagged.kt]

When a Kotlin interface's supertype list contains a by delegation
specifier, the semantic analysis MUST report K16002
DelegationInInterface.

## REQ-6353

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/AbstractDelegatedPropertyIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/AccessorOnDelegatedPropertyIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/ConstDelegatedPropertyIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/ModifierNamedAnnotationArgumentIsClean.kt]

When a Kotlin delegated property is in an interface, the semantic
analysis MUST report K16003 KDelegatedPropertyInInterface; when it is
abstract, K16008 KAbstractDelegatedProperty; expect, K16009
KExpectedDelegatedProperty; when it has an accessor with a body, K16010
KAccessorForDelegatedProperty; const, K16011 KConstDelegatedProperty;
annotated Volatile, K16012 KVolatileDelegatedProperty; and when it is
named with an underscore, K16013 KUnnamedDelegatedProperty, once for
each facet that applies.

## REQ-6354

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/DelegateAnnotationTargetOnValIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateAnnotationTargetWithoutDelegateIsFlagged.kt]

When a Kotlin property without a by clause carries an annotation with
the delegate use-site target, the semantic analysis MUST report K16004
DelegateAnnotationTargetHasNoDelegate.

## REQ-6355

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/ExpectClassDelegationIsFlagged.kt]

When a Kotlin expect class's supertype list contains a by delegation
specifier, the semantic analysis MUST report K16005
DelegationInExpectClass.

## REQ-6356

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/16-delegation/DelegateReturnTypeMismatchIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/LibraryDelegatesMeetTheContract.kt,
  tests/diagnostics/kotlin/16-delegation/LocalAndMemberDelegatesBothFireIndependently.kt,
  tests/diagnostics/kotlin/16-delegation/MissingGetValueIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/NoneApplicableGetValueIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/DelegateExtensionOperatorsCheckTheirReceiver.kt]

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
  [tests/diagnostics/kotlin/16-delegation/LazyPairOfInferredListsIsClean.kt,
  tests/diagnostics/kotlin/16-delegation/MemberDelegateMissingGetValueIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/MemberDelegateNoneApplicableGetValueIsFlagged.kt,
  tests/diagnostics/kotlin/16-delegation/MemberDelegateOfANestedClass.kt,
  tests/diagnostics/kotlin/16-delegation/MemberExtensionOverNullableColumnReferenceIsClean.kt]

When a member delegated property of a Kotlin class at any nesting depth
has a resolved delegate type with no getValue, or for a var no setValue,
the type inference MUST report K16007
KDelegatedPropertyMemberOperatorMissing; when it has one that no call
fits by arity, K16016 KDelegatedPropertyMemberOperatorNoneApplicable;
and when the result of getValue isn't a subtype of the property's
written type, K16017 KDelegatedPropertyMemberOperatorReturnTypeMismatch.
