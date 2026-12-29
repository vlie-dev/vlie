---
artifact: requirements
topic: kotlin-diagnostics-call-application
revised: 2026-12-29
---

# Kotlin Diagnostics Call Application requirements

## REQ-6101

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/CallTowerReviewDiagnostics.kt]

When a call inside a Kotlin inline function resolves to that same
enclosing function, the type inference MUST report K11001
RecursionInInline at the call.

## REQ-6102

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/FactoryFunctionBesideInterfaceArityIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/ConstructorBesideFactoryFunctionIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/FactoryFunctionTakesTrailingLambdaIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/HiddenReceiverPropertyGetterNearMiss.kt,
  tests/diagnostics/kotlin/11-call-application/HiddenReceiverPropertyGetterSiblingNearMiss.kt,
  tests/diagnostics/kotlin/11-call-application/ImplicitReceiverFunctionValueErrors.kt,
  tests/diagnostics/kotlin/11-call-application/FactoryFunctionTakesLeadingVarargIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/LeadingVarargThenNamedIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownReceiverIgnoresPlainFunction.kt,
  tests/diagnostics/kotlin/11-call-application/UnresolvedSlotCallDoesNotReportArity.kt,
  tests/diagnostics/kotlin/11-call-application/PackageQualifiedConstructorBesideFunctionIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/DefaultedAndVarargArityIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/ConstructorMappingErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/InheritedDefaultOverrideIsClean.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/NamedImportExcludesInstance.kt,
  tests/diagnostics/kotlin/11-call-application/TrailingLambdaAfterArgumentsIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/UnclosedArgumentListArity.kt,
  tests/diagnostics/kotlin/10-type-inference/TrailingLambdaAfterArgumentsInfersReturnTypeIsClean.kt]

When every candidate of a Kotlin call fails argument mapping with too
many arguments or a missing required parameter (across fixed, defaulted,
and vararg parameters), the type inference MUST report K11002
InvalidArgumentCount.

A written or implicit value receiver with an unresolved type, reachable
upper bound, or incomplete inheritance hierarchy leaves extension
selection inconclusive. An incomplete enclosing implicit receiver also
leaves a bare recovery extension call inconclusive. The type inference
MUST NOT report K11002 from recovery extension candidates alone in these
cases.

Where a constructible class shares the callee's name, its constructors
are candidates too, and the type inference MUST NOT report a call from
the functions' parameters alone.

## REQ-6103

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/TwoOverloadsNoneApplicableIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/StdlibReplaceStringDefaultIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/StdlibReplaceCharDefaultIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/StdlibReplaceFirstDefaultIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/StdlibReplaceExplicitArgumentIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/StdlibSplitVarargDefaultsAreClean.kt,
  tests/diagnostics/kotlin/11-call-application/StdlibReorderedArgumentsAreClean.kt,
  tests/diagnostics/kotlin/11-call-application/SourceOverloadsWithDefaultsAreClean.kt,
  tests/diagnostics/kotlin/11-call-application/StdlibDefaultWithWrongTypeIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/DefaultCallWithUnknownInitializer.kt,
  tests/diagnostics/kotlin/10-type-inference/GenericBoundFailureBesideOtherArity.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericBinaryOverloadFallbackIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaGenericNullableFallbackIsClean.kt,
  tests/pipeline/kotlin/01-expressions/expr_multiline_type_arguments.kt,
  tests/diagnostics/kotlin/11-call-application/StringReplaceTextDefaultIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/StringReplaceCharDefaultIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/StringReplaceFirstDefaultIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/StringReplaceExplicitIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/GenericLibraryCallWithOneArityMatch.kt,
  tests/diagnostics/kotlin/11-call-application/ImplicitReceiverFunctionValueErrors.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionReceiverOverloadsAreClean.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownReceiverMemberCallIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionTypedOverloadIsMoreSpecificIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/IntegerLiteralTakesIntegralParameterTypeIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/IntegerLiteralTakesIntegralParameterTypeIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/RigidTypeVariableArgumentSkipsFunctionTypedOverloadIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/VarargNamedAndSpreadErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/SpreadArrayCompatibilityIsChecked.kt,
  tests/diagnostics/kotlin/11-call-application/ConstructorMappingErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/MixedJavaAndKotlinNamedArgumentPrecedence.kt,
  tests/diagnostics/kotlin/11-call-application/NestedPartialCallOverloadMismatchFires.kt,
  tests/diagnostics/kotlin/10-type-inference/PartialCompletionNestedCallIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/CallableReferenceInapplicableIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/CallableReferenceUnknownInputsAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastAlternativeTypeJoinNearMiss.kt]

