---
artifact: requirements
topic: java-diagnostics-serialization
revised: 2026-12-31
---

# Java Diagnostics Serialization requirements

## REQ-5310

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial_hooks.rs]

When a class that is neither an enum, a record, an interface nor
anonymous is a subtype of `java.io.Serializable` and its body declares
no field named `serialVersionUID`, the semantic analysis MUST report the
warning J31001 MissingSerialVersionUid at its `class` keyword, in
javac's lint category `serial`, off by default, because javac 25 reports
`compiler.warn.missing.SVUID` there under `-Xlint:serial`.

## REQ-5311

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial_hooks.rs,
  tests/diagnostics/java/31-serialization-rules/SerialFields_local_and_type_bounds.java,
  tests/diagnostics/java/31-serialization-rules/SerialSignature_trailing_dimensions.java]

When a serializable class declares a `serialVersionUID` field that is
not `static final`, not a constant variable, being not `final` or
initialized by no constant expression, or not of type `long`, the
semantic analysis MUST report the warning J31002 InvalidSerialVersionUid
at the field's name once for each of those defects, in javac's lint
category `serial`, off by default, because javac 25 reports
`compiler.warn.improper.SVUID`, `compiler.warn.constant.SVUID` and
`compiler.warn.long.SVUID` there under `-Xlint:serial`.

## REQ-5312

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs]

When a serializable class that is neither a record nor `Externalizable`
declares a method named `writeObject`, `readObject` or
`readObjectNoData` without `private`, the semantic analysis MUST report
the warning J31003 SerialMethodNotPrivate at the method's name, in
javac's lint category `serial`, off by default, because javac 25 reports
`compiler.warn.serial.method.not.private` there under `-Xlint:serial`.

## REQ-5313

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs]

When a serializable class that isn't an enum declares a `static` method
named `writeObject`, `readObject`, `readObjectNoData`, `writeReplace` or
`readResolve`, or an `abstract` method named `writeReplace` or
`readResolve`, the semantic analysis MUST report the warning J31004
SerialMethodNotInstance at the method's name, in javac's lint category
`serial`, off by default, because javac 25 reports
`compiler.warn.serial.method.static` or
`compiler.warn.serial.concrete.instance.method` there under
`-Xlint:serial`.

## REQ-5314

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/diagnostics/java/31-serialization-rules/SerialSignature_receiver_and_type_variables.java,
  tests/diagnostics/java/31-serialization-rules/SerialSignature_trailing_dimensions.java]

When a serializable class that isn't an enum declares a method named
`writeObject`, `readObject` or `readObjectNoData` whose return type
isn't `void`, or one named `writeReplace` or `readResolve` whose return
type resolves to a type other than `java.lang.Object`, the semantic
analysis MUST report the warning J31005 SerialMethodReturnType at the
method's name, in javac's lint category `serial`, off by default,
because javac 25 reports
`compiler.warn.serial.method.unexpected.return.type` there under
`-Xlint:serial`.

## REQ-5315

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial_hooks.rs,
  tests/diagnostics/java/31-serialization-rules/SerialSignature_receiver_and_type_variables.java,
  tests/diagnostics/java/31-serialization-rules/SerialSignature_trailing_dimensions.java]

When a serializable class that isn't an enum declares a method named
`writeObject` or `readObject` without exactly one value parameter of
type `java.io.ObjectOutputStream` or `java.io.ObjectInputStream`
respectively, the semantic analysis MUST report the warning J31006
SerialMethodParameters at the method's name, and when it declares a
method named `readObjectNoData`, `writeReplace` or `readResolve` with a
value parameter, at the first value parameter's name, in javac's lint
category `serial`, off by default. An explicit receiver is excluded from
the value parameters, because javac 25 reports
`compiler.warn.serial.method.one.arg`,
`compiler.warn.serial.method.parameter.type` or
`compiler.warn.serial.method.no.args` there under `-Xlint:serial`.

## REQ-5316

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/diagnostics/java/31-serialization-rules/SerialSignature_trailing_dimensions.java]

When a serializable class that is neither an enum, a record nor
`Externalizable` declares a `serialPersistentFields` field that lacks
one of `private`, `static` and `final`, or whose type isn't an array of
`java.io.ObjectStreamField`, the semantic analysis MUST report the
warning J31007 IneffectiveSerialPersistentFields at the field's name for
each of those two defects, and when the field's initializer is `null`,
at the `null`, in javac's lint category `serial`, off by default,
because javac 25 reports `compiler.warn.improper.SPF`,
`compiler.warn.OSF.array.SPF` and `compiler.warn.SPF.null.init` there
under `-Xlint:serial`.

## REQ-5317

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial_hooks.rs]

When an enum declares a field named `serialVersionUID` or
`serialPersistentFields`, or a method named `writeObject`, `readObject`,
`readObjectNoData`, `writeReplace` or `readResolve`, or a serializable
record or `Externalizable` class declares a field named
`serialPersistentFields` or a method named `writeObject`, `readObject`
or `readObjectNoData`, or an `Externalizable` enum or record declares
`writeExternal` or `readExternal`, or a serializable interface declares
`serialPersistentFields`, the semantic analysis MUST report the warning
J31008 IneffectiveSerialMemberInEnum, J31017
IneffectiveSerialMemberInRecord, J31018
IneffectiveSerialMemberInExternalizable or J31019
IneffectiveSerialMemberInInterface at the member's name, in javac's lint
category `serial`, off by default, because javac 25 reports a
`compiler.warn.ineffectual.serial.field` or
`compiler.warn.ineffectual.serial.method` warning for that kind of class
there under `-Xlint:serial`.

