---
artifact: requirements
topic: java-diagnostics-context-receivers
revised: 2026-12-20
---

# Java Diagnostics Context Receivers requirements

## REQ-4450

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/context.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/context_enclosing.rs,
  tests/diagnostics/java/07-context-and-receivers/NonStaticReferenceFromStaticContext.java,
  tests/diagnostics/java/07-context-and-receivers/NonStaticReferenceFromStaticContext_002.java,
  tests/diagnostics/java/07-context-and-receivers/NonStaticReferenceFromStaticContext_static_initializers.java,
  tests/diagnostics/java/07-context-and-receivers/NonStaticReferenceFromStaticContext_this_and_super.java,
  tests/diagnostics/java/07-context-and-receivers/NonStaticReferenceFromStaticContext_this_and_super_negative.java,
  tests/diagnostics/java/07-context-and-receivers/EnclosingInstanceRequired_body_local_and_static_classes.java,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs]

When a Java instance member, `this`, or `super` requires a receiver
across a static boundary, inference MUST report J07001
NonStaticReferenceFromStaticContext and retain the resolved type. An
instance body of a local or anonymous class MUST retain its own receiver
even when the class is created in static code.

## REQ-4451

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/context.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/context_enclosing.rs,
  tests/diagnostics/java/07-context-and-receivers/EnclosingInstanceRequired.java,
  tests/diagnostics/java/07-context-and-receivers/EnclosingInstanceRequired_body_local_and_static_classes.java,
  tests/diagnostics/java/07-context-and-receivers/EnclosingInstanceRequired_003.java]

Semantic analysis MUST report J07002 EnclosingInstanceRequired whenever
an inner-class member access, an unqualified creation `new Inner()` of
an inner class of `O`, or a default or declared constructor of a class
whose superclass is an inner class of `O` calling the superclass
constructor without a qualifying instance occurs where no lexically
enclosing class is `O` or a subclass of `O`, reporting at the `class`
keyword, the constructor's `super` call or body, or the creation's `new`
keyword. For an unqualified creation, an enclosing class across a static
boundary also supplies no enclosing instance. A static type attribution
error on the written class name takes precedence over this diagnostic.

This matches javac 25's `compiler.err.encl.class.required` checks for
missing enclosing instances (JLS 8.8.7.1, 15.9.2).

## REQ-4452

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/07-context-and-receivers/NotAnEnclosingClass.java,
  tests/diagnostics/java/07-context-and-receivers/NotAnEnclosingClass_002.java,
  tests/diagnostics/java/07-context-and-receivers/NotAnEnclosingClass_003.java,
  tests/diagnostics/java/07-context-and-receivers/NotAnEnclosingClass_super_qualifier.java]

Vlie MUST report J07003 NotAnEnclosingClass when `Outer.this` or a
class-qualified `Outer.super` names a class outside the lexical
enclosing-class chain. An interface-qualified `I.super` MUST report
J07003 unless `I` is a direct superinterface of the innermost type and
the use has an instance receiver.

## REQ-4453

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/07-context-and-receivers/QualifiedNewOfStaticClass.java]

When a qualified `outer.new S()` targets a nested class declared
`static`, the semantic analysis MUST report J07004
QualifiedNewOfStaticClass, once for the creation, with or without a
class body, where javac 25 reports
`compiler.err.qualified.new.of.static.class` and, for a class body,
`compiler.err.illegal.qual.not.icls` on the same line; a member
interface's anonymous class is J07008's.

## REQ-4454

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/07-context-and-receivers/AbstractMemberAccessedDirectly_lombok-delegation.java,
  tests/diagnostics/java/07-context-and-receivers/AbstractMemberAccessedDirectly_kotlin-delegation.java,
  tests/diagnostics/java/07-context-and-receivers/AbstractMemberAccessedDirectly_binary-abstract-member.java,
  tests/diagnostics/java/07-context-and-receivers/AbstractMemberAccessedDirectly.java]

