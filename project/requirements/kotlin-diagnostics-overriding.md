---
artifact: requirements
topic: kotlin-diagnostics-overriding
revised: 2026-12-19
---

# Kotlin Diagnostics Overriding requirements

## REQ-6201

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/DirectCycle.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/LongerCycle.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SelfCycle.kt]

When a Kotlin class, interface, or object resolves back to itself
through its supertype chain, the semantic analysis MUST report K13001
CyclicInheritance.

## REQ-6202

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InterfaceInitializesSupertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InvalidKindSupertype.kt]

When a Kotlin supertype list holds a nullable supertype, the semantic
analysis MUST report K13013 KNullableSupertype; an object, K13014
KSingletonInSupertype; an enum or annotation class, K13015
KSupertypeNotAClassOrInterface; a final class, K13016 KFinalSupertype; a
second class, K13017 KManyClassesInSupertypeList; a supertype listed
twice, K13018 KSupertypeAppearsTwice; and when an interface initializes
a supertype, K13002 KSupertypeInitializedInInterface.

## REQ-6203

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverrideIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideWithoutSupertypeIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NestedClassResolvesThroughQualifier.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NestedClassBesideOuterNamesake.kt]

When a Kotlin override member's name appears in no member of a fully
readable supertype closure and is not an Any member, the semantic
analysis MUST report K13003 NothingToOverride.

## REQ-6204

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/KotlinSubclassOfFinalJavaClass.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridingFinalMethodIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridingFinalPropertyIsFlagged.kt]

When every supertype member matched by a Kotlin override is a readable
final class member, the semantic analysis MUST report K13004
OverridingFinalMember.

## REQ-6205

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractClassMemberNotImplementedIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplementedIsFlagged.kt]

When a concrete Kotlin class with a fully readable supertype closure
leaves an inherited abstract member without a concrete implementation,
the semantic analysis MUST report K13005 AbstractMemberNotImplemented.

## REQ-6206

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflictIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractPropertyIsNoConflict.kt]

When two unrelated direct supertypes of a Kotlin class each declare a
concrete member with the same key and the class declares no member with
that key, the semantic analysis MUST report K13006
InheritedMemberConflict. An interface property without a getter is not
concrete.

## REQ-6207

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnTypeMismatchIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnUnitVsIntIsFlagged.kt]

When a Kotlin override function's resolved declared return type is a
subtype of no same-name, same-arity supertype member's return type, the
semantic analysis MUST report K13007 OverrideReturnTypeMismatch.

## REQ-6208

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridePropertyTypeMismatchIsFlagged.kt]

When a Kotlin override property's resolved type is a subtype of no
same-named supertype property's type, the semantic analysis MUST report
K13008 OverridePropertyTypeMismatch.

## REQ-6209

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/VarOverriddenByValIsFlagged.kt]

When a Kotlin override val property has the name of a var property in
its source supertype closure, the semantic analysis MUST report K13009
VarOverriddenByVal.

## REQ-6210

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/NonSuspendOverridesSuspendIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuspendOverridesNonSuspendIsFlagged.kt]

When a Kotlin override function's suspend modifier differs from every
same-name, same-arity supertype method, the semantic analysis MUST
report K13010 SuspendOverrideMismatch.

## REQ-6211

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a parameter of a Kotlin override function declares a default value,
the syntax analysis MUST report K13011 DefaultValueInOverride at that
parameter.

## REQ-6212

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultParamSuperCallIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/EnumMissingConstructorDelegationIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/IllegalSuperDelegationWithPrimaryIsFlagged.kt]

When a Kotlin super call omits arguments covered only by default values,
the semantic analysis MUST report K13012
KSuperCallWithDefaultParameters, and when a secondary constructor in a
class with a primary constructor does not delegate through this, K13019
KPrimaryConstructorDelegationCallExpected.