When no candidate of a scope-resolved Kotlin call passes applicability
on the mapped argument types, type inference MUST report K11003
InapplicableCandidate if a non-generic candidate, multiple generic
candidates, or a single classpath generic candidate receiving a
judgeable callable-reference argument accepts the call's argument
mapping, or when an overloaded callable reference with complete known
candidates fits no overload of a concrete expected callable type. If
just one source generic candidate accepts the call's argument mapping,
generic inference owns constraint diagnostics. A scope-resolved Kotlin
candidate whose supplied arguments map to its value parameters MUST
remain eligible when all unbound parameters are defaulted (including
inherited defaults on overrides) or empty varargs.

## REQ-6104

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/UnknownNamedArgumentIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgumentOnMemberIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/UnknownNamedArgumentSecondArgIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/LibraryExtensionUnknownNamedArgumentIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/LibraryExtensionNamedArgumentsAreClean.kt,
  tests/diagnostics/kotlin/11-call-application/VarargNamedAndSpreadErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/ConstructorMappingErrorsAreFlagged.kt]

When a named argument's label matches no declared parameter of the
single Kotlin candidate (or of every candidate at the same argument
index and label) of a call, the type inference MUST report K11004
UnknownNamedArgument.

## REQ-6105

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/ArgumentPassedTwiceByNameIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/ArgumentPassedTwiceOnMemberIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/ArgumentPassedTwicePositionalThenNamedIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/LibraryExtensionRepeatedNamedArgumentIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/LibraryExtensionNamedArgumentsAreClean.kt,
  tests/diagnostics/kotlin/11-call-application/VarargNamedAndSpreadErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/ConstructorMappingErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/DefaultedAndVarargArityIsFlagged.kt]

When a named argument or trailing lambda in a Kotlin call targets a
parameter already bound by a positional or another named argument, the
type inference MUST report K11005 ArgumentPassedTwice.

## REQ-6106

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowedOnJavaMethodIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowedOnJavaMethodSecondArgIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowedOnJavaMethodViaInterfaceIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowedOnJavaBytecodeIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/JavaBytecodeNamedArgFallsBackToKotlinExtensionIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/ConstructorMappingErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/MixedJavaAndKotlinNamedArgumentPrecedence.kt]

When a Kotlin call passes a named argument to a candidate declared in
Java (source file or bytecode without Kotlin metadata) and no applicable
Kotlin candidate accepts the call, the type inference MUST report K11006
NamedArgumentsNotAllowed.

## REQ-6107

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalOnMemberIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalThreeArgsIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/PositionalAfterNamedInPosition.kt,
  tests/diagnostics/kotlin/11-call-application/TrailingLambdaPlacement.kt,
  tests/diagnostics/kotlin/11-call-application/TrailingLambdaAfterNamedArgumentsIsClean.kt]

When a positional argument inside the parentheses of a Kotlin call
follows a named argument that isn't in its own parameter's position, the
type inference MUST report K11007 MixingNamedAndPositionalArguments at
the positional argument. A lambda after the parentheses is not a
positional argument.

## REQ-6108

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/NonVarargSpreadFixedParamIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/NonVarargSpreadIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/NonVarargSpreadOnMemberIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/CallTowerReviewDiagnostics.kt,
  tests/diagnostics/kotlin/11-call-application/NonTrailingVarargAndSpreadIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/VarargNamedAndSpreadErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/ConstructorMappingErrorsAreFlagged.kt]

When a spread argument in a Kotlin call to a single resolvable candidate
(or to a call whose candidates declare no vararg parameter or all reject
the spread as non-vararg) falls outside that candidate's vararg
parameter, the type inference MUST report K11008 NonVarargSpread.

## REQ-6109

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/SpreadOfNullableArrayFixedThenVarargIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/SpreadOfNullableArrayIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/SpreadOfNullableArrayOnMemberIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/VarargNamedAndSpreadErrorsAreFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/ConstructorMappingErrorsAreFlagged.kt]

When a spread argument targeting a Kotlin candidate's vararg parameter
has a nullable array type, the type inference MUST report K11009
SpreadOfNullableArray.

## REQ-6110

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/TailRecursionInTryIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/TailRecursionInTryMemberFunctionIsFlagged.kt,
  tests/diagnostics/kotlin/11-call-application/TailRecursionInTryNoReturnIsFlagged.kt]

When a tailrec Kotlin function calls itself inside a try block, the flow
analysis MUST report K11010 TailRecursionInTry.

## REQ-6111

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/11-call-application/DefaultedAndVarargArityIsFlagged.kt]

When a trailing lambda outside parentheses in a Kotlin call targets a
vararg parameter on every candidate, the type inference MUST report
K11011 VarargOutsideParentheses.