When `super.m()` or another direct access resolves to a member declared
`abstract`, the inference MUST report J07005
AbstractMemberAccessedDirectly.

## REQ-4455

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/diagnostics/java/07-context-and-receivers/RedundantSuperInterfaceQualifier.java,
  tests/diagnostics/java/07-context-and-receivers/RedundantSuperInterfaceQualifier_direct_supertype_negative.java,
  tests/diagnostics/java/07-context-and-receivers/RedundantSuperInterfaceQualifier_superclass_implements.java]

An `I.super` member access whose direct superinterface `I` another
direct supertype of the class already extends or implements MUST report
J07006 RedundantSuperInterfaceQualifier, because JLS 15.12.3 rejects it,
and javac 25 reports `compiler.err.illegal.default.super.call`.

## REQ-4457

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]

When a field access or method call reaches a static member through an
expression that denotes a value rather than through its type, type
inference MUST report the warning J07007 StaticAccessThroughInstance at
the member's name, in javac's lint category `static`, off by default,
because javac 25 reports `compiler.warn.static.not.qualified.by.type`
there under `-Xlint:static` (JLS 15.11.1, 15.12.4.1).

## REQ-5434

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java class instance creation with a class body is qualified by an
expression, `o.new I() {}`, and names a member interface, the semantic
analysis MUST report J07008 AnonymousInterfaceQualifiedNew at the
qualifier, because an interface is never inner (JLS 15.9.1) and javac 25
reports `compiler.err.anon.class.impl.intf.no.qual.for.new` for it.

## REQ-5435

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/context.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/context_enclosing.rs]

When a Java assignment, compound assignment, increment or decrement
writes `this`, plain, qualified or in parentheses, the semantic analysis
MUST report J07009 AssignmentToThis at `this`, because `this` is a value
and not a variable (JLS 15.8.3, 15.26) and javac 25 reports
`compiler.err.cant.assign.val.to.this` for it.

## REQ-5436

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/context.rs]

When a constructor of a Java top-level class declares a receiver
parameter, the semantic analysis MUST report J07010
ConstructorReceiverInTopLevelClass at its `this`, because only an inner
class's constructor has an enclosing instance to declare (JLS 8.4) and
javac 25 reports
`compiler.err.receiver.parameter.not.applicable.constructor.toplevel.class`
for it.

## REQ-5437

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/context.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/context_enclosing.rs,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_generic_identity.java,
  tests/diagnostics/java/07-context-and-receivers/IncorrectConstructorReceiver.java,
  tests/diagnostics/java/07-context-and-receivers/IncorrectConstructorReceiver_enclosing_class_negative.java,
  tests/diagnostics/java/07-context-and-receivers/IncorrectConstructorReceiver_same_simple_name_from_class_file.java,
  tests/diagnostics/java/07-context-and-receivers/IncorrectConstructorReceiver_unresolved_receiver_type.java]

When the receiver parameter of a constructor of a Java class nested in
another class has a resolved type other than the immediately enclosing
class `C` applied to its own type variables and enclosing instance type,
or a name other than `C.this`, the semantic analysis MUST report J07011
IncorrectConstructorReceiver at the type and at the name, each that is
wrong, because the parameter stands for the enclosing instance (JLS 8.4)
and javac 25 reports `compiler.err.incorrect.constructor.receiver.type`
and `compiler.err.incorrect.constructor.receiver.name` for them. An
unresolved receiver type MUST NOT report a type mismatch under J07011.
The receiver name is checked independently.

## REQ-5438

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/context.rs]

When a Java method's receiver parameter is named `Q.this` with a
qualifier `Q` that doesn't name the class declaring the method, the
semantic analysis MUST report J07012 IncorrectReceiverName at the name,
because a method's receiver is named for its own class (JLS 8.4) and
javac 25 reports `compiler.err.incorrect.receiver.name` for it.

