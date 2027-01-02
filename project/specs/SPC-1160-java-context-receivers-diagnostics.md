---
id: SPC-1160
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-4450,
    REQ-5741,
    REQ-4451,
    REQ-4452,
    REQ-4453,
    REQ-4454,
    REQ-4455,
    REQ-4457,
    REQ-5434,
    REQ-5435,
    REQ-5436,
    REQ-5437,
    REQ-5438,
    REQ-5439,
    REQ-5440,
    REQ-5441,
    REQ-5442,
    REQ-5443,
    REQ-5444,
    REQ-5445,
    REQ-9778,
  ]
---

# Java context and receiver diagnostics (theme 07)

## Status

Theme `07` defines **19 implemented codes** (`J07001`–`J07019`): 17
`Error`-level codes and 2 `Warning`-level codes (`J07007`, `J07016`,
both in javac lint category `static`, off by default), matching
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Variant                                     | Level   | Lint     | Fixtures | Emitting crates                          |
| -------- | ------------------------------------------- | ------- | -------- | -------- | ---------------------------------------- |
| `J07001` | `NonStaticReferenceFromStaticContext`       | Error   | —        | 23       | `vlie-analysis`, `vlie-inference-bodies` |
| `J07002` | `EnclosingInstanceRequired`                 | Error   | —        | 8        | `vlie-analysis`                          |
| `J07003` | `NotAnEnclosingClass`                       | Error   | —        | 7        | `vlie-inference-bodies`                  |
| `J07004` | `QualifiedNewOfStaticClass`                 | Error   | —        | 6        | `vlie-inference-bodies`                  |
| `J07005` | `AbstractMemberAccessedDirectly`            | Error   | —        | 6        | `vlie-inference-bodies`                  |
| `J07006` | `RedundantSuperInterfaceQualifier`          | Error   | —        | 3        | `vlie-inference-bodies`                  |
| `J07007` | `StaticAccessThroughInstance`               | Warning | `static` | 4        | `vlie-inference-bodies`                  |
| `J07008` | `AnonymousInterfaceQualifiedNew`            | Error   | —        | 2        | `vlie-inference-bodies`                  |
| `J07009` | `AssignmentToThis`                          | Error   | —        | 2        | `vlie-analysis`                          |
| `J07010` | `ConstructorReceiverInTopLevelClass`        | Error   | —        | 2        | `vlie-analysis`                          |
| `J07011` | `IncorrectConstructorReceiver`              | Error   | —        | 2        | `vlie-analysis`                          |
| `J07012` | `IncorrectReceiverName`                     | Error   | —        | 2        | `vlie-analysis`                          |
| `J07013` | `WrongReceiverName`                         | Error   | —        | 1        | `vlie-parse-queries`                     |
| `J07014` | `LocalClassFromStaticContext`               | Error   | —        | 3        | `vlie-analysis`                          |
| `J07015` | `NoEnclosingInstanceInScope`                | Error   | —        | 2        | `vlie-analysis`                          |
| `J07016` | `StaticMemberOfUnnamedClassThroughInstance` | Warning | `static` | 2        | `vlie-inference-bodies`                  |
| `J07017` | `StaticInterfaceMethodThroughInstance`      | Error   | —        | 2        | `vlie-inference-bodies`                  |
| `J07018` | `NonDenotableEnclosingType`                 | Error   | —        | 3        | `vlie-analysis-hir-java`                 |
| `J07019` | `OverriddenDefaultSuperCall`                | Error   | —        | 2        | `vlie-inference-bodies`                  |

- **Emitting stages**: `vlie-parser-java`
  (`declarations/05_parameter_lists.rs`),
  `vlie-inference-member-attribution` (`call.rs`),
  `vlie-inference-bodies` (`expr.rs`), `vlie-inference-receiver-lookup`
  (`lib.rs`), `vlie-inference-diagnostics` (`lint.rs`),
  `vlie-analysis-hir-java` (`java/construction.rs`), and
  `vlie-analysis-declarations-java` (`context.rs`,
  `context/enclosing.rs`).

## Scope

Theme `07` covers Java receiver- and context-availability rules across
19 codes (`J07001`–`J07019`): non-static references from static
contexts, missing enclosing instances, invalid qualified `this` and
`super`, qualified `new` on static classes or interfaces, direct access
to abstract `super` members, redundant or overridden `I.super`
qualifiers, static members reached through value expressions,
assignments to `this`, malformed receiver parameters, local classes
instantiated from static contexts, and anonymous classes with
non-denotable enclosing types.

## Boundary

- Every check is resolve-then-flag: the target symbol resolves and only
  its receiver or context is invalid, so the binding is retained for
  hover and navigation.
- Emission spans three stages:
- `vlie-parse-queries`
  (`parser/java/declarations/05_parameter_lists.rs`, `stage = Parser`)
  emits `J07013`.
- `vlie-analysis-declarations-java` (`context.rs`) emits `J07001`
  (receiver parameters, static-context type references, and inner
  superclasses across static code), `J07002`, `J07009`, `J07010`,
  `J07011`, `J07012`, `J07014`, and `J07015`.
- `vlie-analysis-hir-java` (`java/construction.rs`) emits `J07018` from
  the inferred enclosing type of an anonymous creation.