## REQ-5318

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial_hooks.rs,
  tests/diagnostics/java/31-serialization-rules/SerialFields_local_and_type_bounds.java]

When a serializable class that is neither an enum nor a record and
declares no field named `serialPersistentFields` declares an instance
field that isn't `transient` and whose type or array element type is not
a subtype of `java.io.Serializable`, the semantic analysis MUST report
the warning J31009 NonSerializableInstanceField at each name the field
declaration declares, in javac's lint category `serial`, off by default,
because javac 25 reports
`compiler.warn.non.serializable.instance.field`, or
`compiler.warn.non.serializable.instance.field.array` for an array,
there under `-Xlint:serial`. A type variable is serializable if any of
its upper bounds is serializable, with `Object` as the upper bound of an
unbounded type variable.

## REQ-5492

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial_hooks.rs,
  tests/diagnostics/java/31-serialization-rules/SerialSignature_receiver_and_type_variables.java]

When javac's `serial` lint category is on and a serialization method of
a serializable class declares a checked exception that is no subtype of
what serialization expects of it, `IOException` for `writeObject`,
`IOException` or `ClassNotFoundException` for `readObject`, and
`ObjectStreamException` for `readObjectNoData`, `writeReplace` and
`readResolve`, the semantic analysis MUST report the warning J31010
SerialMethodUnexpectedException once at the method's name, because javac
25 reports `compiler.warn.serial.method.unexpected.exception` there.

## REQ-5493

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs]

When javac's `serial` lint category is on and a serializable interface
declares `writeObject`, `readObject` or `readObjectNoData` without
`private`, the semantic analysis MUST report the warning J31011
NonPrivateSerialMethodInInterface at the method's name, because javac 25
reports `compiler.warn.non.private.method.weaker.access` there.

## REQ-5494

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs]

When javac's `serial` lint category is on and a serializable interface
declares `writeReplace` or `readResolve` as a default method, the
semantic analysis MUST report the warning J31012
IneffectiveSerialDefaultMethod at the method's name, because javac 25
reports `compiler.warn.default.ineffective` there.

## REQ-5496

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/diagnostics/java/31-serialization-rules/ExternalizableWithoutPublicNoArgConstructor_receiver.java]

When javac's `serial` lint category is on and an `Externalizable` class
declares constructors of which none is public and takes no parameter,
the semantic analysis MUST report the warning J31014
ExternalizableWithoutPublicNoArgConstructor at the class's name, because
javac 25 reports
`compiler.warn.externalizable.missing.public.no.arg.ctor` there.

## REQ-5690

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/serial_superclass_chain.rs,
  tests/diagnostics/java/31-serialization-rules/SerializableWithInaccessibleSuperConstructor_local_chain.java]

When javac's `serial` lint category is on and the first superclass of a
serializable ordinary class that is not serializable, other than
`Object`, declares a private constructor that takes no parameter, or is
a source inner member class with a constructor that takes no parameter,
its default one included, the semantic analysis MUST report the warning
J31013 SerializableWithInaccessibleSuperConstructor at the class's name,
a superclass with no such constructor or with a package-private one in
another package reporting nothing, because javac 25's
`Check.checkCtorAccess` warns
`compiler.warn.serializable.missing.access.no.arg.ctor` for exactly
those constructors, approximating access by them alone.

## REQ-6811

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/31-serialization-rules/AccessToMemberFromSerializableLambda.java,
  tests/diagnostics/java/31-serialization-rules/AccessToMemberFromSerializableLambda_class_in_lambda.java,
  tests/diagnostics/java/31-serialization-rules/AccessToMemberFromSerializableLambda_intersection_cast.java]

When a lambda or method reference whose target type is serializable —
including one that is the operand of a cast whose type, or any component
of whose intersection type, is a subtype of `java.io.Serializable` — or
a lambda, local class or anonymous class declared inside a serializable
lambda uses a field or method whose owner isn't serializable, which
isn't public or is enclosed by a class that isn't, and whose owner's
package starts with `java.`, `javax.` or `sun.` or contains
`.internal.`, the analysis MUST report J31015
AccessToMemberFromSerializableLambda at the use, in the `serial` lint
category, because javac 25's `Attr.visitLambda` reads
`Resolve.isSerializable` on the lambda's target type (cast context
included), a class declared in the lambda copies its environment
including `isSerializableLambda`, and
`Check.checkAccessFromSerializableElement` warns
`compiler.warn.access.to.member.from.serializable.lambda` there.

## REQ-6812

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/31-serialization-rules/AccessToMemberFromSerializableElement.java,
  tests/diagnostics/java/31-serialization-rules/AccessToMemberFromSerializableElement_nested_in_anonymous_class.java,
  tests/diagnostics/java/31-serialization-rules/AccessToMemberFromSerializableElement_no_option_negative.java]

When a compilation passes `-XDwarnOnAccessToMembers` and the body of a
serializable class of any kind, or any lambda, local class or anonymous
class declared at any depth in a serializable class's body (excluding a
member class of a serializable class that isn't serializable itself),
uses a field or method whose owner isn't serializable and which isn't
public or is enclosed by a class that isn't, the analysis MUST report
J31016 AccessToMemberFromSerializableElement at the use, because javac
25's `Attr.attribClass` sets `isSerializable` on the environment of a
serializable class, a local or anonymous class's environment copies the
one it is declared in while a member class's environment comes from
`Enter` before attribution sets it, and
`Check.checkAccessFromSerializableElement` turns the `serial` lint on
under that option and warns
`compiler.warn.access.to.member.from.serializable.element`.