## REQ-5439

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java formal parameter's name is a qualified name that doesn't end
in `this`, the parser MUST report J07013 WrongReceiverName at the
qualified part and parse the parameter on, because only a receiver
parameter has a qualified name (JLS 8.4) and javac 25 reports
`compiler.err.wrong.receiver` for it.

## REQ-5440

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/context.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/context_enclosing.rs,
  tests/diagnostics/java/07-context-and-receivers/LocalClassFromStaticContext_inherited_member_shadowing.java]

When an unqualified Java class instance creation names a local class
from a static method, a static initializer, a static field initializer
or a static class that lies between the creation and the block declaring
the local class, the semantic analysis MUST report J07014
LocalClassFromStaticContext at `new`, because a local class is inner and
the static context has no instance to enclose the new one (JLS 15.9.2)
and javac 25 reports `compiler.err.local.cant.be.inst.static` for it.

## REQ-5441

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a static Java class extends an inner class of `O` and calls its
superclass constructor with no qualifying instance, and a class
enclosing it is `O` or a subclass of `O` only across that static class,
the semantic analysis MUST report J07015 NoEnclosingInstanceInScope at
the `class` keyword, or at the constructor's call or body, because no
instance of `O` encloses the class (JLS 8.8.7.1) and javac 25 reports
`compiler.err.no.encl.instance.of.type.in.scope` for it.

## REQ-5442

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When javac's lint category `static` is on and a Java call reaches a
static method of an anonymous or local class through an expression, the
type inference MUST report the warning J07016
StaticMemberOfUnnamedClassThroughInstance at the method's name, because
such a class has no name to qualify the method with (JLS 15.12.4.1) and
javac 25 reports `compiler.warn.static.not.qualified.by.type2` for it.

## REQ-5443

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java call reaches a static method of an interface through an
expression rather than the interface's name, the type inference MUST
report J07017 StaticInterfaceMethodThroughInstance at the call's
argument list, because an interface's static method is invoked only
through its interface (JLS 15.12.3) and javac 25 reports
`compiler.err.illegal.static.intf.meth.call` for it.

## REQ-5444

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/construction_checks.rs,
  tests/diagnostics/java/07-context-and-receivers/NonDenotableEnclosingType.java,
  tests/diagnostics/java/07-context-and-receivers/NonDenotableEnclosingType_qualified_expressions.java]

When a Java qualified class instance creation with an anonymous class
body has a non-denotable instantiated enclosing type, the HIR analysis
MUST report J07018 NonDenotableEnclosingType at the qualifier. Capture
conversion (JLS 5.1.10) and the enclosing-supertype substitution
determine this type, because javac reports
`compiler.err.enclosing.class.type.non.denotable` for it.

## REQ-5445

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java call `K.super.m(...)` names a direct superinterface `K`
whose method `m`, declared in `D`, another direct supertype of the class
overrides in a subtype of `D`, the type inference MUST report J07019
OverriddenDefaultSuperCall at the call, because the call would skip that
override (JLS 15.12.3) and javac 25 reports
`compiler.err.illegal.default.super.call` with
`compiler.misc.overridden.default` for it.

## REQ-5741

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/07-context-and-receivers/NonStaticReferenceFromStaticContext.java,
  tests/diagnostics/java/07-context-and-receivers/NonStaticReferenceFromStaticContext_002.java]

A qualified Java class instance creation `q.new Inner(...)` MUST NOT
report J07001 for `Inner`, whatever static context encloses it, so
caffeine's `cache.new UpdateTask(node, 0, Access.QUIET)` in an inner
class of the static nested `BoundedPolicy` reports nothing, because JLS
15.9.1 names `Inner` as a member of the qualifier's compile-time type,
whose value is the enclosing instance, and javac 25's
`Attr.visitNewClass` rewrites the class name as `T.C` for the
qualifier's type `T` before it attributes it, so it never looks the
simple name up in scope.
