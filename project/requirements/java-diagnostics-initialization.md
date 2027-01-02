---
artifact: requirements
topic: java-diagnostics-initialization
revised: 2026-12-29
---

# Java Diagnostics Initialization requirements

## REQ-5150

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/construction_checks.rs,
  tests/diagnostics/java/24-initialization-and-construction/Construction24_ok.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_002.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_duplicate_inner_field.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_initializer_annotations.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_initializer_contexts.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_initializer_scope_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_local_enum.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_nested_annotations_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_static_initializers.java]

When a field initializer or initializer block reads by simple name a
field declared later in the same class and the same static or instance
initialization context, or a field initializer reads its own field,
semantic analysis MUST report J24001 IllegalFieldReference. Simple
assignment targets are exempt. Annotations on nested class declarations
belong to the nested class's context.

## REQ-5151

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/construction.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/construction_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/diagnostics/java/24-initialization-and-construction/Construction24_ok.java,
  tests/diagnostics/java/24-initialization-and-construction/ReferenceBeforeConstructorCalled.java,
  tests/diagnostics/java/24-initialization-and-construction/ReferenceBeforeConstructorCalled_qualified_invocation.java,
  tests/diagnostics/java/24-initialization-and-construction/ReferenceBeforeConstructorCalled_record_delegation.java,
  tests/diagnostics/java/24-initialization-and-construction/ReferenceBeforeConstructorCalled_superinterface_and_inner_refs.java]

When `this` or an instance member is read in a constructor's early
construction context, including its prologue, qualifying expression and
actual arguments of an explicit `super()` or `this()` invocation, the
semantic analysis MUST report J24002 ReferenceBeforeConstructorCalled.
This includes a non-canonical record constructor delegating with
`this(...)`.

## REQ-5152

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/24-initialization-and-construction/AssignInitializedFieldBeforeConstructor.java,
  tests/diagnostics/java/24-initialization-and-construction/AssignInitializedFieldBeforeConstructor_002.java,
  tests/diagnostics/java/24-initialization-and-construction/AssignInitializedFieldBeforeConstructor_003.java,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/construction_checks.rs,
  tests/diagnostics/java/24-initialization-and-construction/AssignInitializedFieldBeforeConstructor_shadowed_negative.java]

When a field that carries an initializer is assigned in a constructor
prologue, before the explicit `super()` or `this()` invocation, the
semantic analysis MUST report J24003
AssignInitializedFieldBeforeConstructor.

## REQ-5153

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/construction_checks.rs,
  tests/diagnostics/java/24-initialization-and-construction/Construction24_ok.java,
  tests/diagnostics/java/24-initialization-and-construction/RecursiveConstructorInvocation.java,
  tests/diagnostics/java/24-initialization-and-construction/RecursiveConstructorInvocation_002.java,
  tests/diagnostics/java/24-initialization-and-construction/RecursiveConstructorInvocation_same_arity_overloads.java]

When a class's `this(...)` constructor-delegation graph, with edges to
the selected constructor overloads, contains a cycle, HIR analysis MUST
report J24004 RecursiveConstructorInvocation once.

## REQ-5154

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/construction.rs,
  tests/diagnostics/java/24-initialization-and-construction/Construction24_ok.java,
  tests/diagnostics/java/24-initialization-and-construction/SuperCallInEnumConstructor.java]

When an enum constructor contains an explicit `super(...)` invocation,
the semantic analysis MUST report J24005 SuperCallInEnumConstructor.

## REQ-5155

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/construction.rs,
  tests/diagnostics/java/24-initialization-and-construction/ConstructorCallOutsideConstructor.java,
  tests/diagnostics/java/24-initialization-and-construction/ConstructorCallOutsideConstructor_type_argument_method_negative.java]

An explicit `this(...)` or `super(...)` constructor invocation outside a
constructor body MUST report J24007 ConstructorCallOutsideConstructor,
because JLS 8.8.7.1 allows one only as a statement of a constructor
body, and javac 25 rejects it with
`compiler.err.call.must.only.appear.in.ctor`.

## REQ-5156

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/construction.rs,
  tests/diagnostics/java/24-initialization-and-construction/ConstructorCallNotAllowedHere.java,
  tests/diagnostics/java/24-initialization-and-construction/ConstructorCallNotAllowedHere_top_level_statement_negative.java]