- `vlie-inference-bodies` emits `J07001` (`walk/resolve.rs`,
  `walk/call.rs`, `walk/expr.rs`), `J07003` (`walk/expr.rs`), `J07004`
  and `J07008` (`walk/expr.rs`, resolving qualified `outer.new C`
  against the outer instance's type per JLS 15.9.1), `J07005`
  (`walk/call.rs`), `J07006` and `J07019` (`walk/resolve.rs`), and
  `J07007`, `J07016`, and `J07017` (`walk/lint.rs` post-pass).
- All codes have `Error` severity except `J07007` and `J07016`, which
  have `Warning` severity in javac's `static` lint category (off by
  default).

## Behaviour

### J07001 NonStaticReferenceFromStaticContext

- **Severity**: Error
- **javac ref:** `compiler.err.non-static.cant.be.ref`
- **Message**:
  `"Non-static member '{0}' cannot be referenced from a static context. Make it static, or access it through an instance."`,
  where `{0}` is the referenced member, type, `this`, or `super`.

Fires when code accesses `this`, `super`, an instance member, enclosing
type variable, inner class of a generic enclosing class, or receiver
parameter across a static context (REQ-4450, REQ-9778, JLS 8.1.3):

- In `vlie-inference-receiver-lookup` (`lib.rs`),
  `vlie-inference-member-attribution` (`call.rs`), a simple field or
  method name needs an instance of the nearest lexical class that
  declares or inherits the selected member. A type qualifier supplies no
  instance for `Type.field` or `Type.method()`. An explicit value
  receiver supplies its own instance.
- In `walk/expr.rs`, bare `this` and `super` require an instance in the
  immediate body. Qualified `Q.this` and class-qualified `Q.super`
  require the exact lexically enclosing instance of `Q`. A non-enclosing
  qualifier does not trigger `J07001`. An interface qualifier in
  `I.super` selects a default method and does not request an enclosing
  instance.
- Inference walks outward through local, anonymous and named classes.
  Static methods, static initializer blocks, static field initializers
  (including interface fields), and enum constant arguments (JLS 8.9.3)
  cut off access to the declaring instance and every outer instance. A
  static nested class or a local record, enum or interface cuts off
  access only beyond itself. An instance body of a class created in
  static code retains its own receiver, including for inherited members.
  Inference records the resolved type even when it reports the error.
- In `vlie-analysis-declarations-java` (`context.rs`):
  `ReceiverParameterCheck` reports a receiver parameter on a static
  method or a static nested class's constructor. Its method receiver
  type check compares resolved class identities (`SPC-1040`);
  `StaticContextTypeCheck` reports an enclosing class's type parameter
  or inner class of a generic enclosing class named by simple name
  across a static method, static field, static initializer, or
  static/implicitly static nested type (skipping qualified creations
  `q.new Inner`, REQ-5741); `SuperclassEnclosingInstanceCheck` reports a
  local class inside static code extending an inner superclass whose
  enclosing class lies across that static code.

### J07002 EnclosingInstanceRequired

- **Severity**: Error
- **javac ref:** `compiler.err.non-static.cant.be.ref`,
  `compiler.err.encl.class.required`
- **Message**:
  `"'{0}' is an inner class, and no instance of its outer class is available here to enclose a new one. Supply one with 'outer.new' or 'outer.super', or make '{0}' static."`,
  where `{0}` is the inner class name.

Emitted by `SuperclassEnclosingInstanceCheck`
(`vlie-analysis-declarations-java/src/context/enclosing.rs`). Fires when
an unqualified creation `new Inner` or `new O.Inner` has no available
enclosing instance of `O` (either none in the lexical enclosing chain or
only across static code or a static class, JLS 15.9.2), or when a class
extends an inner class of `O` with no lexically enclosing class that is
`O` or a subclass of `O`, reported at each constructor lacking
`this(...)` or `o.super(...)` or at the `class` keyword for a default
constructor (REQ-4451, JLS 8.8.7.1). Local member types use their HIR
declaration identity, and local and anonymous classes participate in the
lexical enclosing chain using their actual superclass edges. An
unqualified creation that already has the static-context type
attribution error J07001 receives that diagnostic alone.

### J07003 NotAnEnclosingClass

- **Severity**: Error
- **javac ref:** `compiler.err.not.encl.class`
- **Message**:
  `"'{0}' is not an enclosing class here. Use the name of a class that lexically encloses this expression."`,
  where `{0}` is the qualifier class name.

In `vlie-inference-bodies`, `walk/expr.rs` reports `Q.this` and
`Q.super` when `Q` resolves to a class outside the lexical chain
(REQ-4452, JLS 15.8.4). An interface qualifier of `super` requires a
direct superinterface of the innermost type and an instance context (JLS
15.12.1). An invalid qualifier receives `J07003` alone. A `Q` that names
no type receives the unresolved type diagnostic (`J06007`) alone, as
javac reports it. An enclosing class across a static boundary receives
`J07001`.

### J07004 QualifiedNewOfStaticClass

- **Severity**: Error
- **javac ref:** `compiler.err.qualified.new.of.static.class`,
  `compiler.err.illegal.qual.not.icls`
- **Message**:
  `"'{0}' is a static nested class and cannot be created with a qualified 'new' — use an unqualified 'new' with the qualified type name instead."`,
  where `{0}` is the nested class name.

