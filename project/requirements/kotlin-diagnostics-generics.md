---
artifact: requirements
topic: kotlin-diagnostics-generics
revised: 2027-01-02
---

# Kotlin Diagnostics Generics requirements

## REQ-6001

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/function.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ReifiedWithoutInline_inline-reified.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ReifiedWithoutInline_non-inline-function.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ReifiedWithoutInline_recovery.kt]

When a Kotlin type parameter is marked reified and its enclosing
function is not inline, the syntax analysis MUST report K09001
ReifiedWithoutInline.

## REQ-6002

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_argument_counts.rs,
  tests/diagnostics/kotlin/01-syntax/ExpectedGt_annotation_before_variance.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedGt_second_name.kt,
  tests/diagnostics/kotlin/01-syntax/ListElementsAfterMissingComma.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInTypeArgumentList_missing_argument.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericTypeArguments.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ForbiddenOuterArgumentsReportOnce.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NonInnerClassTypeParameterScopeArityIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeArgumentsNotAllowed_type-parameter-head.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_non-generic-recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_unknown-head.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_wrong-arity-on-map.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_wrong-arity-on-user-type.kt]

When a written Kotlin type whose base resolves supplies a number of type
arguments different from the base's declared type parameters, the
semantic analysis MUST report K09002 WrongNumberOfTypeArguments when
those arguments are permitted. An outer class's forbidden arguments
before a non-`inner` nested class are diagnosed by K09003 alone for the
arity condition. A qualified type that has more than one wrong list of
type arguments MUST be reported once for K09002 and K09003 together, at
the last of those lists.

## REQ-6003

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_argument_counts.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_unknown-head.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_outer-class-type-arguments.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeArgumentsNotAllowed_type-parameter-head.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeArgumentsNotAllowed_generic-head.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/QuotedTypeParameterArity.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NonInnerClassTypeParameterScopeIsClean.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ForbiddenOuterArgumentsReportOnce.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericTypeArguments.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_invariant_inner_extension_receivers.kt]

When Kotlin type arguments are written on a type parameter, the semantic
analysis MUST report K09003 TypeArgumentsNotAllowed. It MUST also report
type arguments of an outer class written before a nested class that
isn't `inner`, whether or not the outer class has type parameters. A
qualified type that has more than one wrong list of type arguments MUST
be reported once for K09002 and K09003 together, at the last of those
lists.

## REQ-6004

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/VarianceOnTypeParameterNotAllowed_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/VarianceOnTypeParameterNotAllowed_variance-on-extension-property-type-parameter.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/VarianceOnTypeParameterNotAllowed_variance-on-function-type-parameter.kt]

When an in or out variance modifier appears on a type parameter whose
nearest declaration is a Kotlin function or property, the syntax
analysis MUST report K09004 VarianceOnTypeParameterNotAllowed.

## REQ-6005

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/LocalVariableWithTypeParameters_local-val-type-parameter.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/LocalVariableWithTypeParameters_local-var-with-multiple-type-parameters.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/LocalVariableWithTypeParameters_recovery.kt]

When a Kotlin local variable declared as a block statement has a
type-parameter list, the syntax analysis MUST report K09005
LocalVariableWithTypeParameters.

## REQ-6006

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_argument_bounds.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericTypeArguments.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_binary-bound.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_callable_parameter_bounds.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_class-bound.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_function-type-argument.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_in-where-clause.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_nullable-argument.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_on-second-arg.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolated_resolved-types.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_unknown-head.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/HeaderTypesSkipNestedNamesakes.kt]

When a resolved Kotlin type argument is not a subtype of the resolved
declared bound of its type parameter, the semantic analysis MUST report
K09006 UpperBoundViolated.

## REQ-6007

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/projections.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_binary-variance.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_in-param-out-use.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_out-param-in-use.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflict_star_projection.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_unknown-head.kt]

