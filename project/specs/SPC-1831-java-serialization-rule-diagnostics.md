---
id: SPC-1831
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-5310,
    REQ-5311,
    REQ-5312,
    REQ-5313,
    REQ-5314,
    REQ-5315,
    REQ-5316,
    REQ-5317,
    REQ-5318,
    REQ-5492,
    REQ-5493,
    REQ-5494,
    REQ-5690,
    REQ-5496,
    REQ-6811,
    REQ-6812,
  ]
---

# Java serialization rule diagnostics (theme 31)

## Status

- **Implemented codes:** 19 (`J31001`–`J31019`) — all `Warning` level
  and off by default (`J31001`–`J31015` and `J31017`–`J31019` in javac
  lint category `serial`; `J31016` under `-XDwarnOnAccessToMembers`).
- **Reserved codes:** 0.
- **Emitting crates:**
- `vlie-analysis` (`SerialVersionUidCheck` for `J31001`–`J31002` and
  `SerialMemberCheck` for `J31003`–`J31014` and `J31017`–`J31019` in
  `crates/analysis/vlie-analysis-declarations-java/src/serial.rs`).
- `vlie-inference-bodies`
  (`crates/infer/vlie-inference-diagnostics/src/serial_access.rs` for
  `J31015`–`J31016`).

## Scope

Theme `31` holds the Java diagnostics (`J31001`–`J31019`) that mirror
javac 25's `serial` lint warnings and `-XDwarnOnAccessToMembers`
warnings for serializable types, serialization members, constructors,
and member access from serializable lambdas and classes. Advisory
serialization rules that javac does not enforce belong to theme `73`.
The whole-catalog contract is defined in `SPC-1000`.

## Boundary

- **Suppression:** A warning in this theme is silenced by its code or by
  its javac lint category in `@SuppressWarnings` (`SPC-0240`).
- **Serializability:** A type serializes when it is a subtype of
  `java.io.Serializable`; if `java.io.Serializable` does not resolve,
  this theme reports nothing. An enum always serializes, a record
  serializes when it implements `Serializable`, and an `Externalizable`
  type is a subtype of `java.io.Externalizable`. Unresolved member types
  are skipped.
- **Semantic checks (`vlie-analysis`):**
- `SerialVersionUidCheck` (`J31001`–`J31002`) inspects each
  `CLASS_DECL`, skipping interfaces, enums, records, and anonymous
  classes, matching javac.
- `SerialMemberCheck` (`J31003`–`J31014`, `J31017`–`J31019`) inspects
  each `CLASS_DECL`, `ENUM_DECL`, `RECORD_DECL`, and `INTERFACE_DECL`,
  identifying serialization members by name per the Java Object
  Serialization Specification (sections 2.3, 3.4, 3.6, and 3.7). In an
  ordinary serializable class (neither enum, record, nor
  `Externalizable`), each member rule runs independently, so one method
  can fire multiple codes; a record's `writeReplace` and `readResolve`
  are checked as well.
- **Inference post-pass (`vlie-inference-bodies`):**
  `crates/infer/vlie-inference-diagnostics/src/serial_access.rs` emits
  `J31015` (under `-Xlint:serial`) and `J31016` (under
  `-XDwarnOnAccessToMembers`, which also enables `serial`).

## Behaviour

### Kind

Compiler rule. Every diagnostic in this theme mirrors a javac 25 warning
and takes javac 25's default state and lint category (`SPC-1000`).

### Summary

