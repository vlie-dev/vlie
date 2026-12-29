---
artifact: requirements
topic: kotlin-diagnostics-smart-casts
revised: 2026-12-29
---

# Kotlin Diagnostics Smart Casts requirements

## REQ-6401

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/MemberVarSmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/MemberVarSmartcastImpossibleAfterAndGuard.kt,
  tests/diagnostics/kotlin/17-smart-casts/MemberVarSmartcastImpossibleViaThisQualifier.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstablePropertyPassedToNullableParameterIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstablePropertyPassedToNullableParameterIsFlagged.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableReceiverNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableReceiverTakenByDeclaredTypeIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableSuperclassArgument.kt,
  tests/layers/types/kotlin/UnstableArgumentScopeTower.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstablePropertyNamedNullableArgumentIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstablePropertyNamedArgumentNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/QualifiedMutablePropertySmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/QualifiedPathSmartCastEndsWithAWrite.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCallEqualitySmartCastsReceiver.kt,
  tests/diagnostics/kotlin/17-smart-casts/MemberPropertyImplicitInvokeSmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstablePropertyNullableUsesAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCastNullOriginsWrites.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentOfLocalCallableIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentOfLocalCallableNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentTakenInOuterScopeIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableBranchValueNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableBranchValueTakenByDeclaredTypeIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableNonNullTypeTestDemands.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCallResultProvesNothing.kt,
  tests/diagnostics/kotlin/17-smart-casts/SafeCallResultSmartCastsReceiverIsClean.kt]

When a Kotlin read needs a smart cast on a member property declared var,
the type inference MUST report K17001
MutablePropertySmartcastImpossible. A use that takes the declared type
of the property needs no smart cast, also when the property gives a
branching expression its value, and a function further out that takes it
MUST be called before a nearer one that doesn't.

## REQ-6402

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossibleAfterAndGuard.kt,
  tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossibleViaThisQualifier.kt,
  tests/diagnostics/kotlin/17-smart-casts/ExplicitDefaultGetterIsStable.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableGetterWhenSubjectIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/MemberPropertyImplicitInvokeSmartcastImpossible.kt]

When a Kotlin read needs a smart cast on a val member property with a
custom getter, the type inference MUST report K17002
CustomGetterSmartcastImpossible. An explicit default getter without a
body preserves the stability of a final val.

## REQ-6403

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossibleAfterAndGuard.kt,
  tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossibleViaThisQualifier.kt,
  tests/diagnostics/kotlin/17-smart-casts/MemberPropertyImplicitInvokeSmartcastImpossible.kt]

When a Kotlin read needs a smart cast on a delegated val member property
without a custom getter, the type inference MUST report K17003
DelegatedPropertySmartcastImpossible.

## REQ-6404

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/AbstractPropertySmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossibleViaThisQualifier.kt,
  tests/diagnostics/kotlin/17-smart-casts/InterfacePropertySmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/OverridePropertyStability.kt,
  tests/diagnostics/kotlin/17-smart-casts/MemberPropertyImplicitInvokeSmartcastImpossible.kt]

When a Kotlin read needs a smart cast on an open or abstract val member
property with no custom getter or delegate, the type inference MUST
report K17004 OpenPropertySmartcastImpossible. A property of an
interface is open, and an `override` property is open unless it is
`final` or its class can't be subclassed.

## REQ-6405

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleNestedLambda.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleViaLocalFunction.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleViaAnonymousObjectMethod.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleViaNestedAnonymousObject.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleViaClosureInAnonymousObject.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleViaLocalClass.kt,
  tests/diagnostics/kotlin/17-smart-casts/EditAnonymousObjectMethodWriteMakesSmartCastUnstable.kt,
  tests/layers/types/kotlin/CapturedVariableCompletedTypes.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableReadBeforeClosureIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableInAnonymousObjectInPlaceBodiesIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableMemberReadOrder.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableShadowedInAnonymousObjectIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleReadInEarlierClosure.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleViaSameNamedMember.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableReadInEarlierInPlaceClosureIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableReadInLaterCallArgumentIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableCallbackInMemberBodyIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableCompletedTypes.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableExplicitNullAssertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableImplicitNullSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableWrittenInPlaceIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableNestedInPlaceAndEscaping.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableStringInterpolation.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableTypePreservingWrites.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableNullableUsesAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariablePlatformAndErrorWrites.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableWideningWrites.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableTypeTestAndCopyDemands.kt]

When a Kotlin read needs a smart cast on a local var that a closure
reassigns from outside its declaring scope, and the read comes after
that closure starts or sits inside a closure that doesn't run in place,
and a relevant reassignment can break the narrowing, type inference MUST
report K17005 CapturedVariableSmartcastImpossible. A closure is a lambda
or local function in the same body, a method of an anonymous object or
any member body of a local class declared in the body, or a closure
inside one of those member bodies. A write directly in an anonymous
object's `init` block, property initializer or accessor is not in a
closure. A lambda argument enters after its call's other arguments, and
it runs in place when its callee declares `callsInPlace` for it or
inlines it. Any other read keeps its smart cast. An explicit `!!` on a
captured nullable local MUST accept its declared type when the only
refinement needed is non-nullness, including after a type test. Its
non-null result MUST satisfy the consuming expression's type
requirements.

A smart cast MUST remain stable when every relevant capturing
reassignment stores a subtype of its narrowed type. This rule applies to
each closure kind in body-resolution order, including member reads and
delayed lambda arguments. A candidate with no type at the read,
including an augmented assignment that selects an assignment operator,
does not establish preservation. An update operator callable on the
declared receiver MUST NOT demand its narrowing when the same operator
applies to that type. A resolved erroneous type MUST NOT add a stability
diagnostic. Flexible platform types participate in the subtype check.
The inferred type of a direct untyped copy requires variable identity
stability, independently of whether capturing writes preserve the
narrowed type.

## REQ-6406

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/CapturedVariableCallbackInMemberBodyIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableExplicitNullAssertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableImplicitNullSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableMemberReadOrder.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiverAfterAndGuard.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiverViaLocalFunction.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiverViaAnonymousObject.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiverReadInEarlierClosure.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableReadBeforeClosureIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableWideningWrites.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableTypePreservingWrites.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableReadInEarlierInPlaceClosureIsClean.kt]

When a bare Kotlin call invokes a local var whose smart cast REQ-6405
judges unstable at the call, and its narrowing is the only reason the
callee is non-null, the type inference MUST report K17006
SmartcastImpossibleOnImplicitInvokeReceiver. Invoking the non-null
result of an explicit assertion (`g!!()`) MUST remain valid when the
call otherwise satisfies the function type.

## REQ-6407

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/CrossModulePropertySmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/CrossModulePropertySmartcastImpossibleViaThisQualifier.kt,
  tests/diagnostics/kotlin/17-smart-casts/CrossModulePropertySmartcastCleanForPlainJavaField.kt,
  tests/diagnostics/kotlin/17-smart-casts/MemberPropertyImplicitInvokeSmartcastImpossible.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentNeedsSmartcast.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableArgumentTakenByDeclaredTypeIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableSubjectAsMapIndexIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableNonNullTypeTestDemands.kt]

When a Kotlin read needs a smart cast on a Kotlin property declared in
classpath bytecode rather than workspace source, the type inference MUST
report K17007 CrossModulePropertySmartcastImpossible. A call argument
needs one only when no function in scope takes its declared type: an
extension that takes that type MUST be called before a member that
doesn't.