Emitted by `vlie-inference-bodies` (`expr.rs`). Fires when a qualified
class instance creation `outer.new S` or `outer.new S {}` resolves `S`
as a member type of `outer`'s type that is static or implicitly static
(such as a member `record`) rather than an inner class (REQ-4453, JLS
15.9.1). `report_qualified_creation_of_non_inner` verifies that the
resolved type is actually a member type of `outer`'s resolved type
(`nested_type_in`), so an unresolved name never misreports `J07004` or
`J07008` and a same-named type in an enclosing scope is ignored. For
body-declared classes (`DeclOrigin::Local` or `DeclOrigin::Anonymous`),
innerness is decided by `vlie_hir_queries::is_inner_body_class` because
`DeclProvider` has no entry for them.

### J07005 AbstractMemberAccessedDirectly

- **Severity**: Error
- **javac ref:** `compiler.err.abstract.cant.be.accessed.directly`
- **Message**:
  `"Abstract method '{0}' cannot be accessed directly through 'super' — there is no implementation to call. Call a concrete implementation instead."`,
  where `{0}` is the method name.

Emitted by `vlie-inference-member-attribution` (`call.rs`). Fires when
`super.m(...)` selects an abstract method without an implementation in
the effective supertype scope (REQ-4454, JLS 15.12.3). The superclass
can come from source or from a class file, such as `Record`, whose
`toString`, `equals` and `hashCode` are `abstract`. The scope includes
inherited and binary methods, Kotlin class delegation, and
processor-generated delegate methods. An unreadable hierarchy or
signature leaves the result unknown. The diagnostic highlights the call
and records the method selection as its reporting position. This
preserves a separate `J07001` on `super` in a static context.

### J07006 RedundantSuperInterfaceQualifier

- **Severity**: Error
- **javac ref:** `compiler.err.illegal.default.super.call` (fragment
  `redundant.supertype`)
- **Message**:
  `"'{0}.super' is not allowed because the direct supertype '{1}' already extends '{0}'. Remove '{0}' from the supertypes, or reach the member through '{1}'."`,
  where `{0}` is the qualified superinterface and `{1}` is the direct
  supertype extending it.

Emitted by `vlie-inference-receiver-lookup` (`lib.rs`). Fires at
`I.super` when `I.super.m(...)` names a direct superinterface `I` that
another direct supertype of the class, the superclass included, already
extends or implements (REQ-4455, JLS 15.12.3).

### J07001 for a type variable

A type variable of a class or a method is an instance entity, so the
semantic validator's static-context check reports a use of one across a
static context, where javac reports
`compiler.err.non-static.cant.be.ref` with `kindname.type.variable` (JLS
8.1.3). A static context is a static method or a static nested class,
and also a local record, enum or interface, which is static, so it reads
neither the enclosing class's nor the enclosing method's type variables.
The check reads the signatures of local and anonymous classes too: an
anonymous class created in a static method doesn't see its class's type
variables either. Type inference still reads the variable where javac
finds it, so a selection through the variable, `T.Inner`, is judged by
the variable's bounds beside this error.

### J07007 StaticAccessThroughInstance

- **Severity**: Warning (`lint = "static"`, off by default)
- **javac ref:** `compiler.warn.static.not.qualified.by.type`
- **Message**:
  `"This static member is reached through an expression. Qualify it by its type instead."`

Emitted by `vlie-inference-bodies` (`walk/lint.rs` post-pass). Fires at
the `.` and member name when a field access or method call resolves to a
`static` member (including an enum constant, JLS 8.9.1) through a
receiver expression denoting a value rather than a type or package
(REQ-4457, JLS 15.11.1, 15.12.4.1). `this`, `super`, and `Sub.super`
denote values, matching javac's `Attr.visitSelect`. A static method of
an anonymous or local class reports `J07016` instead.

### J07008 AnonymousInterfaceQualifiedNew

- **Severity**: Error
- **javac ref:** `compiler.err.anon.class.impl.intf.no.qual.for.new`
- **Message**:
  `"An anonymous class of the interface '{0}' takes no enclosing instance, because an interface is never inner. Remove the qualifier before 'new'."`,
  where `{0}` is the interface name.

Emitted by `vlie-inference-bodies` (`expr.rs`). Fires at the qualifier
when `o.new I {}` creates an anonymous class implementing a member
interface (REQ-5434, JLS 15.9.1). Like `J07004`,
`report_qualified_creation_of_non_inner` confirms via `nested_type_in`
that `I` is a member type of `o`'s resolved type (ignoring same-named
types in enclosing scopes and unresolved names) and consults
`vlie_hir_queries::is_inner_body_class` for body-declared classes
(`DeclOrigin::Local` or `DeclOrigin::Anonymous`).

### J07009 AssignmentToThis

- **Severity**: Error
- **javac ref:** `compiler.err.cant.assign.val.to.this`
- **Message**:
  `"'this' is a value, not a variable, so nothing can be assigned to it. Assign to a field or a local variable instead."`

Emitted by `AssignmentToThisCheck`
(`vlie-analysis-declarations-java/src/context/enclosing.rs`). Fires when
an assignment, compound assignment, increment, or decrement writes to
`this` — plain, qualified (`C.this`), or parenthesized (`(this)`)
(REQ-5435, JLS 15.8.3).

### J07010 ConstructorReceiverInTopLevelClass

- **Severity**: Error
- **javac ref:**
  `compiler.err.receiver.parameter.not.applicable.constructor.toplevel.class`
- **Message**:
  `"A top-level class has no enclosing instance, so its constructor takes no receiver parameter. Remove the receiver parameter."`