When a Kotlin use-site in projection targets a declared-out type
parameter, or an out projection targets a declared-in one, the semantic
analysis MUST report K09007 ProjectionConflict.

## REQ-6008

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_parameter_bounds.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericParameterBounds.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ConflictingUpperBounds_binary-bounds.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ConflictingUpperBounds_object-and-enum-bound.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ConflictingUpperBounds_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ConflictingUpperBounds_two-class-bounds-among-multiple-type-params.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ConflictingUpperBounds_two-class-bounds-on-class-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ConflictingUpperBounds_two-class-bounds-on-function-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ConflictingUpperBounds_unknown-bound.kt]

When more than one upper bound of a Kotlin type parameter resolves to a
class rather than an interface, the semantic analysis MUST report K09008
ConflictingUpperBounds.

## REQ-6009

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/kotlin_bound_graph.rs,
  tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_parameter_bounds.rs,
  tests/crates/vlie-type-tests/tests/it/type_graph.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericParameterBounds.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CyclicUpperBound_cycle-through-second-sibling.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CyclicUpperBound_direct-cyclic-type-parameter-bound.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CyclicUpperBound_indirect-cyclic-type-parameter-bound.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CyclicUpperBound_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CyclicUpperBound_self-cyclic-type-parameter-bound.kt]

When a chain of Kotlin type-parameter bounds naming sibling type
parameters returns to its starting parameter, the semantic analysis MUST
report K09009 CyclicUpperBound. A chain that only leads into a cycle
MUST NOT cause the same diagnostic on a parameter outside the cycle.

## REQ-6010

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_parameter_bounds.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NameInConstraintIsNotATypeParameter_name-in-constraint-mixed-matched-and-unmatched.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NameInConstraintIsNotATypeParameter_name-in-constraint-not-a-type-parameter-on-class.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NameInConstraintIsNotATypeParameter_name-in-constraint-not-a-type-parameter-on-function.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NameInConstraintIsNotATypeParameter_recovery.kt]

When a Kotlin where-clause constraint names an identifier that is not
one of the declaration's own type parameters, the semantic analysis MUST
report K09010 NameInConstraintIsNotATypeParameter.

## REQ-6011

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_parameter_bounds.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericParameterBounds.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/BoundedByTypeParameterWithAdditionalBounds_bounded-by-type-parameter-with-additional-bound.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/BoundedByTypeParameterWithAdditionalBounds_bounded-by-type-parameter-with-additional-interface-bound.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/BoundedByTypeParameterWithAdditionalBounds_class-bounded-by-type-parameter-with-additional-bound.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/BoundedByTypeParameterWithAdditionalBounds_rest-of-cycle.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/BoundedByTypeParameterWithAdditionalBounds_recovery.kt]

When a Kotlin type parameter bounded by a sibling type parameter
declares any further bound, the semantic analysis MUST report K09011
BoundedByTypeParameterWithAdditionalBounds.

## REQ-6012

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_parameter_bounds.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericExtensionBounds.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundIsExtensionFunctionType_among-multiple-bounds.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundIsExtensionFunctionType_on-class.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundIsExtensionFunctionType_on-function.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundIsExtensionFunctionType_recovery.kt]

When a Kotlin type parameter's upper bound is an extension function
type, the semantic analysis MUST report K09012
UpperBoundIsExtensionFunctionType.

## REQ-6013

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_parameter_uses.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericTypeArguments.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeParameterInKClassSignature_nullable-type-argument-to-k-class-on-property.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeParameterInKClassSignature_nullable-type-argument-to-k-class-via-import.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeParameterInKClassSignature_nullable-type-argument-to-k-class.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeParameterInKClassSignature_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeParameterInKClassSignature_written-forms.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeParameterInKClassSignature_unknown-head.kt]

When the single type argument of a written kotlin.reflect.KClass type is
nullable, the semantic analysis MUST report K09013
NullableTypeParameterInKClassSignature.

