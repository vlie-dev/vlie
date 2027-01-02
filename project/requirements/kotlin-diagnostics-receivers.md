---
artifact: requirements
topic: kotlin-diagnostics-receivers
revised: 2026-12-31
---

# Kotlin Diagnostics Receivers requirements

## REQ-5901

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/07-context-and-receivers/NoThis_plain-function-block.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NoThis_plain-function-expression.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NoThis_receiver-scopes.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NoThis_top-level-property.kt]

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
  tests/diagnostics/kotlin/07-context-and-receivers/SuperNotAvailable_top-level-function.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperNotAvailable_top-level-property.kt]

When a Kotlin super member access has no enclosing class or object, the
semantic analysis MUST report K07002 SuperNotAvailable.

## REQ-5903

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/13-overriding-and-inheritance/SuperCallWithDefaultParameters_ambiguous_supertype.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_unresolved-supertype.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AnnotatedTypeRef_ambiguous_super.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/KspReceiverSuper.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectErrors.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectHeaderAndLabel.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/SuperInAnonymousObjectUsesOwnSupertypesIsClean.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_unreadable-parameters.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_two-interfaces.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_subsumed-concrete-remaining-type.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_sole-delegated-implementation.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_single-concrete-over-abstract.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_redeclared-abstract-candidate.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_shared-generic-declaration.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_property-ignores-function.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_property-candidates.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_more-specific-interface.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_jvm-object-only-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_inherited-private-members.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_inherited-implementation.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_inherited-abstract-candidate.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_diamond-reabstracted-other-concrete.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_delegation-and-override.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_concrete-superclass.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_concrete-over-binary-interface.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_class-and-interface.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_class-and-interface-override.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_binary-concrete-candidate.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_any-over-abstract-interfaces.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_any-members-beside-binary-interface.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_any-member-arity.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_abstract-candidates.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_abstract-base-concrete-interface.kt,
  tests/crates/vlie-analysis-tests/tests/it/kotlin_receiver_diagnostics.rs]

When two or more direct supertypes of a class are candidates for an
unqualified Kotlin super member access, the semantic analysis MUST
report K07003 AmbiguousSuper. The candidates are the supertypes with an
implementation of the named member, without one that an abstract
redeclaration in another supertype's hierarchy overrides, or, when none
has an implementation, the supertypes that declare the member.

## REQ-5904

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [crates/analysis/vlie-analysis-hir-kotlin/src/hir/outer_receivers.rs,
  tests/crates/vlie-analysis-tests/tests/it/kotlin_outer_receiver_diagnostics.rs,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_scopes_of_a_class_out_of_reach.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_available-binding.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_binary-inherited-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_constructor-parameter-scope.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_incomplete-classpath.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_local-statement-order.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_nested-local-bindings.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_outer-member-from-nested.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_outer-property-from-nested.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_unresolved-name.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_unresolved-nearer-supertype.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NoThis_syntax-recovery.kt]

When a bare name inside a nested Kotlin class that is not inner binds
only to an instance member of an enclosing outer class, the semantic
analysis MUST report K07004 InaccessibleOuterClassReceiver.

## REQ-5905

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_abstract-properties.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_binary-abstract-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_binary-concrete-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_concrete-properties.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_delegated-overload.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_direct-abstract-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_inapplicable-argument.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_inherited-abstract-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_qualified-abstract-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_reabstracted-direct-supertype.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_recovery.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_selected-overload.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_unresolved-supertype.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_sole-delegated-implementation.kt]

When a Kotlin super access resolves to a member declared abstract
without an effective implementation, the type inference MUST report
K07005 AbstractMemberAccessedDirectly.
