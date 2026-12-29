---
artifact: requirements
topic: kotlin-diagnostics-resolution
revised: 2026-12-19
---

# Kotlin Diagnostics Resolution requirements

## REQ-5851

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/UnresolvedInBoundAndReceiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedNullableAndQualified.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedSupertype.kt,
  tests/diagnostics/kotlin/06-resolution/NestedTypeAliases.kt,
  tests/diagnostics/kotlin/06-resolution/SyntaxErrorInTypePosition.kt,
  tests/diagnostics/kotlin/06-resolution/TypealiasRecoveryResolvesNothing.kt,
  tests/diagnostics/kotlin/06-resolution/LocalTypeAliasNamesAType.kt,
  tests/diagnostics/kotlin/06-resolution/LocalTypeAliasQualifiesNothing.kt]

When a named Kotlin type reference in a type position is not an in-scope
type parameter or same-file type and resolves to no declaration, the
semantic analysis MUST report K06001 UnresolvedTypeRef.

## REQ-5852

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/kotlin/06-resolution/ReturnLabelTargets.kt,
  crates/vlie-parser/src/ast/kotlin/labels.rs]

When a Kotlin labeled return names a label that matches no explicit
label, no implicit label of a function literal or an anonymous function
and no name of a function around it, the semantic analysis MUST report
K06002 UnresolvedLabel. A function literal or an anonymous function with
an explicit label has no implicit one.

## REQ-5853

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a qualified Kotlin type reference names an entry of an enum
declaration, the semantic analysis MUST report K06003 EnumEntryAsType.

## REQ-5854

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/vlie-def/src/decl_provider/kotlin_api.rs,
  crates/vlie-def/src/type_aliases.rs,
  crates/vlie-resolve/src/resolve/tests.rs,
  tests/diagnostics/kotlin/06-resolution/ApiVersionBinaryCallablesUnavailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionCompetingOverloads.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionCompetingOverloadsAvailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionDefaultsToLanguageVersion.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionEnumEntries.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionGetterOnlyWriteAndReference.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionHiddenOverride.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionObjectMemberImport.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionSourceCallablesUnavailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionStdlibAvailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionStdlibUnavailable.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionSupertypeConstructors.kt,
  tests/diagnostics/kotlin/06-resolution/ApiVersionTypeAliasExpansion.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionTypedPropertyCallIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedBareName.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasMemberUseIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasDeclarationIdentityClean.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasExpressionIdentityClean.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasMemberUseOfUnknownMember.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasArgumentAndNullabilityAreKept.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryTypeAliasMemberUseIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryTypeAliasUnknownMember.kt,
  tests/diagnostics/kotlin/06-resolution/QualifiedNestedClassConstructorCallsAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/TimerTaskReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/InitBlockSeesConstructorParametersIsClean.kt,
  tests/diagnostics/kotlin/23-exceptions/CatchParameterResolvesInItsBlockIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/NestedSafeCastNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastSelectorWriteNearMiss.kt,
  tests/diagnostics/kotlin/10-type-inference/PostponedAtomReceiverMissingMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PostponedAtomObjectArgumentMissingMember.kt]

When a Kotlin callee, bare name, qualifier segment, or member access
resolves to no value anywhere in the resolution tower, the type
inference MUST report K06004 UnresolvedReference.

## REQ-5855

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/BareCompanionValueClean.kt,
  tests/diagnostics/kotlin/06-resolution/BuiltinCompanionValueClean.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierAsArgument.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierAsExpressionBody.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierAsLocalValue.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierBuiltinAsValue.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierUnitAsValueClean.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionBuiltinAny.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionEnumClass.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionInterface.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionSiblingRecovery.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionValueClass.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionAbstractClass.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionJavaClassFile.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionJavaRecord.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionSameNameFactoryFunction.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionValueHasCompanionTypeClean.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionValueIsNotItsClassTypeFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierInParenthesesIsAQualifierClean.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObjectKindsAreValuesClean.kt,
  crates/vlie-def/src/decl_provider.rs,
  crates/vlie-stubs/src/kotlin_metadata.rs]

When a Kotlin name in bare value position resolves only to a classifier
that is not an object, type inference MUST treat the classifier as a
value only through its companion object and MUST report K06009
NoCompanionObject (REQ-9947) when the classifier is proven to have none.
Type inference MUST NOT report K06005 ResolutionToClassifier for that
condition, because `kotlinc` 2.x reports `NO_COMPANION_OBJECT` for a
standalone classifier and reserves `RESOLUTION_TO_CLASSIFIER` for call
resolution.