| Code     | Name                                           | Level   | Tag         | Lint category              | Stage              |
| -------- | ---------------------------------------------- | ------- | ----------- | -------------------------- | ------------------ |
| `J31001` | `MissingSerialVersionUid`                      | Warning | —           | `serial`                   | Semantic validator |
| `J31002` | `InvalidSerialVersionUid`                      | Warning | —           | `serial`                   | Semantic validator |
| `J31003` | `SerialMethodNotPrivate`                       | Warning | —           | `serial`                   | Semantic validator |
| `J31004` | `SerialMethodNotInstance`                      | Warning | —           | `serial`                   | Semantic validator |
| `J31005` | `SerialMethodReturnType`                       | Warning | —           | `serial`                   | Semantic validator |
| `J31006` | `SerialMethodParameters`                       | Warning | —           | `serial`                   | Semantic validator |
| `J31007` | `IneffectiveSerialPersistentFields`            | Warning | —           | `serial`                   | Semantic validator |
| `J31008` | `IneffectiveSerialMemberInEnum`                | Warning | Unnecessary | `serial`                   | Semantic validator |
| `J31017` | `IneffectiveSerialMemberInRecord`              | Warning | Unnecessary | `serial`                   | Semantic validator |
| `J31018` | `IneffectiveSerialMemberInExternalizable`      | Warning | Unnecessary | `serial`                   | Semantic validator |
| `J31019` | `IneffectiveSerialMemberInInterface`           | Warning | Unnecessary | `serial`                   | Semantic validator |
| `J31009` | `NonSerializableInstanceField`                 | Warning | —           | `serial`                   | Semantic validator |
| `J31010` | `SerialMethodUnexpectedException`              | Warning | —           | `serial`                   | Semantic validator |
| `J31011` | `NonPrivateSerialMethodInInterface`            | Warning | —           | `serial`                   | Semantic validator |
| `J31012` | `IneffectiveSerialDefaultMethod`               | Warning | Unnecessary | `serial`                   | Semantic validator |
| `J31013` | `SerializableWithInaccessibleSuperConstructor` | Warning | —           | `serial`                   | Semantic validator |
| `J31014` | `ExternalizableWithoutPublicNoArgConstructor`  | Warning | —           | `serial`                   | Semantic validator |
| `J31015` | `AccessToMemberFromSerializableLambda`         | Warning | —           | `serial`                   | Type inference     |
| `J31016` | `AccessToMemberFromSerializableElement`        | Warning | —           | `-XDwarnOnAccessToMembers` | Type inference     |

### J31001 MissingSerialVersionUid

A serializable class whose own body declares no field named
`serialVersionUID` fires at its `class` keyword (REQ-5310). Abstract
classes, subclasses of serializable classes, inner classes, and local
classes (using the type lowered by their enclosing body) all fire.
Level: Warning. Stage: semantic validator (`vlie-analysis`). Lint:
`serial` (off by default). javac ref: `compiler.warn.missing.SVUID`.
Message:
`"Serializable class '{0}' declares no 'serialVersionUID'. Add 'private static final long serialVersionUID'."`

### J31002 InvalidSerialVersionUid

A serializable class's `serialVersionUID` field fires at its name once
for each defect javac reports: not `static final` (`improper.SVUID`),
not a constant variable — either not `final` or initialized by a
non-constant expression — (`constant.SVUID`), and not of type `long`
(`long.SVUID`) (REQ-5311). The field type includes dimensions after its
individual declarator, including declarations with several names. Local
classes read the constant from the HIR field's own member identity.
Level: Warning. Stage: semantic validator (`vlie-analysis`). Lint:
`serial` (off by default). javac ref: `compiler.warn.improper.SVUID`,
`compiler.warn.constant.SVUID`, `compiler.warn.long.SVUID`. Message:
`"The 'serialVersionUID' of '{0}' must be a 'static final long' constant. Fix its modifiers, type or value."`

### J31003 SerialMethodNotPrivate

In a serializable class, a `writeObject`, `readObject`, or
`readObjectNoData` method that is not `private` fires at its name
(REQ-5312). Level: Warning. Stage: semantic validator (`vlie-analysis`).
Lint: `serial` (off by default). javac ref:
`compiler.warn.serial.method.not.private`. Message:
`"Serialization calls '{0}' only when it is private. Declare it 'private'."`

### J31004 SerialMethodNotInstance

In a serializable class, any of the five serialization methods
(`writeObject`, `readObject`, `readObjectNoData`, `writeReplace`,
`readResolve`) declared `static`, or `writeReplace` or `readResolve`
declared `abstract`, fires at its name (REQ-5313). Level: Warning.
Stage: semantic validator (`vlie-analysis`). Lint: `serial` (off by
default). javac ref: `compiler.warn.serial.method.static`,
`compiler.warn.serial.concrete.instance.method`. Message:
`"Serialization calls '{0}' only as a concrete instance method. Remove 'static' or 'abstract'."`

