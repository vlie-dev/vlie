---
artifact: requirements
topic: java-diagnostics-modifiers-declaration
revised: 2026-12-19
---

# Java Diagnostics Modifiers Declaration requirements

## REQ-4203

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/VarargNotLastParameter.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarargNotLastParameter_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarargNotLastParameter_003.java]

When a method or constructor parameter list has a non-vararg parameter
after a vararg (`...`) parameter, the syntax analysis MUST report J02004
VarargNotLastParameter on each later non-vararg parameter.

## REQ-4204

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/MultipleVarargParameters.java,
  tests/diagnostics/java/02-modifiers-and-declaration/MultipleVarargParameters_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/MultipleVarargParameters_003.java]

When a method or constructor parameter list declares a second vararg
(`...`) parameter, the syntax analysis MUST report J02005
MultipleVarargParameters once on the list.

## REQ-4205

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody_003.java,
  tests/diagnostics/java/02-modifiers-and-declaration/IllegalMethodBody_explicit_abstract.java]

When a method declaration outside an interface or annotation interface
carries `abstract` and has a body block, the syntax analysis MUST report
J02006 AbstractMethodWithBody.

## REQ-4206

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody_after_failed_parse.java,
  tests/diagnostics/java/02-modifiers-and-declaration/NativeMethodWithBody.java,
  tests/diagnostics/java/02-modifiers-and-declaration/NativeMethodWithBody_002.java]

When a method declaration carries `native` and has a body block, the
syntax analysis MUST report J02007 NativeMethodWithBody.

## REQ-4207

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier.java,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier_003.java]

When the same modifier keyword appears twice in one modifier list, the
syntax analysis MUST report J02008 DuplicateModifier on the repeated
token.

## REQ-4208

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody_after_failed_parse.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ConflictingModifiers.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ConflictingModifiers_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractStrictfp_release_8.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractStrictfp_release_17.java]

When one modifier list holds two of `public`, `private`, and
`protected`, or `abstract` with `final`, `final` with `volatile`, or on
a method `abstract` with `static` or `private`, or `native` with
`strictfp`, the syntax analysis MUST report J02009 ConflictingModifiers
once for the first conflict.

## REQ-4209

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers/ModifierNotAllowed_static_class_in_inner_class_below_release_16.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody_after_failed_parse.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ConflictingModifiers_interface_member_type_access.java]

When `transient` or `volatile` modifies a method, or `native`,
`synchronized`, or `abstract` modifies a field, the syntax analysis MUST
report J02010 ModifierNotAllowed on the offending token.

## REQ-4210

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/ModifierOnLocalVariable.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ModifierOnLocalVariable_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ModifierOnLocalVariable_003.java]

When a local-variable declaration carries a modifier keyword other than
`final`, the syntax analysis MUST report J02011 ModifierOnLocalVariable.

## REQ-4211

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/AbstractNative.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractNative_003.java]

When a method is declared both `abstract` and `native`, the syntax
analysis MUST report J02012 AbstractNative.

## REQ-4212

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/AbstractSynchronized.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractSynchronized_003.java]

When a method is declared both `abstract` and `synchronized`, the syntax
analysis MUST report J02013 AbstractSynchronized.

## REQ-4214

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/CatchParameterWithIllegalModifier.java,
  tests/diagnostics/java/02-modifiers-and-declaration/CatchParameterWithIllegalModifier_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/CatchParameterWithIllegalModifier_003.java]

When a catch parameter carries a modifier keyword other than `final`,
the syntax analysis MUST report J02015
CatchParameterWithIllegalModifier.

## REQ-4215

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/IllegalMethodBody_explicit_abstract.java]

When a method outside an interface or annotation type, with neither
`abstract` nor `native`, has no body, or when an interface method that
is neither `default`, `static`, nor `private` has a body, the parser
MUST report J02016 IllegalMethodBody (matching javac's
`compiler.err.intf.meth.cant.have.body` for the interface case). An
`abstract` method with a body MUST report only J02006 and MUST NOT also
report J02016.

## REQ-4217

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]

When a class, interface, enum, record, annotation interface, or method
that may carry `strictfp` carries it, the CST validator MUST report the
warning J02017 JRedundantStrictfp at the method's name or at the keyword
that introduces the type declaration, in javac's lint category
`strictfp`, whenever the target release is 17 or later (where the
category is on by default because every floating-point expression is
evaluated strictly per JLS 15.4) or whenever the compilation's javac
arguments explicitly turn the `strictfp` lint category on (such as
`-Xlint:strictfp` or `-Xlint:all`) or `[lint.rules]` names J02017
JRedundantStrictfp (at any target release below 17 as well). javac 25
reports `compiler.warn.strictfp` at every release once the category is
enabled because `Check.warnOnExplicitStrictfp` does not check the target
release and only `Lint`'s defaults depend on it.

## REQ-4218

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_003.java]

When the target release is 10 or later and a local-variable declaration
whose type is `var` introduces more than one declarator with no array
brackets following its first declarator's name, the syntax analysis MUST
report J02001 VarWithMultipleDeclarators once, at the `var` type,
because from release 10 javac 25 rejects that declaration with
`compiler.err.restricted.type.not.allowed.compound` at `var`. When array
brackets follow the first declarator's name, the array-notation
diagnostic (`compiler.err.restricted.type.not.allowed.array`) applies
instead, and below release 10 `var` is an ordinary type name so
`var a = x, b = y;` with a type `var` in scope MUST NOT report J02001.

## REQ-4219

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_var_after_typed.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithoutInitializer.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithoutInitializer_002.java]

When the target release is 10 or later and a local-variable declaration
whose type is `var` has one declarator with no `=` initializer and no
array brackets after its name, the syntax analysis MUST report J02002
VarWithoutInitializer, because from release 10 javac 25 reports
`compiler.err.cant.infer.local.var.type` during attribution. A `var`
declaration with multiple declarators (such as `var j, k;`) or array
brackets MUST report only the compound-declaration or array-notation
error instead of J02002, and below release 10 `var x;` refers to a type
named `var` and MUST NOT report J02002.

## REQ-4220

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers/VarWithArrayNotation_lambda_parameter.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_002.java]

When the target release is 10 or later and `var` is combined with array
brackets, either as `var[]` or as `var name[]` in a declaration's first
declarator, the syntax analysis MUST report J02003 VarWithArrayNotation
regardless of what declarators follow, because from release 10 javac 25
rejects both forms with `compiler.err.restricted.type.not.allowed.array`
and reports it in place of the compound-declaration error for
declarations such as `var h[] = {1}, i = 2;`. Below release 10, both
forms denote arrays of a type named `var` and MUST NOT report J02003.

## REQ-4222

- class: functional
- status: approved
- revised: 2026-11-30
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_002.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_003.java]

When a lambda's parameter list starts with a typed parameter and a later
parameter is declared `var`, the analysis MUST report J02002
VarWithoutInitializer at the `var` parameter's name, beside J01066,
because javac 25 then has no target to infer that parameter's type from.
