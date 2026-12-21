---
artifact: requirements
topic: kotlin-diagnostics-smart-casts
revised: 2026-12-19
---

# Kotlin Diagnostics Smart Casts requirements

## REQ-6401

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/17-smart-casts/MemberVarSmartcastImpossible.kt, tests/diagnostics/kotlin/17-smart-casts/MemberVarSmartcastImpossibleAfterAndGuard.kt, tests/diagnostics/kotlin/17-smart-casts/MemberVarSmartcastImpossibleViaThisQualifier.kt]

When a Kotlin read needs a smart cast on a member property declared var, the type inference MUST report K17001 MutablePropertySmartcastImpossible.

## REQ-6402

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossible.kt, tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossibleAfterAndGuard.kt, tests/diagnostics/kotlin/17-smart-casts/CustomGetterSmartcastImpossibleViaThisQualifier.kt, tests/diagnostics/kotlin/17-smart-casts/ExplicitDefaultGetterIsStable.kt]

When a Kotlin read needs a smart cast on a val member property with a custom getter, the type inference MUST report K17002 CustomGetterSmartcastImpossible. An explicit default getter without a body preserves the stability of a final val.

## REQ-6403

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossible.kt, tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossibleAfterAndGuard.kt, tests/diagnostics/kotlin/17-smart-casts/DelegatedPropertySmartcastImpossibleViaThisQualifier.kt]

When a Kotlin read needs a smart cast on a delegated val member property without a custom getter, the type inference MUST report K17003 DelegatedPropertySmartcastImpossible.

## REQ-6404

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/17-smart-casts/AbstractPropertySmartcastImpossible.kt, tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossible.kt, tests/diagnostics/kotlin/17-smart-casts/OpenPropertySmartcastImpossibleViaThisQualifier.kt]

When a Kotlin read needs a smart cast on an open or abstract val member property with no custom getter or delegate, the type inference MUST report K17004 OpenPropertySmartcastImpossible.

## REQ-6405

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible.kt, tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleNestedLambda.kt, tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossibleViaLocalFunction.kt]

When a Kotlin read needs a smart cast on a local var that a lambda or local function in the same body reassigns from outside its declaring scope, the type inference MUST report K17005 CapturedVariableSmartcastImpossible.

## REQ-6406

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver.kt, tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiverAfterAndGuard.kt, tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiverViaLocalFunction.kt]

When a bare Kotlin call invokes a captured, closure-reassigned local var whose narrowing is the only reason the callee is non-null, the type inference MUST report K17006 SmartcastImpossibleOnImplicitInvokeReceiver.

## REQ-6407

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin read needs a smart cast on a Kotlin property declared in classpath bytecode rather than workspace source, the type inference MUST report K17007 CrossModulePropertySmartcastImpossible.
