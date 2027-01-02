---
artifact: requirements
topic: kotlin-diagnostics-modifiers
revised: 2026-12-19
---

# Kotlin Diagnostics Modifiers requirements

## REQ-5651

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/02-modifiers-and-declaration,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When the suspend modifier appears twice in a Kotlin function type, the
parser MUST report K02001 DuplicateSuspendModifier.

## REQ-5652

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin function-type parameter has a default value, the parser
MUST report K02002 FunTypeParamNoDefault.

## REQ-5653

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/02-modifiers-and-declaration,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a modifier other than suspend appears on a Kotlin function-type
parameter, the parser MUST report K02003 ModifierNotAllowedInFunType.

## REQ-5654

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/02-modifiers-and-declaration,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When val or var appears on a Kotlin function-type parameter, the parser
MUST report K02004 ValVarNotAllowedInFunType.

## REQ-5655

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin catch-clause parameter has a default value, the parser
MUST report K02005 CatchParamNoDefault.

## REQ-5656

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/02-modifiers-and-declaration,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a modifier keyword appears before the loop variable in a Kotlin for
header, the parser MUST report K02006 ModifierNotAllowedInForParam.

## REQ-5657

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/02-modifiers-and-declaration,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When val or var appears before the loop variable in a Kotlin for header,
the parser MUST report K02007 ValVarNotAllowedInForParam.

## REQ-5658

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/02-modifiers-and-declaration,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When val or var appears before the parameter name in a Kotlin catch
clause, the parser MUST report K02008 ValVarNotAllowedInCatchParam.

## REQ-5659

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/modifier.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration]

When a modifier keyword appears more than once in one Kotlin modifier
list, the syntax analysis MUST report K02009 DuplicateModifier at the
repeated occurrence, unless that occurrence already has a modifier error
under the order of REQ-5660.

## REQ-5660

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/compatibility.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/modifier.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/01-syntax/ModifiersWithoutDeclaration.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration]

When one Kotlin modifier list holds two modifiers that kotlinc rejects
together, the syntax analysis MUST report K02010 ConflictingModifiers at
each of them that has no modifier error yet. It MUST compare each
modifier with those before it in source order and give each at most one
error, the first found, as kotlinc does.

## REQ-5661

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/modifier.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration]

When a Kotlin modifier is applied to a declaration kind it does not
apply to, the syntax analysis MUST report K02011 ModifierNotApplicable.

## REQ-5662

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/02-modifiers-and-declaration,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin val property declares a set accessor, the syntax analysis
MUST report K02012 ValWithSetter once for each setter.

## REQ-5663

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/02-modifiers-and-declaration/PropertyInitializerOwnership.kt,
  tests/diagnostics/kotlin/16-delegation/ConstDelegatedProperty_const_property.kt]

When a Kotlin const val declaration has neither an initializer nor a
delegate, the syntax analysis MUST report K02013
ConstWithoutInitializer. The delegated condition belongs to K16011
(REQ-6353).

## REQ-5664

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ConstValInObjectAccessorIsFlagged.kt]

When a Kotlin const val's innermost declaration frame is a class body,
function body, accessor, secondary constructor, lambda, or statement
block rather than the file top level or an object, the syntax analysis
MUST report K02014 ConstInWrongScope.

## REQ-5665

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/property.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/PropertyInitializerOwnership.kt,
  tests/diagnostics/kotlin/16-delegation/AbstractDelegatedProperty_abstract_property.kt]

When an abstract Kotlin property without a delegate has an initializer
or an accessor body, the syntax analysis MUST report K02015
AbstractPropertyWithInitializer. A delegated declaration is checked by
K16008 and K16010 (REQ-6353).

## REQ-5666

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the lateinit modifier is applied to a Kotlin val property, the
syntax analysis MUST report K02016 LateinitOnVal.

## REQ-5667

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin lateinit property has an initializer, the syntax analysis
MUST report K02017 LateinitWithInitializer.

## REQ-5668

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/02-modifiers-and-declaration/GetterWithExplicitParameters.kt]

When a Kotlin property getter declares a non-empty parameter list, the
syntax analysis MUST report K02018 GetterWithExplicitParameters.

## REQ-5669

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an abstract Kotlin property's nearest enclosing class is not an
interface, abstract, enum, or sealed class, the syntax analysis MUST
report K02019 AbstractPropertyInNonAbstractClass.

## REQ-5670

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an abstract Kotlin function has a block or expression body, the
syntax analysis MUST report K02020 AbstractFunctionWithBody.

## REQ-5671

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an external Kotlin function has a body other than the
definedExternally form, the syntax analysis MUST report K02021
ExternalFunctionWithBody.

## REQ-5672

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an abstract Kotlin function's nearest enclosing class is not an
interface, abstract, enum, or sealed class, the syntax analysis MUST
report K02022 AbstractFunctionInNonAbstractClass.

## REQ-5673

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When a Kotlin function, secondary-constructor, or primary-constructor
parameter list holds more than one vararg parameter, the syntax analysis
MUST report K02023 MultipleVarargParameters at each vararg after the
first.

## REQ-5674

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/02-modifiers-and-declaration/ConcreteFunctionWithoutBody_missing_top_level_body.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ConcreteFunctionWithoutBody_missing_member_body.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ConcreteFunctionWithoutBodyInsideInterface.kt,
  crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

In both diet and full mode, the parser MUST report K02024
ConcreteFunctionWithoutBody once for each parsed named Kotlin function
declaration that lacks a body and requires one. Abstract, external, and
expect functions and functions in an interface, expect, or external
context are exempt.

## REQ-5675

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration]

When a Kotlin destructuring declaration has no equals-sign initializer,
including one that uses by delegation instead, the syntax analysis MUST
report K02025 InitializerRequiredForDestructuringDeclaration.

## REQ-5676

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When a Kotlin local or property val or var has neither a declared type
nor an initializer, the syntax analysis MUST report K02026
VariableWithNoTypeNoInitializer.

## REQ-5677

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/InterfaceAccessorLocalPropertiesAreClean.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/InterfacePropertyInitializerIsFlagged.kt]

When a Kotlin direct interface member property, a property with no
backing field, or a property with a conflicting explicit field
declaration has an initializer, the syntax analysis MUST report K02027
PropertyInitializerError.

## REQ-5678

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/function.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ValOrVarOnParameter_continues_after_anonymous_fun_val_param.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ValOrVarOnParameter_plain_anonymous_function_parameter.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ValOrVarOnParameter_val_on_function_parameter.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ValOrVarOnParameter_val_or_var_on_anonymous_function_parameter.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/ValOrVarOnParameter_var_on_secondary_constructor_parameter.kt]

When a Kotlin function, anonymous-function, or secondary-constructor
parameter carries val or var, the syntax analysis MUST report K02028
ValOrVarOnParameter.

## REQ-5679

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-kotlin-tests/src/function.rs,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/InlineParameterModifierWithoutInline_plain_anonymous_function_param.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/InlineParameterModifierWithoutInline_continues_after_anonymous_fun_modifier.kt,
  tests/diagnostics/kotlin/02-modifiers-and-declaration/InlineParameterModifierWithoutInline_anonymous_function_params.kt,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs]

When noinline or crossinline marks a value parameter of a Kotlin
function that is not inline, the syntax analysis MUST report K02029
InlineParameterModifierWithoutInline.