## REQ-6014

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_parameter_uses.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClause_nested-try.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClause_on-class-method.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClause_on-function.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClause_reified-since-2-4.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClause_reified-feature-on.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClause_reified-feature-off.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClause_reified-below-2-4.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClause_recovery.kt]

When a Kotlin catch clause's exception type is a type parameter of an
enclosing class or function, the semantic analysis MUST report K09014
TypeParameterInCatchClause. A `reified` type parameter MUST NOT be
reported when the language feature `AllowReifiedTypeInCatchClause` is
on, as it is by default from Kotlin 2.4.

## REQ-6015

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-kotlin-tests/tests/it/type_parameter_uses.rs,
  tests/crates/vlie-analysis-tests/tests/it/kotlin_semantic_registry.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_continues-after-companion-receiver.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_own-type-parameter.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_companion-extension-property-receiver-is-outer-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_companion-extension-receiver-is-outer-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_named-companion-extension-receiver-is-outer-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_companion-class-shadows-outer-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_companion-object-shadows-outer-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_companion-typealias-shadows-outer-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_unrelated-own-type-param.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverShadowsOuterTypeParamIsClean.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_factory-object-expression-override.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsTypeParameter_local-extension-in-companion-method.kt]

When an extension function or property in a Kotlin companion object has
the outer class's type parameter as its receiver type, the semantic
analysis MUST report K09015 CompanionExtensionReceiverIsTypeParameter. A
nearer type parameter, classifier, or typealias in scope with the same
name shadows the outer parameter and does not trigger this diagnostic.

## REQ-6016

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceReifiedClassReference.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_class-type-parameter-used-in-method-body.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_reified-class-literal.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_type-parameter-named-as-class.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_type-parameter-named-as-package.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_type-parameter-names-no-package.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_type-parameter-used-as-argument.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_type-parameter-used-as-receiver.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterNotAValue_unknown-name.kt]

When a bare name in a Kotlin function body, alone or as a dot receiver,
names an enclosing type parameter and no nearer local or parameter, the
type inference MUST report K09016 TypeParameterNotAValue. A name that
reaches a class, or before a dot a package, names that and not the type
parameter. `T::class` of a `reified` type parameter MUST NOT be
reported.

## REQ-6017

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/expansive_inheritance.rs,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedDirectSelfSupertypeReportsCycleOnly.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedGenericInheritance.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ExpansiveInheritance_doubled-self-reference-via-interface.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ExpansiveInheritance_doubled-self-reference-via-superclass.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ExpansiveInheritance_recovery.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TransparentTypeArgumentsDoNotGrow.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/QualifiedSelfReferenceIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/QualifiedNamesakeIsClean.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/FunctionSupertypeExpansionIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ExpansiveInheritance_triple-nested-self-reference.kt]

When a Kotlin class's supertype clause references the class itself with
one of its type parameters wrapped in a further type application, the
semantic analysis MUST report K09017 ExpansiveInheritance. The analyzer
MUST NOT report K09017 for the curiously recurring generic pattern where
the type parameter is passed without further wrapping, such as
`abstract class Node<T>: Comparable<Node<T>>`. Annotations, projections,
and definitely-non-null wrappers alone do not add a type application. A
classifier qualifier that binds an inner class's captured parameters is
part of the inner class application.

## REQ-6041

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_types_of_declarations_in_compiler_2_0_10.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_types_of_expressions_before_compiler_2_0_20.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_binary-variance.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_in-param-in-use.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_invariant-parameter.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_nowarn.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_out-param-out-use.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_suppressed-by-comment.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongNumberOfTypeArguments_unknown-head.kt]

When a Kotlin use-site projection repeats the declared in or out
variance of its type parameter, the semantic analysis MUST report the
warning K09018 RedundantProjection. For compilers before 2.0.20 the
check MUST be limited to declared types and supertypes. From 2.0.20 it
MUST cover all type positions.