### J31005 SerialMethodReturnType

In a serializable class, a stream method (`writeObject`, `readObject`,
`readObjectNoData`) returning other than `void`, or `writeReplace` or
`readResolve` returning other than `Object`, fires at its name
(REQ-5314). The return type includes dimensions after the parameter
list, and the bare `void` result is checked. Exact platform types are
resolved in the declaring lexical scope, including local class names and
type variables. Level: Warning. Stage: semantic validator
(`vlie-analysis`). Lint: `serial` (off by default). javac ref:
`compiler.warn.serial.method.unexpected.return.type`. Message:
`"Serialization ignores '{0}' with this return type. Return 'void' from a stream method and 'Object' from 'writeReplace' or 'readResolve'."`

### J31006 SerialMethodParameters

In a serializable class, `writeObject` or `readObject` lacking a single
parameter of its stream type (`ObjectOutputStream` or
`ObjectInputStream`) fires at its name, and `readObjectNoData`,
`writeReplace`, or `readResolve` declaring any parameter fires at the
first parameter's name (REQ-5315). Trailing dimensions and variable
arity contribute to the parameter type. Explicit receivers do not
contribute a value parameter. Level: Warning. Stage: semantic validator
(`vlie-analysis`). Lint: `serial` (off by default). javac ref:
`compiler.warn.serial.method.one.arg`,
`compiler.warn.serial.method.no.args`,
`compiler.warn.serial.method.parameter.type`. Message:
`"Serialization ignores '{0}' with these parameters. Take one stream in 'writeObject' or 'readObject', and nothing in the others."`

### J31007 IneffectiveSerialPersistentFields

In a serializable class, a `serialPersistentFields` field that is not
`private static final` or not of type `ObjectStreamField[]` fires at its
name (once per defect), and one initialized to `null` fires at the
`null` literal (REQ-5316). Its declared array type includes dimensions
following the field name. Level: Warning. Stage: semantic validator
(`vlie-analysis`). Lint: `serial` (off by default). javac ref:
`compiler.warn.improper.SPF`, `compiler.warn.OSF.array.SPF`,
`compiler.warn.SPF.null.init`. Message:
`"Serialization ignores this 'serialPersistentFields'. Declare it a 'private static final ObjectStreamField[]' that isn't null."`

### J31008 IneffectiveSerialMemberInEnum

A serialization member an enum class never has called (`REQ-5317`).

- Level: `Warning` | Lint: `serial` (default off) | Stage: semantic
  validator (`vlie-analysis`)
- javac ref: `compiler.warn.ineffectual.serial.method.enum`,
  `compiler.warn.ineffectual.serial.field.enum`,
  `compiler.warn.ineffectual.extern.method.enum`
- Message: `"Serialization ignores '{0}' in an enum class. Remove it."`

### J31017 IneffectiveSerialMemberInRecord

A serialization member a record class never has called (`REQ-5317`).

- Level: `Warning` | Lint: `serial` (default off) | Stage: semantic
  validator (`vlie-analysis`)
- javac ref: `compiler.warn.ineffectual.serial.method.record`,
  `compiler.warn.ineffectual.serial.field.record`,
  `compiler.warn.ineffectual.externalizable.method.record`
- Message: `"Serialization ignores '{0}' in a record class. Remove it."`

### J31018 IneffectiveSerialMemberInExternalizable

A stream member an `Externalizable` class never has called (`REQ-5317`).

- Level: `Warning` | Lint: `serial` (default off) | Stage: semantic
  validator (`vlie-analysis`)
- javac ref: `compiler.warn.ineffectual.serial.method.externalizable`,
  `compiler.warn.ineffectual.serial.field.externalizable`
- Message:
  `"Serialization ignores '{0}' in an Externalizable class. Remove it."`

### J31019 IneffectiveSerialMemberInInterface

A `serialPersistentFields` an interface never has read (`REQ-5317`).

- Level: `Warning` | Lint: `serial` (default off) | Stage: semantic
  validator (`vlie-analysis`)
