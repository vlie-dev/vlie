---
artifact: requirements
topic: kotlin-diagnostics-overriding
revised: 2026-12-29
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
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_nested_companion_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_nested_sealed_interface_negative.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_outer_companion_class.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/FinalSupertype_outer_companion_interface.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/HeaderTypesSkipNestedNamesakes.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InterfaceInitializesSupertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/InvalidKindSupertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeHeaderChecksOuterNamesake.kt]

When a Kotlin supertype list holds a nullable supertype, the semantic
analysis MUST report K13013 KNullableSupertype; an object, K13014
KSingletonInSupertype; a type parameter of the class, K13015
KSupertypeNotAClassOrInterface; a final, enum or annotation class,
K13016 KFinalSupertype; a second class, K13017
KManyClassesInSupertypeList; a supertype listed twice, K13018
KSupertypeAppearsTwice; and when an interface initializes a supertype,
K13002 KSupertypeInitializedInInterface.

## REQ-6203

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/NothingToOverrideIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideWithoutSupertypeIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NestedClassResolvesThroughQualifier.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/NestedClassBesideOuterNamesake.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverloadWithOtherSignature.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ClasspathGenericSupertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ClasspathMemberRulesAreFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ConstructorOverrideProperty.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/MappedSupertypesAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SameErasureOverrideIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SupertypeHeaderSkipsNestedNamesake.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/PackagePrivateMembersAreNotInherited.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/PackagePrivateMembersInTheSamePackage.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BinaryPackagePrivateMember.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/RawJavaSupertypeIsSilent.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/UnresolvedSupertypeIsSilent.kt]

When a Kotlin override member has the signature of no member of its
source and class-path supertypes and of no Any member, and every
supertype is readable, the semantic analysis MUST report K13003
NothingToOverride.

## REQ-6204

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/KotlinSubclassOfFinalJavaClass.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridingFinalMethodIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridingFinalPropertyIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ClasspathMemberRulesAreFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideRulesRecover.kt]

When a member that a Kotlin override overrides directly, in a source or
class-path supertype, is final, the semantic analysis MUST report K13004
OverridingFinalMember.

## REQ-6205

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractClassMemberNotImplementedIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplementedIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ClasspathGenericSupertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ConstructorOverrideProperty.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverloadWithOtherSignature.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/JdkSupertypesAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/IdiomaticOverridesAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SameErasureOverrideIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/PackagePrivateMembersAreNotInherited.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/PackagePrivateMembersInTheSamePackage.kt]

When a concrete Kotlin class or object with a fully readable supertype
closure leaves an inherited abstract signature without an
implementation, the semantic analysis MUST report K13005
AbstractMemberNotImplemented.

## REQ-6206

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/InheritedMemberConflictIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractPropertyIsNoConflict.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ClassAndInterfaceImplementationsConflict.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OneConcreteOneAbstractIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BinaryInheritanceRulesAreFlagged.kt]

When a Kotlin class or object declares no member of a signature and
inherits for it a superclass implementation and an interface
implementation, or several interface members of which at least one is
implemented, the semantic analysis MUST report K13006
InheritedMemberConflict. An interface property without a getter is not
implemented.

## REQ-6207

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/compilation_views.rs,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnTypeMismatchIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnUnitVsIntIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnsWithUnresolvedHierarchyAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ClasspathGenericSupertype.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnInPlatformView.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnsWithoutStdlib.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/JavaGenericMethodOverrideReturn.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AnyReturnTypeIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BinaryReturnArgumentsAreFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BuiltinOverrideReturnsWithoutStdlibAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BinaryInheritanceRulesAreFlagged.kt]

When a Kotlin override function's return type is not a subtype of the
return type of a member it overrides directly, the semantic analysis
MUST report K13007 OverrideReturnTypeMismatch.

## REQ-6208

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/OverridePropertyTypeMismatchIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnsWithUnresolvedHierarchyAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/VarNarrowedIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ConstructorOverrideProperty.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnInPlatformView.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnsWithoutStdlib.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ClassAndInterfaceImplementationsConflict.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BinaryInheritanceRulesAreFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BuiltinOverrideReturnsWithoutStdlibAreClean.kt]

When a Kotlin override property's type is not a subtype of the
overridden property's type, or a var overriding a var changes the type,
the semantic analysis MUST report K13008 OverridePropertyTypeMismatch.

## REQ-6209

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/VarOverriddenByValIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ConstructorOverrideProperty.kt]

When a Kotlin override val property, in a class body or a primary
constructor, overrides a var property, the semantic analysis MUST report
K13009 VarOverriddenByVal.

## REQ-6210

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/NonSuspendOverridesSuspendIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuspendOverridesNonSuspendIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/ClasspathMemberRulesAreFlagged.kt]

When a Kotlin override function's suspend modifier differs from that of
a member of the same signature it overrides, the semantic analysis MUST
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
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/DefaultParamSuperCallIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/EnumMissingConstructorDelegationIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/IllegalSuperDelegationWithPrimaryIsFlagged.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BinaryInheritanceRulesAreFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallDefaultPastInheritedAbstractIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallTrailingLambdaPastDefaultIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallTrailingLambdaFillsLastParameterIsClean.kt]

When a Kotlin super call omits arguments covered only by default values,
the semantic analysis MUST report K13012
KSuperCallWithDefaultParameters, and when a secondary constructor in a
class with a primary constructor does not delegate through this, K13019
KPrimaryConstructorDelegationCallExpected.