## REQ-5856

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin nested class is reached, as a reference or a constructor
call, through a receiver that is an instance value rather than a static
type reference, the type inference MUST report K06006
NestedClassViaInstance.

## REQ-5857

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/InvokeNonCallableLocalVal.kt,
  tests/diagnostics/kotlin/06-resolution/UncallableLocalHidesNoFunctionIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/PropertyThatCantBeInvokedIsFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/QualifiedCallBesideSameNamedValueIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LocalExtensionFunctionsTakeTheirReceiver.kt,
  tests/diagnostics/kotlin/06-resolution/ValuesWithNoInvokeHideNoFunction.kt,
  tests/diagnostics/kotlin/06-resolution/NonInvokableValueDoesNotHideFunctionIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ValuesWithNoInvokeHideNoReceiverFunction.kt,
  tests/diagnostics/kotlin/06-resolution/ValuesWhoseInvokeTakesNoLambdaHideNoFunction.kt]

When a Kotlin call's callee is a value whose fully known type is neither
a function type nor reachable by any invoke member or extension, the
type inference MUST report K06007 FunctionExpected.

## REQ-5858

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/SpecificOverloadBeatsSelfBoundedOneIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadPrefersFewerOmittedDefaults.kt,
  tests/diagnostics/kotlin/06-resolution/ReorderedOverloadsAreAmbiguous.kt,
  tests/it/kotlin_source_sets.rs,
  tests/diagnostics/kotlin/06-resolution/StringContainsStringIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/StringContainsCharIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/StringContainsRegexIsClean.kt,
  crates/vlie-infer/src/lib.rs,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionIntExtremaIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionDoubleExtremaIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionOtherExtremaIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionArraySortIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionRegexSplitIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionReceiverOverloadsAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionTypedOverloadIsMoreSpecificIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionArrayBoundReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/CollectionBoundReceiverIntersectIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/CollectionBoundReceiverAmbiguityIsFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/BoundedReceiverJavaInteropIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/BoundedReceiverRecoveryAndMismatch.kt,
  tests/diagnostics/kotlin/06-resolution/CallTowerReviewClean.kt,
  tests/diagnostics/kotlin/06-resolution/CallTowerReviewAmbiguity.kt,
  tests/diagnostics/kotlin/06-resolution/CallTowerReviewCascade.kt,
  tests/diagnostics/kotlin/11-call-application/SumOfCallbackInputsClean.kt,
  tests/layers/types/kotlin/CallTowerLibrarySpecificity.kt,
  tests/layers/types/kotlin/CollectionBoundReceiverIntersect.kt]

When two or more Kotlin overload candidates are applicable to a call's
inferred argument types and Kotlin's specificity rules yield no unique
most specific candidate, the type inference MUST report K06008
OverloadResolutionAmbiguity.

## REQ-5860

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin dotted path in value position names a package as a whole
and no type, the semantic analysis MUST report K06010
ExpressionExpectedPackageFound.

## REQ-5861

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/WrongReceiverExtension.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionOfAnotherFileWithOtherReceiverFires.kt,
  tests/diagnostics/kotlin/06-resolution/ReceiverMeetsTypeParameterBounds.kt,
  tests/diagnostics/kotlin/06-resolution/WrongReceiverThroughSafeInfixAndIndexCalls.kt,
  tests/diagnostics/kotlin/06-resolution/WrongReceiverThroughSafePropertyAccess.kt,
  tests/diagnostics/kotlin/06-resolution/DefaultImportOfAnotherReceiverLeavesNameUnresolved.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionsOfOtherReceiversFireNoneApplicable.kt,
  tests/diagnostics/kotlin/06-resolution/ActualExtensionOfAnotherReceiverFiresOnce.kt,
  tests/it/multiplatform.rs]

When a Kotlin member access finds no class member but same-file
extensions of that name exist and the receiver is compatible with none
of their resolved receivers, the type inference MUST report K06011
UnresolvedReferenceWrongReceiver. A call written through a receiver that
no member answers MUST report it when exactly one extension function of
the name is in a scope other than the default imports and it doesn't
take the receiver; several such extensions MUST report K11003
InapplicableCandidate, and extensions of the name that only default
imports bring in MUST leave the call to K06004 UnresolvedReference.

## REQ-5862

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an unqualified Kotlin callable reference names an annotation class
constructor, the type inference MUST report K06012
CallableReferenceLhsNotAClass.

## REQ-5863

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/06-resolution,
  crates/vlie-testsuite/tests/diagnostics.rs]

When a named Kotlin import resolves to a class present in the classpath
index whose class file fails to parse, the import map MUST report K06013
DeserializationError.