- javac ref: `compiler.warn.ineffectual.serial.field.interface`
- Message: `"Serialization ignores '{0}' in an interface. Remove it."`

### J31009 NonSerializableInstanceField

In an ordinary serializable or `Externalizable` class that declares no
`serialPersistentFields`, a non-`transient` instance field whose type,
array element type, or every upper bound of a type variable (`Object`
when unbounded) fails to be `Serializable` fires at each declarator name
(REQ-5318). Bounds resolve transitively in the declaring lexical scope,
including method variables. A local class type uses its HIR identity.
Level: Warning. Stage: semantic validator (`vlie-analysis`). Lint:
`serial` (off by default). javac ref:
`compiler.warn.non.serializable.instance.field`,
`compiler.warn.non.serializable.instance.field.array`. Message:
`"This field of a serializable class has the type '{0}', which isn't serializable, so writing the object fails. Mark the field 'transient', or give it a serializable type."`

### J31010 SerialMethodUnexpectedException

A serialization method of a serializable class that is not ignored
declares a checked exception that is not a subtype of what serialization
expects: `IOException` for `writeObject`, `IOException` or
`ClassNotFoundException` for `readObject`, and `ObjectStreamException`
for the others. Fires once at the method's name, naming the first
unexpected exception (REQ-5492). A thrown type variable is checked using
its resolved upper bounds and named as written. Level: Warning. Stage:
semantic validator (`vlie-analysis`). Lint: `serial` (off by default).
javac ref: `compiler.warn.serial.method.unexpected.exception`. Message:
`"Serialization calls '{0}' expecting it to throw only '{1}', not '{2}'. Remove the exception, or catch it inside the method."`

### J31011 NonPrivateSerialMethodInInterface

A serializable interface's `writeObject`, `readObject`, or
`readObjectNoData` method that is not `private` fires at its name,
because no implementing serializable class can declare it `private`
(REQ-5493). Level: Warning. Stage: semantic validator (`vlie-analysis`).
Lint: `serial` (off by default). javac ref:
`compiler.warn.non.private.method.weaker.access`. Message:
`"This interface declares '{0}' non-private, so no serializable class that implements it can declare it private, as serialization requires. Remove it from the interface."`

### J31012 IneffectiveSerialDefaultMethod

A serializable interface's `default` `writeReplace` or `readResolve`
method fires at its name, tagged `Unnecessary`, because serialization
never invokes a default method (REQ-5494). Level: Warning. Tag:
`Unnecessary`. Stage: semantic validator (`vlie-analysis`). Lint:
`serial` (off by default). javac ref:
`compiler.warn.default.ineffective`. Message:
`"Serialization never calls the default method '{0}' of an interface. Declare it in each class that needs it."`

### J31013 SerializableWithInaccessibleSuperConstructor

For an ordinary serializable class, if the first non-serializable
superclass (other than `Object`, whether a class file or Java source
type) declares a `private` no-argument constructor, or is a source inner
member class with any no-argument constructor (including its default
constructor), fires at the class's name (REQ-5690). Each superclass is
visited at most once. A cycle without a non-serializable owner produces
no constructor warning. A body-local superclass supplies its
constructors from its own HIR declaration. Inner member classes of local
or anonymous classes use their actual enclosing class identity. Matches
javac's `Check.checkCtorAccess`, which approximates accessibility by
those constructors alone: a superclass with no no-argument constructor
or with a package-private one in another package passes. Level: Warning.
Stage: semantic validator (`vlie-analysis`). Lint: `serial` (off by
default). javac ref:
`compiler.warn.serializable.missing.access.no.arg.ctor`. Message:
`"Deserializing '{0}' needs a no-argument constructor of '{1}' it can access, and there is none. Add one that isn't private."`

### J31014 ExternalizableWithoutPublicNoArgConstructor

An `Externalizable` class that declares at least one constructor but no
`public` no-argument constructor fires at its name; a class declaring no
explicit constructors is skipped (REQ-5496). A receiver declaration is
excluded from the constructor's value parameters. Level: Warning. Stage:
semantic validator (`vlie-analysis`). Lint: `serial` (off by default).
javac ref: `compiler.warn.externalizable.missing.public.no.arg.ctor`.
Message:
`"Deserializing the Externalizable class '{0}' needs a public no-argument constructor, and it has none. Add one."`