An explicit constructor invocation inside a constructor that is nested
in another statement, such as an `if` or a block, MUST report J24008
ConstructorCallNotAllowedHere, because JLS 8.8.7 admits it only as a
top-level statement of the constructor body, and javac 25 rejects it
with `compiler.err.ctor.calls.not.allowed.here`.

## REQ-5157

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/construction.rs,
  tests/diagnostics/java/24-initialization-and-construction/RedundantConstructorInvocation.java,
  tests/diagnostics/java/24-initialization-and-construction/RedundantConstructorInvocation_single_invocation_negative.java]

A constructor body with a second explicit constructor invocation after
its first MUST report J24009 RedundantConstructorInvocation at the
second, because a constructor body holds at most one (JLS 8.8.7), and
javac 25 rejects the second with
`compiler.err.redundant.superclass.init`.

## REQ-5158

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]

When a class declares no constructor, sits in a package its named module
exports without a `to` clause, and it and each class enclosing it are
`public`, `protected` or interface members, the semantic analysis MUST
report the warning J24010 MissingExplicitConstructor at its `class`
keyword, in javac's lint category `missing-explicit-ctor`, off by
default, because javac 25 reports `compiler.warn.missing-explicit-ctor`
there under `-Xlint:missing-explicit-ctor` (JLS 8.8.9).

## REQ-5159

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/this_escape.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/this_escape_init.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/this_escape_invoke.rs,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_array.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_class_creation.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_class_qualified_super.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_enhanced_for.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_field_initializer.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_initializer_block.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_invoked_lambda.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_long_loop_propagation.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_overloaded_dispatch.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_qualified_new.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_qualified_super_constructor.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_returned_this.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_super_call.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_switch_and_throw.java]

When a public or protected constructor, or the implicit default
constructor, of a class that is not final, sealed, an enum or a record,
and that is public together with every class enclosing it (an interface
member counting as public) in a package of the unnamed module or one its
module exports, qualified or not, can pass the object under construction
out of its top-level class, the semantic analysis MUST report the
warning J24011 PossibleThisEscape, so each unit reports at most once:
the constructor's body, and each field initializer and instance
initializer block it runs. A constructor runs them when it doesn't
invoke `this(...)`, as its first statement or after a prologue of
statements, or when its chain of `this(...)` invocations passes only
through private and package-private constructors, because a chain into a
public or protected constructor leaves them to that constructor. Within
a unit the warning goes at the leak whose innermost point comes first in
the source, so a related location follows for each followed call down to
that point, and the warning is never repeated for an identical chain. A
leak is any of the following, reached through the unit and through the
private, static and final methods, the methods whose declaring class is
not itself subclassable from outside, the non-public constructors
reached by `this(...)`, the member, local and anonymous class creations
and the invoked lambdas of that top-level class:

- an instance method invoked on the object, or on a local, cast,
  conditional or followed return holding it, that is declared outside
  the top-level class (except a final method of `java.lang.Object`), or
  that is not private, static or final and is declared in a type that is
  itself subclassable from outside;
- the object, such a holder, an array holding it, or a lambda or method
  reference whose invocation would leak, passed to a method or
  constructor that is declared outside the top-level class or that is
  overridable in that sense.

A local holds the object at a use when an assignment or initializer
giving it the object, or a holder of it, comes before that use in the
order the body is evaluated, or comes after it in a loop enclosing both,
which runs again; a basic `for` statement runs again with its init, so
an assignment in its body comes before a use in its init. That order
takes the branches of an `if` or a conditional, the cases of a `switch`
and the clauses of a `try` one after another in source order, so an
assignment in the `then` branch comes before a use in the `else` branch
and not the other way round. A later assignment of another value doesn't
stop it holding the object.

The warning sits at the `(` of the invocation, the `new` of the creation
or the passed argument. A constructor or field that
`@SuppressWarnings("this-escape")` covers reports nothing, and neither
does an initializer that only covered constructors run. It belongs to
javac's lint category `this-escape`, off by default, because javac 25
reports `compiler.warn.possible.this.escape`, followed by
`compiler.warn.possible.this.escape.location` for each followed call,
there under `-Xlint:this-escape`.

## REQ-5456

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/diagnostics/java/24-initialization-and-construction/QualifiedForwardReference.java,
  tests/diagnostics/java/24-initialization-and-construction/QualifiedForwardReference_compiler_argument.java,
  tests/diagnostics/java/24-initialization-and-construction/QualifiedForwardReference_declared_before_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/QualifiedForwardReference_no_compiler_argument_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/QualifiedForwardReference_resolved_receivers.java]