## REQ-5864

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/06-resolution,
  crates/vlie-testsuite/tests/diagnostics.rs]

When a named Kotlin import resolves to a loadable classpath class whose
immediate superclass or interface resolves nowhere in source or on the
classpath, the import map MUST report K06014 MissingDependencyClass.

## REQ-5865

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguityComponentN.kt,
  tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguityHasNext.kt,
  tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguityIterator.kt,
  tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguityIteratorInScript.kt,
  tests/diagnostics/kotlin/06-resolution/ConventionCallAmbiguityHasNextInScript.kt]

When a Kotlin delegate, for-loop, or destructuring convention function
resolves to two or more arity-applicable members in the receiver's
member closure, the type inference MUST report K06015
ConventionCallAmbiguity.

## REQ-5866

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguityClassMember.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguityLocalVal.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguityParameter.kt,
  tests/diagnostics/kotlin/06-resolution/EnumCompanionExtensionWhenAmbiguity.kt,
  tests/diagnostics/kotlin/06-resolution/SealedWhenTransitiveAmbiguity.kt,
  tests/diagnostics/kotlin/06-resolution/SealedWhenTopLevelValueAmbiguity.kt,
  tests/diagnostics/kotlin/06-resolution/SealedWhenCallableNames.kt,
  tests/diagnostics/kotlin/06-resolution/SealedWhenImportedSameLeaf.kt]

When a bare Kotlin `when` arm names an enum constant of the subject's
type or a singleton object subtype of the subject's sealed type (direct
or through sealed intermediates), and also denotes a distinct local,
parameter, captured local, value member, or top-level property, type
inference MUST report K06016 ContextSensitiveResolutionAmbiguity. For a
sealed-object shorthand, a distinct visible classifier value also
conflicts when ordinary scope supplies no value candidate.

## REQ-5867

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/CallTowerReviewContext.kt]

When more than one context parameter of the nearest enclosing Kotlin
function matches a context parameter required by a called function, the
type inference MUST report K06017 AmbiguousContextArgument.

## REQ-9947

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/BareCompanionValueClean.kt,
  tests/diagnostics/kotlin/06-resolution/BuiltinCompanionValueClean.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierAsArgument.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierAsExpressionBody.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierAsLocalValue.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierBuiltinAsValue.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierUnitAsValueClean.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionBuiltinAny.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionEnumClass.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionInterface.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionSiblingRecovery.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionValueClass.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionAbstractClass.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionJavaClassFile.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionJavaRecord.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionSameNameFactoryFunction.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionValueHasCompanionTypeClean.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionValueIsNotItsClassTypeFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierInParenthesesIsAQualifierClean.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObjectKindsAreValuesClean.kt,
  crates/vlie-def/src/decl_provider.rs,
  crates/vlie-stubs/src/kotlin_metadata.rs, tests/it/multiplatform.rs]

When a Kotlin expression is a bare class, interface, or enum class name
with no companion object standing where a value is expected (such as
`val x = Foo`), type inference MUST report K06009 NoCompanionObject at
that name.

A classifier that has a companion object (such as `String`) is a valid
value expression and MUST NOT trigger K06009. A member access through a
class name without a companion object MUST NOT trigger K06009, matching
`kotlinc` 2.x, which reports `NO_COMPANION_OBJECT` only on the bare
value-position expression and reports an unresolved reference on member
access.

## REQ-9948

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ClassNameReachesNoInstanceMember.kt,
  tests/diagnostics/kotlin/06-resolution/ClassNameReachesItsCompanionPastInstanceMembersClean.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionPropertyOverEnumEntryProperty.kt,
  tests/diagnostics/kotlin/06-resolution/ClassNameCompanionCallbacksAndJavaGettersClean.kt,
  tests/diagnostics/kotlin/06-resolution/ClassNameCompanionDiagnostics.kt]

When a Kotlin member read or call uses the name of a class, interface or
enum class as its receiver, as in `Foo.bar` or `J.stat()`, type
inference MUST select only among the class's static members, its nested
classifiers, and the members and extensions of its own companion object,
the inherited ones included. An instance member MUST neither answer the
access nor hide a companion member. When nothing there takes the name
and the closures of the class and of its companion are fully known, type
inference MUST report an unresolved reference at the access.

kotlinc 2.x reports `UNRESOLVED_REFERENCE` there, for a Kotlin class and
a Java one alike, because a class name is no instance of the class. A
superclass's companion object isn't reached through a subclass's name. A
Java static getter `getStat()` gives no property `stat`, since Kotlin
reads only instance getters as properties.
