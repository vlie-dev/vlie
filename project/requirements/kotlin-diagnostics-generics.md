---
artifact: requirements
topic: kotlin-diagnostics-generics
revised: 2026-12-19
---

# Kotlin Diagnostics Generics requirements

## REQ-6001

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/ReifiedWithoutInlineIsFlagged.kt,
  crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin type parameter is marked reified and its enclosing
function is not inline, the syntax analysis MUST report K09001
ReifiedWithoutInline.

## REQ-6002

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/ForbiddenOuterArgumentsReportOnce.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NonInnerClassTypeParameterScopeArityIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongArityOnMapIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/WrongArityOnUserTypeIsFlagged.kt]

When a written Kotlin type whose base resolves supplies a number of type
arguments different from the base's declared type parameters, the
semantic analysis MUST report K09002 WrongNumberOfTypeArguments when
those arguments are permitted. An outer class's forbidden arguments
before a non-`inner` nested class are diagnosed by K09003 alone for the
arity condition.

## REQ-6003

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/InvariantInnerExtensionReceivers.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ForbiddenOuterArgumentsReportOnce.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NonInnerClassTypeParameterScopeIsClean.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/QuotedTypeParameterArity.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeArgumentsOnNonGenericIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/OuterClassTypeArguments.kt]

When Kotlin type arguments are written on a type parameter, the semantic
analysis MUST report K09003 TypeArgumentsNotAllowed. It MUST also report
type arguments of an outer class written before a nested class that
isn't `inner`.

## REQ-6004

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/VarianceOnExtensionPropertyTypeParameterIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/VarianceOnFunctionTypeParameterIsFlagged.kt]

When an in or out variance modifier appears on a type parameter whose
nearest declaration is a Kotlin function or property, the syntax
analysis MUST report K09004 VarianceOnTypeParameterNotAllowed.

## REQ-6005

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/LocalVarWithMultipleTypeParametersIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/LocalVariableWithTypeParametersIsFlagged.kt]

When a Kotlin local variable declared as a block statement has a
type-parameter list, the syntax analysis MUST report K09005
LocalVariableWithTypeParameters.

## REQ-6006

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolatedInWhereClauseIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolatedIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundViolatedOnSecondArgIsFlagged.kt]

When a resolved Kotlin type argument is not a subtype of the resolved
declared bound of its type parameter, the semantic analysis MUST report
K09006 UpperBoundViolated.

## REQ-6007

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflictInParamOutUse.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ProjectionConflictOutParamInUse.kt]

When a Kotlin use-site in projection targets a declared-out type
parameter, or an out projection targets a declared-in one, the semantic
analysis MUST report K09007 ProjectionConflict.

## REQ-6008

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/TwoClassBoundsAmongMultipleTypeParamsIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TwoClassBoundsOnClassTypeParamIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TwoClassBoundsOnFunctionTypeParamIsFlagged.kt]

When more than one upper bound of a Kotlin type parameter resolves to a
class rather than an interface, the semantic analysis MUST report K09008
ConflictingUpperBounds.

## REQ-6009

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/DirectCyclicTypeParameterBoundIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/IndirectCyclicTypeParameterBoundIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/SelfCyclicTypeParameterBoundIsFlagged.kt]

When a chain of Kotlin type-parameter bounds naming sibling type
parameters returns to its starting parameter, the semantic analysis MUST
report K09009 CyclicUpperBound.

## REQ-6010

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/NameInConstraintMixedMatchedAndUnmatchedIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NameInConstraintNotATypeParameterOnClassIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NameInConstraintNotATypeParameterOnFunctionIsFlagged.kt]

When a Kotlin where-clause constraint names an identifier that is not
one of the declaration's own type parameters, the semantic analysis MUST
report K09010 NameInConstraintIsNotATypeParameter.

## REQ-6011

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/BoundedByTypeParameterWithAdditionalBoundIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/BoundedByTypeParameterWithAdditionalInterfaceBoundIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ClassBoundedByTypeParameterWithAdditionalBoundIsFlagged.kt]

When a Kotlin type parameter bounded by a sibling type parameter
declares any further bound, the semantic analysis MUST report K09011
BoundedByTypeParameterWithAdditionalBounds.

## REQ-6012

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundIsExtensionFunctionTypeAmongMultipleBoundsIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundIsExtensionFunctionTypeOnClassIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/UpperBoundIsExtensionFunctionTypeOnFunctionIsFlagged.kt]

When a Kotlin type parameter's upper bound is an extension function
type, the semantic analysis MUST report K09012
UpperBoundIsExtensionFunctionType.

## REQ-6013

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeArgumentToKClassIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeArgumentToKClassOnPropertyIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NullableTypeArgumentToKClassViaImportIsFlagged.kt]

When the single type argument of a written kotlin.reflect.KClass type is
nullable, the semantic analysis MUST report K09013
NullableTypeParameterInKClassSignature.

## REQ-6014

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClauseNestedTryIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClauseOnClassMethodIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterInCatchClauseOnFunctionIsFlagged.kt]

When a Kotlin catch clause's exception type is a type parameter of an
enclosing class or function, the semantic analysis MUST report K09014
TypeParameterInCatchClause.

## REQ-6015

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionPropertyReceiverIsOuterTypeParamIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverIsOuterTypeParamIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/CompanionExtensionReceiverShadowsOuterTypeParamIsClean.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/NamedCompanionExtensionReceiverIsOuterTypeParamIsFlagged.kt]

When an extension function or property in a Kotlin companion object has
the outer class's type parameter as its receiver type, the semantic
analysis MUST report K09015 CompanionExtensionReceiverIsTypeParameter. A
nearer type parameter, classifier, or typealias in scope with the same
name shadows the outer parameter and does not trigger this diagnostic.

## REQ-6016

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/ClassTypeParameterUsedInMethodBodyIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterUsedAsArgumentIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TypeParameterUsedAsReceiverIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/ReifiedClassLiteral.kt]

When a bare name in a Kotlin function body, alone or as a dot receiver,
names an enclosing type parameter and no nearer local or parameter, the
type inference MUST report K09016 TypeParameterNotAValue. `T::class` of
a `reified` type parameter MUST NOT be reported.

## REQ-6017

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/AnnotatedDirectSelfSupertypeReportsCycleOnly.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/DoubledSelfReferenceViaInterfaceIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/DoubledSelfReferenceViaSuperclassIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/FunctionSupertypeExpansionIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/QualifiedNamesakeIsClean.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/QualifiedSelfReferenceIsFlagged.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TransparentTypeArgumentsDoNotGrow.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/TripleNestedSelfReferenceIsFlagged.kt]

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
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjectionInParamInUse.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjectionOutParamOutUse.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjectionSuppressedByComment.kt]

When a Kotlin use-site projection repeats the declared in or out
variance of its type parameter, the semantic analysis MUST report the
warning K09018 RedundantProjection.