When javac's hidden option `-XDuseBeforeDeclarationWarning` is on and an
initializer of a Java class `C` reads a field of `C` of its own kind,
static or instance, through a qualified selection, before that field's
declaration or in its own initializer, and not as the target of a simple
assignment, HIR analysis MUST report the warning J24012
QualifiedForwardReference at the field's name when the read comes before
the field's declaration, and J24015 QualifiedSelfReference when it is in
the field's own initializer, because the read sees the field's default
value (JLS 8.3.3) and javac 25 reports `compiler.warn.forward.ref` and
`compiler.warn.self.ref` for them. Local and anonymous classes have
their own initializer order. An illegal enum forward reference reports
J24001 instead.

## REQ-5457

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/diagnostics/java/24-initialization-and-construction/IllegalEnumStaticReference.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalEnumStaticReference_allowed_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalEnumStaticReference_constant_expression.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalEnumStaticReference_ctorParamShadowsStatic_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalEnumStaticReference_local_enum.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalEnumStaticReference_resolved_receivers.java]

When a Java enum's constructor, instance initializer or instance field
initializer, or an instance initializer of an enum constant's class
body, references a static field of the enum that isn't a constant
variable, an enum constant included, by its simple name or a qualified
selection, HIR analysis MUST report J24013 IllegalEnumStaticReference at
the reference, because the field has no value yet while the constants
are created (JLS 8.9.2) and javac 25 reports
`compiler.err.illegal.enum.static.ref` for it.

## REQ-5626

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/construction.rs,
  tests/diagnostics/java/24-initialization-and-construction/SuperCallInObject.java,
  tests/diagnostics/java/24-initialization-and-construction/SuperCallInObject_class_named_object_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/SuperCallInObject_object_outside_java_base.java]

When a constructor of the top-level class `java.lang.Object` declared in
source calls `super(...)`, and that class is the platform's own
`Object`, because its file belongs to module `java.base`, patched into
it or as its source, or because the compilation's language level is
below 9, the semantic analysis MUST report J24014 SuperCallInObject at
the `super` keyword. javac 25's `Attr.visitApply` reports
`compiler.err.no.superclass` there when the enclosing class is
`syms.objectType`; a `java.lang.Object` in the unnamed module of a later
release is another class, which javac rejects with
`package.in.other.module` alone.

## REQ-6832

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/construction.rs,
  tests/diagnostics/java/24-initialization-and-construction/ReturnBeforeConstructorInvocation.java,
  tests/diagnostics/java/24-initialization-and-construction/ReturnBeforeConstructorInvocation_negative.java]

A `return` statement in a constructor's prologue, before its explicit
`super(...)` or `this(...)` invocation, MUST fire J24006
ReturnBeforeConstructorInvocation at the `return`, because javac 25's
`Check.checkSuperInitCalls` reports
`compiler.err.return.before.superclass.initialized` at the first such
return (JLS 8.8.7).

## REQ-6849

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/24-initialization-and-construction/Construction24_ok.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_002.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_enum_constant_arguments.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_enum_constant_arguments_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/IllegalFieldReference_local_enum.java]

When an enum constant's arguments read a static field of its own enum
that the constant doesn't follow, a later constant, a static field or
the constant itself, by its simple name, or by a qualified name when the
field isn't a constant variable, the semantic analysis MUST report
J24001 IllegalFieldReference at the read, because javac 25's
`Attr.checkInit` reports `compiler.err.illegal.forward.ref` or
`compiler.err.illegal.self.ref` there, the qualified form only for a
field `isStaticEnumField` accepts (JLS 8.3.3, 8.9.2).

## REQ-6871

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/24-initialization-and-construction/Construction24_ok.java,
  tests/diagnostics/java/24-initialization-and-construction/ReferenceBeforeConstructorCalled.java]

J24002 MUST judge an unqualified call before the explicit constructor
invocation completes by the method overload resolution selects for it,
so a static overload beside an instance method of the same name, as
error-prone's `this(canonicalName(checker.getSimpleName(), pattern),..)`
calls in `BugCheckerInfo`, is no use of the instance, because JLS
8.8.7.1 forbids only a reference to the instance under construction,
which a static method makes none of.
