---
artifact: requirements
topic: java-diagnostics-unused-redundant-warnings
revised: 2026-12-19
---

# Java Diagnostics Unused Redundant Warnings requirements

## REQ-5290

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs]
- elaborates: [REQ-9720]

When an `if` statement with no `else` controls only the empty statement
`;`, the CST validator MUST report the warning J29001 EmptyIfBody at the
semicolon, in javac's lint category `empty`, off by default, because
javac 25 reports `compiler.warn.empty.if` there under `-Xlint:empty`
(JLS 14.9).

## REQ-5291

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/11-call-application/PolymorphicSignatureInvocation.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_signature_polymorphic_return.java]

When a cast's operand already has the type the cast names, and the
operand is a value other than a lambda, method reference, or
signature-polymorphic invocation, type inference MUST report the warning
J29002 RedundantCast at the cast, tagged Unnecessary, in javac's lint
category `cast`, off by default, because javac 25 reports
`compiler.warn.redundant.cast` there under `-Xlint:cast` (JLS 15.16).

## REQ-5486

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java class instance creation without a class body gives explicit
type arguments, none of them a wildcard, and its type is its assignment
context's target type itself, Vlie MUST report the warning J29003
RedundantDiamondArguments at the creation, in javac's option category
`-XDfind=diamond`, off by default, because a diamond infers the same
arguments from the target (Java Language Specification 15.9.1) and javac
25 reports `compiler.warn.diamond.redundant.args` there under
`-XDfind=diamond`.

## REQ-5487

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java local variable declaration declares one variable, with no
brackets after its name, a type other than `var` and an initializer that
is a literal other than `null`, a name, a field access, a binary
operation, a cast or a creation with explicit type arguments, whose type
is the declared type, Vlie MUST report the warning J29004
RedundantLocalType at the variable's name, in javac's option category
`-XDfind=local`, off by default, because `var` would declare the same
type (Java Language Specification 14.4.1) and javac 25 reports
`compiler.warn.local.redundant.type` there under `-XDfind=local`.

## REQ-5488

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/redundant.rs,
  tests/diagnostics/java/29-unused-and-redundant-code-warnings/AnonymousClassCouldBeLambda_generic_sam_and_self_calls_negative.java,
  tests/diagnostics/java/29-unused-and-redundant-code-warnings/AnonymousClassCouldBeLambda_local_interface.java,
  tests/diagnostics/java/29-unused-and-redundant-code-warnings/AnonymousClassCouldBeLambda_qualified_super_and_shadowing.java]

When a Java anonymous class of a functional interface whose selected
functional descriptor is non-generic, created without constructor type
arguments, explicit constructor arguments, or enclosing-instance
qualifiers, has a body that declares one non-generic concrete method
implementing that descriptor and nothing else, without referencing the
anonymous instance through `this`, `super`, direct-superinterface
`I.super`, or an unqualified member call or field access (including
inside nested lexical scopes) that resolves to the anonymous class or
its inherited interface or `Object` members (excluding enclosing-class
`Outer.this`/`Outer.super`, nested-class `Sub.super`/`I.super`, shadowed
local variables, and nested-class `private` methods), Vlie MUST report
the warning J29005 AnonymousClassCouldBeLambda at the class body, in
javac's option category `-XDfind=lambda`, off by default, because a
lambda can express it (Java Language Specification 9.9, 15.27) and javac
25 reports `compiler.warn.potential.lambda.found` there under
`-XDfind=lambda`.

## REQ-5797

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/29-unused-and-redundant-code-warnings/RedundantCast.java,
  tests/diagnostics/java/29-unused-and-redundant-code-warnings/RedundantCast_captured_operand_negative.java,
  tests/diagnostics/java/29-unused-and-redundant-code-warnings/RedundantCast_erased_unchecked_invocation_negative.java]

A Java cast of an unchecked invocation's result MUST be judged against
the invocation's erased type, so `(T) Enum.valueOf(enumType, s)` with
`enumType` a `Class<T>` and `T extends Enum` raw reports no J29002,
because javac 25 erases the result of an invocation that applies only
unchecked (`Attr.checkMethod`, JLS 15.12.2.6), including a generic
method invocation whose inferred type argument meets its type
parameter's declared bound only by an unchecked conversion, and
`Check.checkRedundantCast` finds the cast from `Enum` to `T` not
redundant.

## REQ-6756

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java invocation gives a generic method of fixed arity explicit
type arguments, each of the method's type parameters is the whole type
of one or more of its parameters, each given an argument that is no poly
expression and whose type is exactly that type parameter's explicit
argument, and no other parameter names a type parameter of the method,
Vlie MUST report the warning J29006 RedundantMethodTypeArguments at the
invocation, in javac's option category `-XDfind=method`, off by default,
because inference infers the same arguments from the call's arguments
(Java Language Specification 18.5.1) and javac 25 reports
`compiler.warn.method.redundant.typeargs` there under `-XDfind=method`.