### J31015 AccessToMemberFromSerializableLambda

A post-pass of type inference checks each name and member selection
inside a lambda or method reference whose target type is a subtype of
`java.io.Serializable`, as well as inside any lambda, local class, or
anonymous class nested in one (`Attr.visitIdent`, `Attr.visitSelect`,
`Check.checkAccessFromSerializableElement`). A use of a field or method
fires when the member's owner is not serializable, the member or an
enclosing class is not `public`, and the owner's package is a platform
package (`java.*`, `javax.*`, `sun.*`, or containing `.internal.`,
matching `Check.belongsToRestrictedPackage`), such as `modCount` of
`java.util.AbstractList` accessed from a subclass (REQ-6811). Locals,
parameters, `this`, and `super` are not member uses. The target type is
the cast type when the lambda is a cast operand (an intersection such as
`Runnable & Serializable` is serializable when any component is), or
otherwise the functional interface type inferred for the lambda; classes
declared inside a serializable lambda check their bodies in the lambda's
context, matching javac's copied class environment (REQ-6811). A member
selection (`o.f` or `o.m`) fires at its `.`. Level: Warning. Stage: type
inference post-pass (`vlie-inference-bodies`). Lint: `serial` (off by
default). javac ref:
`compiler.warn.access.to.member.from.serializable.lambda`. Message:
`"This serializable lambda uses '{0}', a member of a platform package that isn't public, which deserializing it may not reach. Use a public member, or make the lambda not serializable."`

### J31016 AccessToMemberFromSerializableElement

