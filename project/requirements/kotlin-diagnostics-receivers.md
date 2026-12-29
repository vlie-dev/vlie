---
artifact: requirements
topic: kotlin-diagnostics-receivers
revised: 2026-12-28
---

# Kotlin Diagnostics Receivers requirements

## REQ-5901

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/07-context-and-receivers/ThisAtTopLevelValIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/ThisInPlainFunBlockBodyIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/ThisInPlainTopLevelFunIsFlagged.kt]

When an unlabeled Kotlin this outside any lambda has no enclosing class,
object, or receiver-bearing function, the semantic analysis MUST report
K07001 NoThis.

## REQ-5902

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectErrors.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInTopLevelFunIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInTopLevelValIsFlagged.kt]

When a Kotlin super member access has no enclosing class or object, the
semantic analysis MUST report K07002 SuperNotAvailable.

## REQ-5903

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuperBetweenInterfacesIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuperClassAndInterfaceIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallBesideInterfacesIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallConcreteOverBinaryInterfaceIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallDiamondReabstractedPicksOtherConcreteIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallSkipsInheritedAbstractIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallSkipsRedeclaredAbstractIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallSubsumedConcreteSelectsRemainingTypeIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperAccessThroughInheritingInterfaceIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallAbstractBaseAndConcreteInterfaceIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallAnyMethodsOverAbstractInterfacesIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallToAnyMethodIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectErrors.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectHeaderAndLabel.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectUsesOwnSupertypesIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperPropertyIgnoresSameNamedFunctionIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_ambiguous_supertype.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuperBetweenClassAndInterfaceIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuperPropertyIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuperOfAbstractMembersIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallThroughInterfaceChainIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallSkipsObjectOnlyMethodIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuperWithInheritedPrivateMembersIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallPastDelegationIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallPicksConcreteOverAbstractIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuperBetweenDelegationAndOverrideIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallBesideConcreteSuperclassIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuperWithUnreadableParameterTypesIsFlagged.kt,
  crates/vlie-analysis/src/semantic/kotlin/receivers.rs]

When two or more direct supertypes of a class are candidates for an
unqualified Kotlin super member access, the semantic analysis MUST
report K07003 AmbiguousSuper. The candidates are the supertypes with an
implementation of the named member, without one that an abstract
redeclaration in another supertype's hierarchy overrides, or, when none
has an implementation, the supertypes that declare the member.

## REQ-5904

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/07-context-and-receivers/OuterInstancePropertyFromNestedIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/OuterInstanceMemberFromNestedIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NameNearerThanOuterMemberIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SyntaxErrorKeepsReceiverChecks.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NestedConstructorParamInDelegate.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NestedNearerBindingsShadowOuterIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NestedLocalStatementScopeOrderIsFlagged.kt]

When a bare name inside a nested Kotlin class that is not inner binds
only to an instance member of an enclosing outer class, the semantic
analysis MUST report K07004 InaccessibleOuterClassReceiver.

## REQ-5905

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/07-context-and-receivers/AbstractSuperCallIsFlagged.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperCallSubsumedConcreteFlagsAbstractSuperCall.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/QualifiedAbstractSuperCallIsFlagged.kt]

When a Kotlin super call resolves to a member that the named supertype
declares abstract, the type inference MUST report K07005
AbstractMemberAccessedDirectly.