Emitted by `ReceiverParameterCheck`
(`vlie-analysis-declarations-java/src/context.rs`). Fires at `this` when
a top-level class's constructor declares a receiver parameter (REQ-5436,
JLS 8.4).

### J07011 IncorrectConstructorReceiver

- **Severity**: Error
- **javac ref:** `compiler.err.incorrect.constructor.receiver.name`,
  `compiler.err.incorrect.constructor.receiver.type`
- **Message**:
  `"A constructor's receiver parameter stands for the enclosing instance, so it must be written '{0} {0}.this'. Write it that way."`,
  where `{0}` is the immediately enclosing class name.

Emitted by `ReceiverParameterCheck`
(`vlie-analysis-declarations-java/src/context.rs`). Fires when a nested
class's constructor declares a receiver parameter whose resolved type is
not the immediately enclosing class `C` applied to its own declared type
variables and enclosing instance type, or whose name is not `C.this`,
reported at each invalid part (REQ-5437, JLS 8.4). A static nested
class's constructor that writes both correctly reports `J07001`. An
unresolved receiver type has no type-mismatch report; its name is
checked independently. A class-file declaration with the same simple
name as the enclosing class is still a mismatch.

### J07012 IncorrectReceiverName

- **Severity**: Error
- **javac ref:** `compiler.err.incorrect.receiver.name`
- **Message**:
  `"A method's receiver parameter is 'this' or '{0}.this', named for the class that declares the method. Rename it."`,
  where `{0}` is the declaring class name.

Emitted by `ReceiverParameterCheck`
(`vlie-analysis-declarations-java/src/context.rs`). Fires when an
instance method's receiver parameter is qualified as `Q.this` and `Q`
does not name the declaring class (REQ-5438, JLS 8.4).

### J07013 WrongReceiverName

- **Severity**: Error (`stage = Parser`)
- **javac ref:** `compiler.err.wrong.receiver`
- **Message**:
  `"Only a receiver parameter may have a qualified name, and it ends in 'this'. Give the parameter a simple name."`

Emitted by the Java parser
(`vlie-parse-queries/src/parser/java/declarations/05_parameter_lists.rs`).
Fires when a formal parameter carries a qualified name that does not end
in `this` (REQ-5439, JLS 8.4). The diagnostic covers the qualified
suffix (`.next` in `next.next`) and records `reported_at` on the token
after the name, matching javac's parser position.

### J07014 LocalClassFromStaticContext

- **Severity**: Error
- **javac ref:** `compiler.err.local.cant.be.inst.static`
- **Message**:
  `"The local class '{0}' is inner, and this static context has no instance to enclose a new one. Create it outside the static context, or make it a record or a static nested class."`,
  where `{0}` is the local class name.

Emitted by `LocalClassStaticInstantiationCheck`
(`vlie-analysis-declarations-java/src/context/enclosing.rs`). Fires at
`new` when `new L` resolves to a local class `L` across a static method,
static field, static initializer, or static nested class between the
creation and `L`'s declaring block (REQ-5440, JLS 15.9.2). A type
variable or a declared or inherited accessible member type named `L` in
an intervening class or anonymous-class body shadows the enclosing local
class; an uninherited `private` member type of a superclass does not.

### J07015 NoEnclosingInstanceInScope

- **Severity**: Error
- **javac ref:** `compiler.err.no.encl.instance.of.type.in.scope`
- **Message**:
  `"This class extends an inner class of '{0}', but no instance of '{0}' encloses it, because the class is static. Make the class inner, or pass an instance with 'outer.super'."`,
  where `{0}` is the outer class name.

Emitted by `SuperclassEnclosingInstanceCheck`
(`vlie-analysis-declarations-java/src/context/enclosing.rs`). Fires when
a static nested class extends an inner class of `O` and an enclosing
class that is `O` or a subclass lies only across that static class,
reported at each constructor lacking `this(...)` or `o.super(...)` or at
the `class` keyword (REQ-5441, JLS 8.8.7.1).

### J07016 StaticMemberOfUnnamedClassThroughInstance

- **Severity**: Warning (`lint = "static"`, off by default)
- **javac ref:** `compiler.warn.static.not.qualified.by.type2`
- **Message**:
  `"This static method of an anonymous or local class is called through an expression, though the method is static. Make it an instance method, or move it to a named class."`

Emitted by `vlie-inference-bodies` (`walk/lint.rs` post-pass). Fires at
the `.` and method name when a method call reaches a `static` method of
an anonymous or local class through a receiver expression denoting a
value, because the unnamed or local class has no accessible static
qualifier (REQ-5442, JLS 15.12.4.1).

### J07017 StaticInterfaceMethodThroughInstance

- **Severity**: Error
- **javac ref:** `compiler.err.illegal.static.intf.meth.call`
- **Message**:
  `"A static method of the interface '{0}' is called only through the interface's name. Write '{0}.' before the method instead of the expression."`,
  where `{0}` is the interface name.

Emitted by `vlie-inference-bodies` (`walk/lint.rs` post-pass,
unconditional regardless of lint configuration). Fires at the argument
list when a call invokes an interface's `static` method through a value
expression rather than through the interface's name (REQ-5443, JLS
15.12.3).

### J07018 NonDenotableEnclosingType

- **Severity**: Error
- **javac ref:** `compiler.err.enclosing.class.type.non.denotable`
- **Message**:
  `"The instance '{0}' that encloses this anonymous class has a captured wildcard type, which no signature can write. Give the variable a type without wildcards, or declare a named class."`,
  where `{0}` is the selected enclosing instance type.

