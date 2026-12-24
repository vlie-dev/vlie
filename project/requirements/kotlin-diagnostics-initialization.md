---
artifact: requirements
topic: kotlin-diagnostics-initialization
revised: 2026-12-19
---

# Kotlin Diagnostics Initialization requirements

## REQ-6751

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/24-initialization-and-construction,
  crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin init block's nearest declaration frame is an interface or
the file root, the syntax analysis MUST report K24001
InitBlockInInvalidContext.

## REQ-6752

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/24-initialization-and-construction/CyclicSelfDelegation.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicThreeConstructors.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicTwoConstructors.kt]

When a Kotlin constructor's this delegation chain, resolved by
unambiguous argument count, leads back to that constructor, the semantic
analysis MUST report K24002 CyclicConstructorDelegation.

## REQ-6753

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin enum class secondary constructor delegates with super, the
syntax analysis MUST report K24003 DelegationSuperCallInEnumConstructor.

## REQ-6754

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin class with secondary constructors and no primary
constructor initializes a supertype in its supertype list, the syntax
analysis MUST report K24004
SupertypeInitializedWithoutPrimaryConstructor.

## REQ-6755

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/24-initialization-and-construction/HeaderSuperArgsInstancePropertyIsFlagged.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/SuperDelegationExplicitThisMemberIsFlagged.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/SuperDelegationInstanceFunctionCallIsFlagged.kt]

When a Kotlin super-constructor call's arguments name an instance member
of the class being constructed that no constructor parameter shadows,
the semantic analysis MUST report K24005 InstanceAccessBeforeSuperCall.