Under `-XDwarnOnAccessToMembers` (which also forces `serial` lint on),
the same non-public member access check runs inside any serializable
anonymous class — firing regardless of the member owner's package, as in
javac's `WarnSerializableLambda` example for an enclosing class's
package-private field (REQ-6812). It also runs in every body of any
serializable class and in every lambda, local class, and anonymous class
nested inside one at any depth, because javac's `Attr.attribClass` marks
a serializable class's environment and local/anonymous classes copy
their enclosing environment; member classes obtain their environment
from `Enter`, so a member class of a serializable class is checked only
if it is serializable itself (REQ-6812). Inside a serializable lambda,
`-XDwarnOnAccessToMembers` retains `J31015`'s rule. Level: Warning.
Stage: type inference post-pass (`vlie-inference-bodies`). Lint:
`-XDwarnOnAccessToMembers` (off by default). javac ref:
`compiler.warn.access.to.member.from.serializable.element`. Message:
`"This serializable class uses '{0}', which isn't public, so deserializing it may not reach it. Use a public member, or make the class not serializable."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                         | What the fixture shows                                                                                                                                                                                                                                                        |
| -------- | ------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J31001` | `serializable-class-without-uid`                  | with `-Xlint:serial`, a class, an abstract class, a subclass and an inner class that serialize                                                                                                                                                                                |
| `J31001` | `local-serializable-class`                        | a local class in a method and one in a lambda body that serialize, beside a local class declaring the field and an anonymous class                                                                                                                                            |
| `J31001` | `exempt-or-declared`                              | near miss: a class declaring the field, an enum, a record, an interface, an anonymous class and a class that doesn't serialize                                                                                                                                                |
| `J31002` | `uid-not-static-final-long`                       | a `static long` field, reported twice, and a `private static final int` field                                                                                                                                                                                                 |
| `J31003` | `stream-method-not-private`                       | public, package and protected stream methods, and a public static two-parameter `writeObject` that also fires `J31004` and `J31006`                                                                                                                                           |
| `J31003` | `private-or-any-access-method`                    | near miss: private stream methods, public `writeReplace` and protected `readResolve`, and a public `writeObject` in a class that doesn't serialize                                                                                                                            |
| `J31004` | `static-or-abstract-serial-method`                | static `readObject`, `readObjectNoData` and `readResolve`, and an abstract `writeReplace`                                                                                                                                                                                     |
| `J31005` | `unexpected-return-type`                          | `int` stream methods, a `String` `writeReplace` and a `readResolve` returning the class                                                                                                                                                                                       |
| `J31005` | `array-return`                                    | a replacement method has dimensions trailing its parameter list                                                                                                                                                                                                               |
| `J31005` | `type-variable-return`                            | `writeReplace` or `readResolve` returning a type variable rather than `java.lang.Object`                                                                                                                                                                                      |
| `J31005` | `void-replacement`                                | `writeReplace` or `readResolve` declared `void` rather than returning `java.lang.Object`                                                                                                                                                                                      |
| `J31006` | `wrong-parameters`                                | `writeObject(Object)`, `readObject`, `readObjectNoData(int)` and `writeReplace(int)`                                                                                                                                                                                          |
| `J31006` | `array-parameter`                                 | the stream parameter is an array written with trailing dimensions or variable arity                                                                                                                                                                                           |
| `J31006` | `type-variable-parameter`                         | `writeObject` or `readObject` whose parameter is a type variable bounded by `ObjectOutputStream` or `ObjectInputStream`                                                                                                                                                       |
| `J31007` | `ineffective-serial-persistent-fields`            | a non-private field, an `Object` field initialized to `null`, reported twice, and a `null` array                                                                                                                                                                              |
| `J31007` | `private-static-final-array`                      | near miss: a `private static final ObjectStreamField[]`, and the name in a class that doesn't serialize                                                                                                                                                                       |
| `J31007` | `persistent-fields-array-shape`                   | the full array shape includes dimensions after the field name                                                                                                                                                                                                                 |
| `J31008` | `member-ignored-by-enum-record-or-externalizable` | an enum's `serialVersionUID`, `readObject`, `writeReplace` and `serialPersistentFields`                                                                                                                                                                                       |
| `J31017` | `member-ignored-by-enum-record-or-externalizable` | a record's `writeObject` and `serialPersistentFields`                                                                                                                                                                                                                         |
| `J31018` | `member-ignored-by-enum-record-or-externalizable` | an `Externalizable` class's `writeObject` and `serialPersistentFields`                                                                                                                                                                                                        |
| `J31008` | `member-effective-in-record-or-externalizable`    | near miss: a record's `serialVersionUID`, `writeReplace` and `readResolve`, an `Externalizable` class's `writeReplace`, and a record that doesn't serialize                                                                                                                   |
| `J31009` | `non-serializable-field-type`                     | with `-Xlint:serial`, `Object`, interface, class, `List<String>`, unbounded type variable and two-dimensional array fields, two names in one declaration, a subclass's field and an `Externalizable` class's field                                                            |
| `J31009` | `serializable-skipped-or-exempt-field`            | near miss: `String`, a `Serializable` interface, `ArrayList`, a `Serializable`-bounded type variable, `int` and `int[]` fields, `transient`, `static` and suppressed fields, a class declaring `serialPersistentFields`, a record, an enum and a class that doesn't serialize |
| `J31009` | `local-field`                                     | a non-`transient` instance field of a non-serializable type declared on a body-local `Serializable` class                                                                                                                                                                     |
| `J31009` | `nonserializable-bound`                           | a non-`transient` instance field typed by a type variable whose bounds are not `Serializable`                                                                                                                                                                                 |
| `J31002` | `non-constant-initializer`                        | a `private static final long serialVersionUID` initialized by a method call                                                                                                                                                                                                   |
| `J31002` | `uid-array-declarator`                            | a serialVersionUID has array dimensions following its own declarator                                                                                                                                                                                                          |
| `J31002` | `local-nonconstant-uid`                           | a `serialVersionUID` on a body-local `Serializable` class initialized with a non-constant expression                                                                                                                                                                          |
| `J31008` | `externalizable-enum-methods`                     | an `Externalizable` enum's `writeExternal` and `readExternal`                                                                                                                                                                                                                 |
| `J31017` | `externalizable-record-methods`                   | an `Externalizable` record's `writeExternal` and `readExternal`                                                                                                                                                                                                               |
| `J31019` | `interface-serial-persistent-fields`              | a serializable interface's `serialPersistentFields`                                                                                                                                                                                                                           |
| `J31010` | `unexpected-checked-exception`                    | a `readResolve` declaring `ReflectiveOperationException` and a `writeObject` declaring `InterruptedException`                                                                                                                                                                 |
| `J31010` | `expected-exceptions`                             | near miss: `readResolve` declaring `ObjectStreamException` and an unchecked exception, and `readObject` the two it may                                                                                                                                                        |
| `J31010` | `type-variable-throws`                            | a serialization method whose `throws` clause lists an disallowed exception type variable                                                                                                                                                                                      |
| `J31011` | `public-stream-method-in-interface`               | a serializable interface's public `readObject` and `writeObject`                                                                                                                                                                                                              |
| `J31012` | `default-readresolve-in-interface`                | a serializable interface's default `readResolve`                                                                                                                                                                                                                              |
| `J31013` | `private-super-no-arg-constructor`                | a serializable class whose non-serializable superclass's no-argument constructor is private                                                                                                                                                                                   |
| `J31013` | `accessible-super-no-arg-constructor`             | near miss: a protected no-argument constructor, and a superclass declaring no constructor                                                                                                                                                                                     |
| `J31013` | `inner-member-superclass`                         | a serializable class whose superclass is an inner member class with a public no-argument constructor, or with only its default one                                                                                                                                            |
| `J31013` | `no-private-no-arg-constructor`                   | near miss: from another package, a superclass with only a protected one-parameter constructor, and one whose no-argument constructor is package-private                                                                                                                       |
| `J31013` | `local-private-super-constructor`                 | a body-local `Serializable` class whose non-serializable local superclass declares only a `private` no-arg constructor                                                                                                                                                        |
| `J31013` | `local-inner-super-constructor`                   | a `Serializable` class whose non-serializable inner superclass requires an enclosing instance rather than a no-arg constructor                                                                                                                                                |
| `J31014` | `no-public-no-arg-constructor`                    | an `Externalizable` class with a public one-parameter and a package-private no-argument constructor                                                                                                                                                                           |
| `J31014` | `public-no-arg-constructor`                       | near miss: an `Externalizable` class with a public no-argument constructor                                                                                                                                                                                                    |
| `J31014` | `actual-value-parameter`                          | an `Externalizable` class whose only constructor takes a value parameter (even alongside an explicit `this` receiver parameter)                                                                                                                                               |
| `J31015` | `protected-platform-member`                       | a serializable lambda of a subclass of `java.util.AbstractList` reads `modCount` and calls `removeRange`                                                                                                                                                                      |
| `J31015` | `not-serializable-lambda`                         | near miss: the same read in a `Runnable` lambda, and a public method called in the serializable one                                                                                                                                                                           |
| `J31016` | `package-private-field-in-anonymous-class`        | with `-XDwarnOnAccessToMembers`, a serializable anonymous class assigns a package-private field of its enclosing class                                                                                                                                                        |
| `J31016` | `no-option`                                       | near miss: the same class with no option                                                                                                                                                                                                                                      |
| `J31016` | `serializable-class-and-its-local-classes`        | with `-XDwarnOnAccessToMembers`, a named serializable class reads a package-private field and method of another class in a method, an anonymous class, a local class and a lambda; near miss: the same uses in its member classes                                             |
| `J31016` | `class-nested-in-serializable-anonymous-class`    | with `-XDwarnOnAccessToMembers`, an anonymous and a local class inside a serializable anonymous class read a field and call a method; near miss: the same anonymous class created outside it                                                                                  |
| `J31015` | `intersection-cast-target`                        | a lambda cast to `Runnable & Serializable` and to `Serializable & Runnable` reads `modCount` and calls `removeRange`; near miss: the same read in a lambda cast to `Runnable`                                                                                                 |
| `J31015` | `class-in-serializable-lambda`                    | an anonymous class created in a serializable lambda reads `modCount`; near miss: the same class in a `Runnable` lambda                                                                                                                                                        |

## Failure paths

| Code               | Recovery                              |
| ------------------ | ------------------------------------- |
| `J31001`, `J31002` | report and keep the class             |
| `J31003`–`J31012`  | report and keep the member            |
| `J31013`, `J31014` | report and keep the class             |
| `J31015`, `J31016` | report and keep the member resolution |
