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
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/24-initialization-and-construction,
  tests/diagnostics/kotlin/24-initialization-and-construction/InitBlockInInvalidContext_class_and_object_initializers.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InitBlockInInvalidContext_file_initializer.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InitBlockInInvalidContext_interface_initializer.kt]

When a Kotlin init block's nearest declaration frame is an interface or
the file root, the syntax analysis MUST report K24001
InitBlockInInvalidContext.

## REQ-6752

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/constructor_delegation.rs,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicConstructorDelegation_acyclic_delegation.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicConstructorDelegation_ambiguous_arity.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicConstructorDelegation_default_and_vararg.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicConstructorDelegation_missing_argument_list.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicConstructorDelegation_self_delegation.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicConstructorDelegation_tail_into_cycle.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicConstructorDelegation_three_constructor_cycle.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/CyclicConstructorDelegation_two_constructor_cycle.kt]

When a Kotlin constructor's this delegation chain, resolved by
unambiguous argument count, reaches a cycle, the semantic analysis MUST
report K24002 CyclicConstructorDelegation.

## REQ-6753

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/24-initialization-and-construction/DelegationSuperCallInEnumConstructor_class_super.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/DelegationSuperCallInEnumConstructor_enum_super.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/DelegationSuperCallInEnumConstructor_enum_super_arguments.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/DelegationSuperCallInEnumConstructor_enum_this.kt]

When a Kotlin enum class secondary constructor delegates with super, the
syntax analysis MUST report K24003 DelegationSuperCallInEnumConstructor.

## REQ-6754

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/diagnostics/kotlin/24-initialization-and-construction/SupertypeInitializedWithoutPrimaryConstructor_binary_supertype.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/SupertypeInitializedWithoutPrimaryConstructor_empty_supertype_initializer.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/SupertypeInitializedWithoutPrimaryConstructor_explicit_primary.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/SupertypeInitializedWithoutPrimaryConstructor_implicit_primary.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/SupertypeInitializedWithoutPrimaryConstructor_supertype_initializer.kt]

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
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/instance_access.rs,
  tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constructors.rs,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_after_super.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_companion_member.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_destructuring_shadow.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_explicit_this.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_header_member.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_lambda_shadow.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_lexical_receiver.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_local_object_identity.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_local_shadow.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_loop_and_implicit_it_shadow.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_object_header.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_object_literal_member.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_other_this.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_primary_parameter.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_resolved_bindings.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_secondary_function.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_secondary_member.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/InstanceAccessBeforeSuperCall_secondary_parameter.kt]

When a Kotlin super-constructor call's arguments name an instance member
of the class being constructed that no constructor parameter shadows,
HIR analysis MUST report K24005 InstanceAccessBeforeSuperCall.