Emitted by `NonDenotableEnclosingTypeCheck`
(`vlie-analysis-hir-java/src/java/construction.rs`). A qualified
anonymous creation uses the instantiated enclosing type of its selected
member superclass. The check reports at the qualifier when that type
contains a capture or another non-denotable type. Field, method call,
cast, and variable qualifiers follow the same rule. The type's structure
is checked by the denotability walk shared with anonymous diamond
inference (REQ-5444, JLS 5.1.10). A denotable enclosing type remains
valid even when the qualifier itself contains a capture that is
eliminated by supertype substitution.

### J07019 OverriddenDefaultSuperCall

- **Severity**: Error
- **javac ref:** `compiler.err.illegal.default.super.call` (fragment
  `overridden.default`)
- **Message**:
  `"'{0}.super.{1}' would skip the override of '{1}' in '{2}', another direct supertype. Call '{2}.super.{1}' instead, or override '{1}' here."`,
  where `{0}` is the qualified interface, `{1}` is the method name, and
  `{2}` is the overriding direct supertype.

Emitted by `vlie-inference-bodies` (`walk/resolve.rs`, invoked from
`walk/call.rs`). Fires when `K.super.m(...)` invokes an interface method
that another direct supertype overrides in a subtype of the method's
declaring interface, matched by name and written parameter types
(REQ-5445, JLS 15.12.3).

### Conditions

Each rule condition has a fixture (`REQ-9433`). A near miss is a
condition the reference compiler accepts, tested by a fixture that names
it with `//! tests:` and expects nothing.

