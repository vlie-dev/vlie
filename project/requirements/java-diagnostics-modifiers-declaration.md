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
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/params.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/VarargNotLastParameter_record_component.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarargNotLastParameter.java]

When a method or constructor parameter list has a non-vararg parameter
after a vararg (`...`) parameter, the syntax analysis MUST report J02004
VarargNotLastParameter on each later non-vararg parameter.

## REQ-4204

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/params.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/MultipleVarargParameters.java,
  tests/diagnostics/java/02-modifiers-and-declaration/MultipleVarargParameters_record_component.java,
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
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/method.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody.java,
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
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/method.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody_after_failed_parse.java,
  tests/diagnostics/java/02-modifiers-and-declaration/NativeMethodWithBody.java]

When a method declaration carries `native` and has a body block, the
syntax analysis MUST report J02007 NativeMethodWithBody.

## REQ-4207

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier.java,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier_002.java,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier_contextual_modifiers.java,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier_contextual_modifiers_negative.java,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier_default.java,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier_lambda_param.java,
  tests/diagnostics/java/02-modifiers-and-declaration/DuplicateModifier_lambda_param_negative.java]

When the same modifier keyword appears twice in one modifier list, the
syntax analysis MUST report J02008 DuplicateModifier on the repeated
token.

## REQ-4208

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modifier.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody_after_failed_parse.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractStrictfp_release_17.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractStrictfp_release_8.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ConflictingModifiers.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ConflictingModifiers_002.java]

When one modifier list holds two of `public`, `private`, and
`protected`, or `abstract` with `final`, `final` with `volatile`, or on
a method `abstract` with `static` or `private`, or `native` with
`strictfp`, the syntax analysis MUST report J02009 ConflictingModifiers
once for the first conflict.

## REQ-4209

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modifier.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractMethodWithBody_after_failed_parse.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ConflictingModifiers_interface_member_type_access.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ModifierNotAllowed_default_on_class_method.java,
  tests/diagnostics/java/02-modifiers/ModifierNotAllowed_static_class_in_inner_class_below_release_16.java]

When `transient` or `volatile` modifies a method, or `native`,
`synchronized`, or `abstract` modifies a field, the syntax analysis MUST
report J02010 ModifierNotAllowed on the offending token.

## REQ-4210

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/ModifierOnLocalVariable.java]

When a local-variable declaration carries a modifier keyword other than
`final`, the syntax analysis MUST report J02011 ModifierOnLocalVariable.

## REQ-4211

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractNative.java]

When a method is declared both `abstract` and `native`, the syntax
analysis MUST report J02012 AbstractNative.

## REQ-4212

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractSynchronized.java]

When a method is declared both `abstract` and `synchronized`, the syntax
analysis MUST report J02013 AbstractSynchronized.

## REQ-4214

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/CatchParameterWithIllegalModifier.java,
  tests/diagnostics/java/02-modifiers-and-declaration/CatchParameterWithIllegalModifier_003.java]

When a catch parameter carries a modifier keyword other than `final`,
the syntax analysis MUST report J02015
CatchParameterWithIllegalModifier.

## REQ-4215

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/IllegalMethodBody_concrete_interface_methods.java,
  tests/diagnostics/java/02-modifiers-and-declaration/IllegalMethodBody_explicit_abstract.java]

When a method outside an interface or annotation type, with neither
`abstract` nor `native`, has no body, when an interface method that is
`default`, `static`, or `private` has no body, or when an interface
method that is none of them has a body, Vlie MUST report J02016
IllegalMethodBody (matching javac's
`compiler.err.missing.meth.body.or.decl.abstract` for a missing body and
`compiler.err.intf.meth.cant.have.body` for an interface method's). The
type that directly holds the method decides which rule applies. An
`abstract` class method with a body MUST report only J02006 and MUST NOT
also report J02016.

## REQ-4217

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]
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
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/var.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_002.java]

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
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/var.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_var_with_explicit_var_last.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_missing_name_after_comma.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_without_initializer.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithoutInitializer.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithoutInitializer_after_failed_parse.java]

When the target release is 10 or later and a declarator of a
local-variable declaration whose type is `var` has no `=` initializer,
the syntax analysis MUST report J02002 VarWithoutInitializer at the
declarator's name, because from release 10 javac 25 reports
`compiler.err.cant.infer.local.var.type` during attribution. It MUST
report J02002 for each such declarator of a declaration with several,
such as both of `var j, k;`, beside the compound-declaration error, and
in a file with an earlier syntax error, because javac attributes the
declaration there too. If recovery has no name, the diagnostic uses the
next significant token or the recovered declarator's own range at EOF.
An empty recovered range is a missing-name point. A first declarator
with array brackets after its name MUST report only the array-notation
error, and below release 10 `var x;` refers to a type named `var` and
MUST NOT report J02002.

## REQ-4220

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/var.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_for_each_brackets.java,
  tests/diagnostics/java/02-modifiers/VarWithArrayNotation_lambda_parameter.java]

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
  [tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_explicit_then_implicit.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_implicit_then_explicit.java]

When a lambda's parameter list starts with a typed parameter and a later
parameter is declared `var`, the analysis MUST report J02002
VarWithoutInitializer at the `var` parameter's name, beside J01066,
because javac 25 then has no target to infer that parameter's type from.