| Code     | Condition                                                           | What the fixture shows                                                                                                                                                                                                                                                                                          |
| -------- | ------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J07001` | `instance-field-in-static-method`                                   | a static method reads an instance field by its simple name                                                                                                                                                                                                                                                      |
| `J07001` | `instance-member-in-static-field`                                   | a static field initializer reads an instance field or calls an instance method                                                                                                                                                                                                                                  |
| `J07001` | `instance-member-in-static-block`                                   | a static initializer block reads an instance field or calls an instance method                                                                                                                                                                                                                                  |
| `J07001` | `instance-method-through-type-name`                                 | `Fields.m()` names an instance method through its class                                                                                                                                                                                                                                                         |
| `J07001` | `implicit-static-interface-field`                                   | an interface field initializer calls a default method                                                                                                                                                                                                                                                           |
| `J07001` | `static-local-class-member`                                         | a static field, block or method of a local class uses its own or an enclosing instance member                                                                                                                                                                                                                   |
| `J07001` | `static-anonymous-class-member`                                     | a static method of an anonymous class calls an enclosing instance method                                                                                                                                                                                                                                        |
| `J07001` | `static-local-type`                                                 | a local record or a static class nested in a local or anonymous class reads an enclosing instance field                                                                                                                                                                                                         |
| `J07001` | `body-class-in-static-nested-class`                                 | a local or anonymous class in a static nested class accesses an outer instance member                                                                                                                                                                                                                           |
| `J07001` | `receiver-in-static-field`                                          | a static field initializer uses `this` or `super`                                                                                                                                                                                                                                                               |
| `J07001` | `receiver-in-static-block`                                          | a static block uses bare or qualified `this` or `super`                                                                                                                                                                                                                                                         |
| `J07001` | `receiver-in-static-method`                                         | a static method uses bare or qualified `this` or `super`, including in method references                                                                                                                                                                                                                        |
| `J07001` | `receiver-in-enum-argument`                                         | an enum constant argument uses `this` or `super`                                                                                                                                                                                                                                                                |
| `J07001` | `receiver-across-static-nested-class`                               | a static nested class uses `Outer.this` or `Outer.super`                                                                                                                                                                                                                                                        |
| `J07001` | `outer-receiver-in-body-class`                                      | a local record or a class created in static code uses an outer receiver                                                                                                                                                                                                                                         |
| `J07001` | `receiver-in-static-local-member`                                   | a static member of a local class uses `this`, `super` or `Outer.this`                                                                                                                                                                                                                                           |
| `J07001` | `instance-receivers`                                                | near miss: instance bodies use their own or available outer receivers, including inside static code, and `I.super` selects a default method                                                                                                                                                                     |
| `J07001` | `instance-method-in-static-method`                                  | a static method calls an instance method by its simple name                                                                                                                                                                                                                                                     |
| `J07001` | `explicit-instance-receiver`                                        | near miss: a static method reaches both members through `new A()`                                                                                                                                                                                                                                               |
| `J07001` | `instance-field-in-static-nested-class`                             | a static nested class reads its enclosing class's instance field by name                                                                                                                                                                                                                                        |
| `J07001` | `instance-method-in-static-nested-class`                            | a static nested class calls its enclosing class's instance method by name                                                                                                                                                                                                                                       |
| `J07001` | `instance-field-through-type-name`                                  | `Type.field` names an instance field                                                                                                                                                                                                                                                                            |
| `J07001` | `instance-members-from-inner-class`                                 | near miss: an inner class reaches its enclosing class's instance members                                                                                                                                                                                                                                        |
| `J07001` | `static-member-from-static-nested-class`                            | near miss: a static nested class reads its enclosing class's static field                                                                                                                                                                                                                                       |
| `J07001` | `captured-local-named-like-an-inherited-method`                     | near miss: an anonymous or local class in a static method reads a captured local named like a method it inherits, because a simple expression name never names a method (JLS 6.5.6.1)                                                                                                                           |
| `J07001` | `outer-field-named-like-an-inner-class-method`                      | near miss: an inner class reads an enclosing class's field named like one of its own methods                                                                                                                                                                                                                    |
| `J07001` | `anonymous-class-in-a-static-method-reads-its-inherited-members`    | near miss: an anonymous or local class created in a static method reads a field and calls a method it inherits, through its own instance (JLS 15.9.5, 8.1.3)                                                                                                                                                    |
| `J07001` | `qualified-creation-of-an-inner-class`                              | near miss: a static nested class of a generic class, and an inner class of that, create the generic class's inner class as `cache.new UpdateTask(...)`, which names it as a member of the qualifier's type (JLS 15.9.1, REQ-5741)                                                                               |
| `J07001` | `inherited-inner-class`                                             | near miss: a static nested class that extends its generic enclosing class names that class's inner class, which it inherits (JLS 8.5, 6.4.1)                                                                                                                                                                    |
| `J07002` | `new-inner-in-static-method`                                        | a static method creates an inner class with an unqualified `new`                                                                                                                                                                                                                                                |
| `J07002` | `new-inner-in-static-field-initializer`                             | a static field's initializer creates an inner class with an unqualified `new`                                                                                                                                                                                                                                   |
| `J07002` | `interface-member-class`                                            | near miss: a class nested in an interface is implicitly static                                                                                                                                                                                                                                                  |
| `J07002` | `annotation-member-class`                                           | near miss: a class nested in an annotation interface is implicitly static                                                                                                                                                                                                                                       |
| `J07002` | `qualified-creation-of-a-static-member-sharing-an-inner-class-name` | near miss: a static method creates `Other.Cleanup`, a static member of another class, while an enclosing class declares an inner `Cleanup`; the created type is resolved, never matched by its simple name                                                                                                      |
| `J07002` | `annotated-inner-class`                                             | a static method creates an inner class whose name is annotated, `new @A Inner()`; the message names the class without the annotation                                                                                                                                                                            |
| `J07003` | `unrelated-class`                                                   | `Other.this` names a class that doesn't enclose the expression                                                                                                                                                                                                                                                  |
| `J07003` | `unrelated-super`                                                   | `Other.super` names a class outside the lexical chain                                                                                                                                                                                                                                                           |
| `J07003` | `invalid-interface-super`                                           | a static method uses `I.super` with a direct superinterface, an enclosing interface or a local interface                                                                                                                                                                                                        |
| `J07003` | `enclosing-class`                                                   | near miss: `Outer.this` names the class that encloses the inner class                                                                                                                                                                                                                                           |
| `J07004` | `static-member-class`                                               | `o.new S()` creates a member class declared `static`                                                                                                                                                                                                                                                            |
| `J07004` | `implicitly-static-record`                                          | `o.new R()` creates a member record, which is implicitly static                                                                                                                                                                                                                                                 |
| `J07004` | `member-of-the-outer-type`                                          | near miss: `new Box().new Item()` creates the inner `Box.Item`, though the enclosing class declares a static `Item` of its own                                                                                                                                                                                  |
| `J07004` | `inner-member-class`                                                | near miss: `o.new Inner()` creates an inner member class                                                                                                                                                                                                                                                        |
| `J07005` | `abstract-superclass-method`                                        | `super.m()` calls a method the direct superclass declares `abstract`                                                                                                                                                                                                                                            |
| `J07005` | `binary-abstract-member`                                            | a super call selects an abstract method declared in a JDK class                                                                                                                                                                                                                                                 |
| `J07005` | `kotlin-delegation`                                                 | near miss: Kotlin source delegation supplies a concrete JVM implementation                                                                                                                                                                                                                                      |
| `J07005` | `lombok-delegation`                                                 | near miss: a delegate field supplies the selected method                                                                                                                                                                                                                                                        |
| `J07005` | `concrete-overload`                                                 | near miss: `super.with(f)` selects the concrete overload beside an abstract one                                                                                                                                                                                                                                 |
| `J07006` | `qualifier-extended-by-another-direct-supertype`                    | `Top.super.run()` in a class implementing `Top` and `Middle extends Top`                                                                                                                                                                                                                                        |
| `J07006` | `qualifier-names-a-direct-supertype-no-other-extends`               | near miss: `Top.super` and `Side.super` where neither interface extends the other                                                                                                                                                                                                                               |
| `J07006` | `qualifier-implemented-by-the-superclass`                           | `Top.super.run()` where the superclass also implements `Top`                                                                                                                                                                                                                                                    |
| `J07007` | `static-member-through-an-expression`                               | with `-Xlint:static`, a static field through `this` and through a creation, and a static method through a parameter                                                                                                                                                                                             |
| `J07007` | `static-member-through-its-type`                                    | near miss: the same members through their class, unqualified, and an instance field through a parameter                                                                                                                                                                                                         |
| `J07007` | `through-super-or-enum-constant`                                    | with `-Xlint:static`, a static field and method through `super` and `Sub.super`, and enum constants through `this` and a parameter; near miss: an enum constant through its enum and unqualified                                                                                                                |
| `J07007` | `suppressed-by-eclipse`                                             | with `-Xlint:static`, `@SuppressWarnings("static-access")` silences `J07007` while leaving unrelated enabled warnings (`J32002`), wrong case (`Static-Access`), and unsuppressed calls visible                                                                                                                  |
| `J07001` | `receiver-of-static-nested-class-constructor`                       | a static nested class's constructor declares `Outer Outer.this`                                                                                                                                                                                                                                                 |
| `J07001` | `enum-constant-argument`                                            | an enum constant's argument reads an instance field of its enum by its simple name, an enum constant's creation being a static context (JLS 8.9.3)                                                                                                                                                              |
| `J07001` | `type-variable-in-static-body-class-signature`                      | a class's type variable in the signature of a local class and an anonymous class in a static method, and of a local record, enum and interface, and a method's type variable in a local record's, enum's and interface's; near miss: a local and an anonymous class in an instance method read both (JLS 8.1.3) |
| `J07001` | `inner-superclass-across-static-method`                             | a local class in a static method of a subclass of `O` extends an inner class of `O`                                                                                                                                                                                                                             |
| `J07001` | `lombok-utility-class-members-are-static`                           | near miss: `@UtilityClass` makes its members static, so `Util.twice(2)` names a static method (REQ-1470)                                                                                                                                                                                                        |
| `J07001` | `type-variable-before-member`                                       | a static method of a class that inherits a member type of its type variable's name, and the `permits` clause of an interface two classes inside the one that declares both, name the type variable                                                                                                              |
| `J07001` | `member-type-shadows-type-variable`                                 | near miss: static members, a nested class and a nested interface name the member type a class declares with its type variable's name                                                                                                                                                                            |
| `J07001` | `doubly-nested-anonymous-class-in-static-method`                    | near miss: an anonymous class nested in an anonymous subclass of `Promise` created in a static method calls `Promise`'s instance method `channel()` through the enclosing instance                                                                                                                              |
| `J07001` | `generic-static-inner-type`                                         | an unparameterized inner class of a generic outer class referenced from a static context                                                                                                                                                                                                                        |
| `J07002` | `inner-superclass-without-enclosing-instance`                       | a top-level class with no constructor extends an inner class                                                                                                                                                                                                                                                    |
| `J07002` | `inner-superclass-explicit-constructor`                             | a top-level class's constructor that calls no other extends an inner class                                                                                                                                                                                                                                      |
| `J07002` | `inner-class-created-without-enclosing-instance`                    | an unrelated class creates an anonymous class of another class's inner class                                                                                                                                                                                                                                    |
| `J07002` | `inner-superclass-with-enclosing-instance`                          | near miss: a subclass of the outer class extends and creates its inner class, and a class passes the instance with `base.super()` or delegates with `this(...)`                                                                                                                                                 |
| `J07002` | `local-inner-superclass`                                            | extending an inner class of a local or enclosing class where no enclosing instance is in scope                                                                                                                                                                                                                  |
| `J07002` | `static-member-creation`                                            | `new Inner()` of a non-static member class inside a static method or static nested class without an enclosing instance                                                                                                                                                                                          |
| `J07004` | `anonymous-class-of-static-member-class`                            | `o.new S() {}` creates an anonymous class of a static member class                                                                                                                                                                                                                                              |
| `J07008` | `anonymous-class-of-member-interface`                               | `o.new I() {}` creates an anonymous class of a member interface                                                                                                                                                                                                                                                 |
| `J07008` | `unqualified-anonymous-class-of-member-interface`                   | near miss: the same class created unqualified, by its simple and its qualified name                                                                                                                                                                                                                             |
| `J07009` | `this-assigned`                                                     | `this = null`                                                                                                                                                                                                                                                                                                   |
| `J07009` | `qualified-this-assigned`                                           | `C.this = null`                                                                                                                                                                                                                                                                                                 |
| `J07009` | `parenthesized-this-assigned`                                       | `(this) = null`                                                                                                                                                                                                                                                                                                 |
| `J07009` | `field-of-this-assigned`                                            | near miss: fields reached through `this` and `C.this` are assigned and incremented                                                                                                                                                                                                                              |
| `J07010` | `top-level-class-constructor`                                       | a top-level class's constructor declares `C this`                                                                                                                                                                                                                                                               |
| `J07010` | `inner-class-constructor-receiver`                                  | near miss: inner, deeper inner and local classes' constructors declare their enclosing instance                                                                                                                                                                                                                 |
| `J07011` | `receiver-name-not-qualified-by-enclosing-class`                    | an inner class's constructor declares `Outer this`                                                                                                                                                                                                                                                              |
| `J07011` | `receiver-type-not-enclosing-class`                                 | an inner class's constructor declares `Inner Outer.this`                                                                                                                                                                                                                                                        |
| `J07011` | `receiver-qualified-by-own-class`                                   | an inner class's constructor declares `Outer Inner.this`                                                                                                                                                                                                                                                        |
| `J07011` | `receiver-of-the-enclosing-class`                                   | near miss: receivers name the enclosing class, simply or qualified                                                                                                                                                                                                                                              |
| `J07011` | `unresolved-receiver-type`                                          | an unresolved receiver type reports only the resolution error                                                                                                                                                                                                                                                   |
| `J07011` | `same-simple-name-from-class-file`                                  | a JDK class file names a different declaration with the same simple name                                                                                                                                                                                                                                        |
| `J07011` | `generic-constructor-receiver`                                      | a constructor names the enclosing class with a different type argument                                                                                                                                                                                                                                          |
| `J07012` | `qualifier-names-another-class`                                     | an inner class's method declares `Inner Outer.this`                                                                                                                                                                                                                                                             |
| `J07012` | `qualifier-names-the-method-class`                                  | near miss: methods' receivers are `this`, `Inner.this` and `Outer.Inner.this`                                                                                                                                                                                                                                   |
| `J07013` | `qualified-name-without-this`                                       | a parameter is named `next.next`                                                                                                                                                                                                                                                                                |
| `J07014` | `static-initializer-of-the-local-class`                             | a local class's static initializer creates the class                                                                                                                                                                                                                                                            |
| `J07014` | `static-method-of-the-local-class`                                  | a local class's static method creates the class                                                                                                                                                                                                                                                                 |
| `J07014` | `local-class-created-in-its-own-context`                            | near miss: local classes are created in the static or instance code that declares them, and from their own instance methods                                                                                                                                                                                     |
| `J07014` | `local-class-not-shadowed-by-private-superclass-member`             | an intervening subclass or anonymous class inherits an accessible member type `L` shadowing the local class (near miss), while an uninherited `private` superclass member `L` still resolves to the local class                                                                                                 |
| `J07015` | `static-nested-class-of-a-subclass-of-the-outer`                    | a static member class of a subclass of `O` extends an inner class of `O`                                                                                                                                                                                                                                        |
| `J07015` | `inner-superclass-from-inner-class`                                 | near miss: an inner member class of a subclass of `O` extends the inner class                                                                                                                                                                                                                                   |
| `J07016` | `static-method-of-anonymous-class`                                  | with `-Xlint:static`, an anonymous class's static method through a `var` holding the instance                                                                                                                                                                                                                   |
| `J07016` | `instance-method-of-anonymous-class`                                | near miss: the same call of an instance method                                                                                                                                                                                                                                                                  |
| `J07017` | `static-interface-method-through-a-parameter`                       | an interface's static method through a parameter of the interface's type                                                                                                                                                                                                                                        |
| `J07017` | `static-interface-method-through-the-interface`                     | near miss: the method through its interface and unqualified, a default method through an instance, and a class's static method through an instance                                                                                                                                                              |
| `J07018` | `wildcard-typed-parameter-qualifies-anonymous-class`                | `other.new Cell() {}` for a parameter `Box<?> other`                                                                                                                                                                                                                                                            |
| `J07018` | `denotable-qualifier-type`                                          | near miss: qualifiers of types `Box<String>` and `Box<List<?>>`, and `Box<?>` qualifying a creation without a class body                                                                                                                                                                                        |
| `J07018` | `captured-field-enclosing-type`                                     | an anonymous inner class creation qualified by a wildcard-typed field access whose captured enclosing type is non-denotable                                                                                                                                                                                     |
| `J07018` | `captured-call-enclosing-type`                                      | an anonymous inner class creation qualified by a method call returning a wildcard-parameterized outer type                                                                                                                                                                                                      |
| `J07018` | `captured-cast-enclosing-type`                                      | an anonymous inner class creation qualified by a cast or array access yielding a wildcard-parameterized outer type                                                                                                                                                                                              |
| `J07018` | `captured-inherited-enclosing-type`                                 | an anonymous inner class creation where the selected member superclass's substituted enclosing type is non-denotable                                                                                                                                                                                            |
| `J07019` | `method-overridden-by-another-direct-supertype`                     | `Plain.super.run()` where another direct superinterface `Faster` overrides `run`                                                                                                                                                                                                                                |
| `J07019` | `method-not-overridden-elsewhere`                                   | near miss: a method no other direct supertype overrides, and the overriding interface's own qualifier                                                                                                                                                                                                           |

## Failure paths

| Code     | Recovery                                                                   | `quickfix` code action             |
| -------- | -------------------------------------------------------------------------- | ---------------------------------- |
| `J07001` | resolve to the member or type and flag the static-context misuse           | add `static`, or supply a receiver |
| `J07002` | resolve the inner type best-effort and flag the missing enclosing instance | qualify with an `Outer` instance   |
| `J07003` | retain `this` typing and use an error type for invalid `Q.super`           | —                                  |
| `J07004` | drop the qualifier and instantiate the static class                        | rewrite to `new Outer.S`           |
| `J07005` | resolve through the declared signature; no poison type                     | —                                  |
| `J07006` | keep resolving the member through the qualified superinterface             | —                                  |
| `J07007` | keep the static member resolution; report the warning only                 | qualify with the declaring type    |
| `J07008` | keep typing the anonymous class creation; flag the illegal qualifier       | —                                  |
| `J07009` | flag the invalid assignment target and continue typing the expression      | —                                  |
| `J07010` | flag the receiver parameter and continue checking the constructor          | —                                  |
| `J07011` | flag the mismatched type or name and continue checking the constructor     | —                                  |
| `J07012` | flag the receiver qualifier and continue checking the method               | —                                  |
| `J07013` | consume the qualified parameter name and continue parsing parameters       | —                                  |
| `J07014` | keep typing the creation expression and flag the static-context violation  | —                                  |
| `J07015` | flag the class declaration or constructor sites and continue analysis      | —                                  |
| `J07016` | keep the static method resolution; report the warning only                 | —                                  |
| `J07017` | keep the interface method resolution and flag the expression receiver      | —                                  |
| `J07018` | keep typing the anonymous class creation and flag the wildcard qualifier   | —                                  |
| `J07019` | keep resolving the default method call and flag the skipped override       | —                                  |
