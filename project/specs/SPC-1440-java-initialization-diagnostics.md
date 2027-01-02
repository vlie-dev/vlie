---
id: SPC-1440
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-6871,
    REQ-5456,
    REQ-5457,
    REQ-5626,
    REQ-5158,
    REQ-5159,
    REQ-5150,
    REQ-6849,
    REQ-5151,
    REQ-5152,
    REQ-5153,
    REQ-5154,
    REQ-5155,
    REQ-5156,
    REQ-5157,
    REQ-9752,
    REQ-6832,
  ]
---

# Java initialization and construction diagnostics (theme 24)

## Status

- **Implemented codes**: 15 (`J24001`–`J24015`) — 11 `Error` diagnostics
  (`J24001`–`J24009`, `J24013`, `J24014`) and 4 `Warning` diagnostics
  (`J24010` lint `missing-explicit-ctor`, `J24011` lint `this-escape`,
  `J24012` and `J24015` lint `-XDuseBeforeDeclarationWarning`).
- **Emitting crates**:
- `vlie-analysis-declarations-java` (`construction.rs`): `J24002`,
  `J24005`–`J24009`, `J24014`.
- `vlie-analysis-modules` (`module_graph/warnings.rs`): `J24010`.
- `vlie-analysis-hir-java` (`java/this_escape/`): `J24011`.
- `vlie-analysis-hir-java` (`java/construction.rs`): `J24001`–`J24004`,
  `J24012`, `J24013`, `J24015`.

## Scope

Theme `24` covers Java field-initializer ordering, enum initialization,
and constructor-prologue rules under JDK 25 flexible constructor bodies
(JEP 513) across 15 implemented codes (`J24001` through `J24015`):
illegal forward/self field references (`J24001`, `J24012`, `J24015`),
early construction-context reads, assignments, and returns (`J24002`,
`J24003`, `J24006`), recursive `this(...)` chains (`J24004`), misplaced,
nested, redundant, or illegal `super(...)`/`this(...)` calls (`J24005`,
`J24007`–`J24009`, `J24014`), default constructors exported as module
API (`J24010`), possible `this` escape (`J24011`), and enum
instance-initialization references to static fields (`J24013`).

## Boundary

- **Stage split (all in `vlie-analysis`)**: Theme `24`'s initialization
  and construction checks run as semantic visitors, or as HIR file
  checks where they read a resolution (`J24001`, `J24002`, `J24003`,
  `J24004`, `J24011`–`J24013`, `J24015`), in `vlie-analysis` because
  they inspect class-wide facts (field declaration order, constructor
  prologue structure, constructor `this(...)` delegation graphs, and
  enum constructor rules) that span a class body rather than a single
  function's control-flow graph.
- `vlie-analysis-declarations-java/src/construction.rs`: emits
  `J24005`–`J24009`, `J24014` (`SuperCallInObjectCheck`), and `J24002`
  for `this` and `super` uses; no flow-stage or resolution-stage
  detection emits these codes.
- `module_graph/warnings.rs` (`module_diagnostics`): emits `J24010`,
  which reads the file's module descriptor and its `exports`.
- `hir/java/construction.rs` (`IllegalFieldReferenceCheck`,
  `EarlyInstanceMemberUseCheck`, `RecursiveConstructorCheck`,
  `IllegalEnumStaticReferenceCheck`, HIR-analysis file checks): emit
  `J24001` for illegal reads of fields in their class's initialization
  context, `J24012` and `J24015` for qualified forward and
  self-reference warnings in that same context, and `J24002` for a name,
  call, or inner-class creation in a constructor's early construction
  context that resolves to an instance member of the class under
  construction. `J24004` walks the selected constructor-delegation
  graph. `J24003` reads the assigned instance field's declaration and
  requires an initializer. `J24013` checks static nonconstant enum
  fields by resolved member identity.
- `hir/java/this_escape/` (`ThisEscapeCheck`, a HIR-analysis file
  check): emits `J24011`, following calls across the bodies of a
  top-level class using resolved callees from inference.
- **Severities and lint categories**:
- `Error`: `J24001`–`J24009`, `J24013`, `J24014`.
- `Warning` (all off by default): `J24010` (`missing-explicit-ctor`),
  `J24011` (`this-escape`), and `J24012` and `J24015`
  (`-XDuseBeforeDeclarationWarning`, javac's hidden option).
- **Constructor prologue** comprises the statements before an explicit
  `this(...)` or `super(...)` invocation. The early construction context
  includes both the prologue and the invocation's arguments (JLS
  8.8.7.1). The same instance-use checks apply to both.

## Behaviour

| Code     | Name                                      | Level     | Emitting module (`vlie-analysis`)                                                 | javac ref                                                                           |
| -------- | ----------------------------------------- | --------- | --------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| `J24001` | `IllegalFieldReference`                   | `Error`   | `hir/java/construction.rs`                                                        | `compiler.err.illegal.forward.ref`, `compiler.err.illegal.self.ref`                 |
| `J24002` | `ReferenceBeforeConstructorCalled`        | `Error`   | `vlie-analysis-declarations-java/src/construction.rs`, `hir/java/construction.rs` | `compiler.err.cant.ref.before.ctor.called`                                          |
| `J24003` | `AssignInitializedFieldBeforeConstructor` | `Error`   | `vlie-analysis-hir-java/src/java/construction.rs`                                 | `compiler.err.cant.assign.initialized.before.ctor.called`                           |
| `J24004` | `RecursiveConstructorInvocation`          | `Error`   | `hir/java/construction.rs`                                                        | `compiler.err.recursive.ctor.invocation`                                            |
| `J24005` | `SuperCallInEnumConstructor`              | `Error`   | `vlie-analysis-declarations-java/src/construction.rs`                             | `compiler.err.call.to.super.not.allowed.in.enum.ctor`                               |
| `J24006` | `ReturnBeforeConstructorInvocation`       | `Error`   | `vlie-analysis-declarations-java/src/construction.rs`                             | `compiler.err.return.before.superclass.initialized`                                 |
| `J24007` | `ConstructorCallOutsideConstructor`       | `Error`   | `vlie-analysis-declarations-java/src/construction.rs`                             | `compiler.err.call.must.only.appear.in.ctor`                                        |
| `J24008` | `ConstructorCallNotAllowedHere`           | `Error`   | `vlie-analysis-declarations-java/src/construction.rs`                             | `compiler.err.ctor.calls.not.allowed.here`                                          |
| `J24009` | `RedundantConstructorInvocation`          | `Error`   | `vlie-analysis-declarations-java/src/construction.rs`                             | `compiler.err.redundant.superclass.init`                                            |
| `J24010` | `MissingExplicitConstructor`              | `Warning` | `module_graph/warnings.rs`                                                        | `compiler.warn.missing-explicit-ctor`                                               |
| `J24011` | `PossibleThisEscape`                      | `Warning` | `hir/java/this_escape/`                                                           | `compiler.warn.possible.this.escape`, `compiler.warn.possible.this.escape.location` |
| `J24012` | `QualifiedForwardReference`               | `Warning` | `hir/java/construction.rs`                                                        | `compiler.warn.forward.ref`                                                         |
| `J24015` | `QualifiedSelfReference`                  | `Warning` | `hir/java/construction.rs`                                                        | `compiler.warn.self.ref`                                                            |
| `J24013` | `IllegalEnumStaticReference`              | `Error`   | `hir/java/construction.rs`                                                        | `compiler.err.illegal.enum.static.ref`                                              |
| `J24014` | `SuperCallInObject`                       | `Error`   | `vlie-analysis-declarations-java/src/construction.rs`                             | `compiler.err.no.superclass`                                                        |

### The constructor prologue

A statement in a constructor's prologue—or an argument of the explicit
`this(...)` / `super(...)` invocation itself (early construction
context, JLS 8.8.7, 8.8.7.1)—that uses the instance under construction
in any way other than assigning one of its fields with no initializer,
or that contains a `return`, is an `Error` (REQ-9752). Uses include
`this` and `super` expressions, qualified `this` of the class under
construction, unqualified instance field reads, unqualified instance
method calls, and unqualified creations of the class's inner classes
(decided by resolution, not bare name, so parameters/locals shadowing
fields, static members, static overloads selected per JLS 15.12.3,
REQ-6871, enclosing `Outer.this`, and static nested classes are valid).
Instance reads report `J24002`, assignments to initialized fields report
`J24003`, and `return` before the invocation reports `J24006`. The
shared `early_construction_context` includes local class declarations in
the prologue, so enclosing-instance analysis skips the inaccessible
instance when linking those classes. Constructor-prologue expression
checks do not descend into local or anonymous class bodies.

### J24001 IllegalFieldReference

A field initializer or initializer block reading a field declared later
in the same class and in the same static or instance initialization
context fires `J24001`. A field initializer reading its own field also
fires it. `IllegalFieldReferenceCheck` reads resolved field identities
from HIR inference and compares declaration order in the containing
class, including interfaces, records, local and anonymous classes
(REQ-5150, JLS 8.3.3). Simple assignment targets are exempt, as are
reads resolved to locals or fields of other classes. Compound
assignments read their targets. A lambda belongs to its enclosing
initializer. Annotations on declarations within that initializer,
including local variables and lambda parameters, are checked in its
initialization context. A nested class declaration, including its
annotations, has its own context.

Ordinary qualified reads are permitted. A static non-constant field of
an enum, including an enum constant, also fires `J24001` when read by
qualified name before or in its own initializer. Enum constants run
before the enum's other static initializers; the constant-variable
exception uses `field_constant` (REQ-6849, JLS 8.9.2).

- Level: `Error` | Stage: HIR analysis (`vlie-analysis`)
- javac ref: `compiler.err.illegal.forward.ref`,
  `compiler.err.illegal.self.ref`
- Message:
  `"Illegal forward reference to 'y' — it is read before its declaration in the same initializer scope. Reorder the declarations."`

### J24002 ReferenceBeforeConstructorCalled

A `this`, `super` (including `SuperInterface.super` for a direct or
local superinterface), qualified `this` of the class under construction,
unqualified instance field read, instance method call, unqualified named
or anonymous inner-class creation, or target-attributed inner
constructor reference (`OwnInner::new`, including non-static member
classes of a local superclass) in a constructor's prologue, explicit
constructor invocation qualifier, or actual arguments fires `J24002`
(REQ-5151, REQ-9752, REQ-6871, JLS 8.8.7.1, 15.9.2, 15.13.1). Decided
from statement order and resolution rather than a CFG fact. Block-local
classes shadowing an inner class name, implicitly `static` member
classes of an interface, constructor references that fail target-type
attribution, and unqualified references to private members of an
enclosing instance or superclass do not read the instance under
construction (JLS 8.2).

- Level: `Error` | Stage: semantic analysis and HIR analysis
  (`vlie-analysis`)
- javac ref: `compiler.err.cant.ref.before.ctor.called`
- Message:
  `"'n' may only be referenced after an explicit constructor invocation. Move the read after the 'super'/'this' call."`

### J24003 AssignInitializedFieldBeforeConstructor

A simple assignment in an early construction context to an instance
field of the class being constructed that already carries a field
initializer fires `J24003` (REQ-5152, REQ-9752, JLS 8.8.7.1). The HIR
check resolves the assignment target, including an explicit receiver of
`this`, and reads the field's declaration. Local variables, parameters,
static fields, and another instance's fields do not match. Bare compound
writes and writes to inherited fields read the instance and report
`J24002`; a `this`-qualified compound write reports the read at `this`
and the initialized-field assignment at the selection.

- Level: `Error` | Stage: HIR analysis (`vlie-analysis-hir-java`)
- javac ref: `compiler.err.cant.assign.initialized.before.ctor.called`
- Message:
  `"Assignment to the initialized field 'n' may only appear after an explicit constructor invocation. Move it after 'super'/'this'."`

### J24004 RecursiveConstructorInvocation

Walking the constructor-delegation graph (edges to the overload selected
by each resolved `this(...)`, including in local classes, enums and
records) in declaration order fires `J24004` once per cycle, at the
`this(...)` that reaches a constructor already on the current walk path
(REQ-5153, JLS 8.8.7); settled constructors are not re-reported on later
walks.

- Level: `Error` | Stage: HIR analysis (`vlie-analysis-hir-java`)
- javac ref: `compiler.err.recursive.ctor.invocation`
- Message:
  `"Recursive constructor invocation — the 'this(...)' chain forms a cycle. Break the cycle so one constructor does not delegate back to itself."`

### J24005 SuperCallInEnumConstructor

An explicit `super(...)` invocation inside an enum constructor fires
`J24005` (REQ-5154, JLS 8.9.2); purely structural with no CFG
consultation.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.call.to.super.not.allowed.in.enum.ctor`
- Message:
  `"'super(...)' is not allowed in an enum constructor — the enum superclass is implicit. Remove it."`

### J24006 ReturnBeforeConstructorInvocation

A `return` statement appearing in a constructor prologue before the
explicit `this(...)` or `super(...)` invocation fires `J24006`
(REQ-9752, JLS 8.8.7.1). A `return` inside a lambda body in the prologue
ends the lambda and is valid.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.return.before.superclass.initialized`
- Message:
  `"'return' isn't allowed before the explicit constructor invocation. Move it after 'this(...)' or 'super(...)'."`

### J24007 ConstructorCallOutsideConstructor

An explicit `this(...)` or `super(...)` invocation outside a constructor
body (in a method, initializer, or lambda) fires `J24007` over the whole
invocation, spanning the `(` where javac reports it (REQ-5155, JLS
8.8.7.1). A call with explicit type arguments through `this.` or
`super.` is a method call, not a constructor invocation.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.call.must.only.appear.in.ctor`
- Message:
  `"'super(...)' may only appear in a constructor. Move the call into a constructor, or call a method."`

### J24008 ConstructorCallNotAllowedHere

An explicit constructor invocation inside a constructor that is not a
direct top-level statement of the constructor body (such as nested
inside an `if`, loop, or block) fires `J24008` over the whole invocation
(REQ-5156, JLS 8.8.7).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.ctor.calls.not.allowed.here`
- Message:
  `"'this(...)' must be a statement of the constructor body itself, not nested in another statement. Move it out."`

### J24009 RedundantConstructorInvocation

A second top-level explicit constructor invocation in the same
constructor fires `J24009` at the second invocation (REQ-5157, JLS
8.8.7).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.redundant.superclass.init`
- Message:
  `"This constructor already invokes another constructor. Keep one 'this(...)' or 'super(...)' call."`

### J24010 MissingExplicitConstructor

A class declaring no constructor in a package unconditionally exported
(no `to` clause) by its named module's descriptor for that source root
(REQ-2856) fires `J24010` at its `class` keyword when it and every
enclosing class are `public`, `protected`, or interface members, because
its default constructor (JLS 8.8.9) becomes module API (REQ-5158).
Abstract and final classes count; enums, records, local classes,
qualified exports, and `opens` directives do not.

- Level: `Warning` | Lint: `missing-explicit-ctor` (default off) |
  Stage: module analysis (`vlie-analysis`, `module_graph/warnings.rs`)
- javac ref: `compiler.warn.missing-explicit-ctor`
- Message:
  `"Class 'Out' in exported package 'q' declares no constructor, so its default constructor is API of module 'm'. Declare the constructor explicitly."`

### J24011 PossibleThisEscape

A constructor, instance field initializer, or instance initializer block
of a class that a subclass in another compilation unit can extend fires
`J24011` when it hands the object under construction to code that
subclass can supply (REQ-5159). Checked when the class is neither
`final` nor `sealed`, it and every enclosing class are `public` or
interface members, and its package is in the unnamed module or exported
by its source root's module descriptor. Analysis units are each
`public`/`protected` constructor (or implicit default constructor) and
each instance field initializer and instance initializer block run on
explicit or implicit `super(...)`, directly or through `this(...)`
chains; `@SuppressWarnings("this-escape")` on a constructor or
initializer suppresses leaks whose stack passes through it.

Within the top-level class scope, Vlie runs a single-pass iterative
abstract evaluator over an explicit worklist and call stack (`SPC-0200`,
`REQ-9889`) that tracks `(TypeId, Indirection)` references (`DIRECT`,
`OUTER`, and `INDIRECT`) in evaluation order across branches, `switch`
statements and expressions (`yield`, skipping case labels and pattern
guards), `try` clauses, and loops iterated to fixed-point convergence
(including `for` initializers); later reassignments do not clear a local
reference. It follows `private`, `static`, and `final` methods, methods
of non-externally-extensible classes, in-scope constructors (`this(...)`
and `new`), instance field initializers and instance initializer blocks,
member/local/anonymous class creations (using the explicit outer
qualifier's type for `outer.new Inner()`, the constructed type for
implicit outer capture, concrete override dispatch via
`vlie_inference_bodies::overridden_methods` for single-type in-scope
receivers, and non-public outer filtering), deferred lambdas and method
references (producing `INDIRECT` references when their body or target
would leak or return a tracked reference), return values of followed
methods, arrays (`ArrayInit`, `ArrayNew`, indexing, enhanced `for`, and
array `clone()`), iterable enhanced `for` (propagating the result of
`iterator()` to `hasNext()` and `next()`, with each operation reporting
at the written iterable), `throw` expressions, and `super` calls and
references (`super.m()`, `I.super.m()`, `C.super.m()` on the current
class, and `super::m`); `super(...)` runs the class's own instance
initializers without entering the superclass constructor. For a
qualified superclass constructor invocation `outer.super(...)`,
initializer analysis uses the references produced by evaluating the
enclosing expression, as javac does. An inner class's enclosing
`Outer.super` method qualifier is not treated as an outer-`this`
reference. A leak is an instance call on a tracked reference declared
outside scope (except `final` methods of `java.lang.Object`) or
overridable, passing a tracked reference to an out-of-scope or
overridable method/constructor (excluding pure `OUTER` references of
non-public, local, or anonymous classes), or throwing a tracked
reference. Initializer frames are trimmed after suppression checks,
warnings are ordered from innermost leak backwards, redundant suffix
chains are removed, and each unit reports at most once with a related
location per followed call.

- Level: `Warning` | Lint: `this-escape` (default off) | Stage: HIR
  analysis (`vlie-analysis`, `hir/java/this_escape/`)
- javac ref: `compiler.warn.possible.this.escape`,
  `compiler.warn.possible.this.escape.location`
- Message:
  `"This can hand 'this' to code a subclass supplies before the subclass is initialized. During construction call only private, static or final methods, and pass 'this' out once it is done."`

### J24012 QualifiedForwardReference

A field is read through a qualified selection by an initializer of its
own class and initialization kind that runs before its declaration,
which javac reports only under a hidden option (`REQ-5456`, `REQ-6809`).
The same resolved initializer-order decision checks type receivers,
value receivers, and `this`, with simple assignment targets exempt even
when parenthesized. Each local or anonymous class has its own
initializer context. A qualified reference that is an illegal enum
forward reference reports `J24001` instead.

- Level: `Warning` | Lint: `-XDuseBeforeDeclarationWarning` (default
  off) | Stage: HIR analysis (`vlie-analysis`)
- javac ref: `compiler.warn.forward.ref`
- Message:
  `"'{0}' is read through a qualified name by an initializer that runs before its declaration, so it still has its default value here. Reorder the declarations, or read it later."`

### J24015 QualifiedSelfReference

A field is read through a qualified name by its own initializer, which
javac reports only under a hidden option (`REQ-5456`, `REQ-6809`).

- Level: `Warning` | Lint: `-XDuseBeforeDeclarationWarning` (default
  off) | Stage: HIR analysis (`vlie-analysis`)
- javac ref: `compiler.warn.self.ref`
- Message:
  `"'{0}' is read through a qualified name by its own initializer, so it still has its default value here. Remove the read."`

### J24013 IllegalEnumStaticReference

An enum's constructor, instance initializer block, instance field
initializer, or constant class body initializer referencing a
non-constant `static` field of the enum (including enum constants) by
simple name or qualified selection fires `J24013` (REQ-5457, JLS 8.9.2).
Both reads and writes count. The check reads resolved field identities,
so a shadowing declaration affects only the references in its own scope.
Methods, nested classes, and anonymous classes run later and are exempt;
lambda bodies count; shadowing locals, parameters, and pattern bindings
take precedence. The shared `field_constant` evaluator classifies each
declared static field by its owner and member index (JLS 4.12.4, 15.29).
Only a `final` primitive or `String` field initialized with a constant
expression is exempt, including when its value comes from another
constant variable. Qualified constant expressions resolve their type
names in the enclosing body and class scopes. Enums declared inside
bodies or local classes use the same test.

- Level: `Error` | Stage: HIR analysis (`vlie-analysis`)
- javac ref: `compiler.err.illegal.enum.static.ref`
- Message:
  `"'{0}' is a static field of this enum, and it is read while the enum's constants are still being created, before it has its value. Read it after initialization, or make it a constant."`

### J24014 SuperCallInObject

A constructor of top-level `java.lang.Object` declared in source that
calls `super(...)` fires `J24014` at `super` when the file represents
the platform's `java.lang.Object`—either belonging to module `java.base`
(under its descriptor or `--patch-module`) or compiled below Java 9
without a module system (REQ-5626). In the unnamed module on Java 9+,
javac reports `J25016` instead.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`,
  `SuperCallInObjectCheck`)
- javac ref: `compiler.err.no.superclass`
- Message:
  `"'java.lang.Object' has no superclass, so its constructor can't call 'super(...)'. Remove the call."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                               | What the fixture shows                                                                                                                                                                                                                                                                                                       |
| -------- | ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J24001` | `forward-reference`                                     | a field or block initializer reads by simple name a field declared later in the same initialization context                                                                                                                                                                                                                  |
| `J24001` | `self-reference`                                        | a field initializer reads the field it initializes                                                                                                                                                                                                                                                                           |
| `J24001` | `backward-reference`                                    | near miss: a field initializer reads a field declared earlier                                                                                                                                                                                                                                                                |
| `J24001` | `qualified-forward-reference`                           | near miss: a field initializer reads a later field through `this.`                                                                                                                                                                                                                                                           |
| `J24001` | `reference-in-anonymous-class-body`                     | near miss: a method of an anonymous class created in an initializer reads a later field                                                                                                                                                                                                                                      |
| `J24001` | `enum-constant-argument-reads-later-field`              | enum constants' arguments read a later static field and a later constant variable by their simple names                                                                                                                                                                                                                      |
| `J24001` | `enum-constant-argument-reads-later-field-qualified`    | an enum constant's argument reads a later static field that isn't a constant variable through the enum's name                                                                                                                                                                                                                |
| `J24001` | `enum-constant-argument-reads-earlier-or-constant`      | near miss: constants' arguments read an earlier constant, a later constant variable through the enum's name, a static method, and a later field from a method of a constant's class body                                                                                                                                     |
| `J24001` | `field-init-lambda-param-shadows-field`                 | near miss: a field initializer's lambda reads its parameter `target` and its local `local`, named like fields declared after it                                                                                                                                                                                              |
| `J24001` | `initializer-scope-exemptions`                          | near miss: qualified reads, simple assignment targets, earlier fields, local shadowing, and static reads in instance initialization are allowed                                                                                                                                                                              |
| `J24001` | `nested-declaration-annotations`                        | near miss: annotations on local and anonymous-class member types can refer to later constant fields                                                                                                                                                                                                                          |
| `J24002` | `field-read-before-super`                               | a constructor reads an instance field by simple name before `super()`                                                                                                                                                                                                                                                        |
| `J24002` | `field-read-before-this-call`                           | a constructor reads an instance field by simple name before `this(...)`                                                                                                                                                                                                                                                      |
| `J24002` | `static-overload-of-an-instance-method`                 | near miss: `this(canonicalName(..), ..)` selecting the static `canonicalName(String)` beside an instance `canonicalName()` (JLS 15.12.3, REQ-6871)                                                                                                                                                                           |
| `J24002` | `blank-final-field-read-in-prologue`                    | a constructor reads a blank `final` field before `this()` and before `super()`, which is `J24002` and not `J21001`                                                                                                                                                                                                           |
| `J24002` | `read-after-super`                                      | near miss: the read comes after `super()`                                                                                                                                                                                                                                                                                    |
| `J24003` | `qualified-assignment-before-super`                     | a constructor assigns an initialized field through `this.` before `super()`                                                                                                                                                                                                                                                  |
| `J24003` | `simple-name-assignment-before-super`                   | a constructor assigns an initialized field by simple name before `super()`                                                                                                                                                                                                                                                   |
| `J24003` | `assignment-before-this-call`                           | a constructor assigns an initialized field before `this(...)`                                                                                                                                                                                                                                                                |
| `J24003` | `field-without-initializer`                             | near miss: the prologue assigns a field that has no initializer                                                                                                                                                                                                                                                              |
| `J24003` | `assignment-after-super`                                | near miss: the assignment comes after `super()`                                                                                                                                                                                                                                                                              |
| `J24003` | `assignment-to-other-binding-before-super`              | near miss: the prologue writes a local, parameter, another instance's field or a field inside a local class                                                                                                                                                                                                                  |
| `J24004` | `self-invocation`                                       | a constructor calls `this()` on itself                                                                                                                                                                                                                                                                                       |
| `J24004` | `two-constructor-cycle`                                 | two constructors call each other through `this(...)`                                                                                                                                                                                                                                                                         |
| `J24004` | `three-constructor-cycle`                               | three constructors form a `this(...)` cycle                                                                                                                                                                                                                                                                                  |
| `J24004` | `delegation-without-cycle`                              | near miss: a `this()` chain ends at a constructor that delegates to no other                                                                                                                                                                                                                                                 |
| `J24005` | `explicit-super-call`                                   | an enum constructor calls `super()`                                                                                                                                                                                                                                                                                          |
| `J24005` | `enum-constructor-without-super`                        | near miss: an enum constructor with no explicit constructor invocation                                                                                                                                                                                                                                                       |
| `J24002` | `instance-method-call-in-prologue`                      | a constructor calls an instance method by simple name before `super()`                                                                                                                                                                                                                                                       |
| `J24002` | `this-in-prologue`                                      | a constructor uses `this` before `super()`                                                                                                                                                                                                                                                                                   |
| `J24002` | `field-assignment-and-static-call-in-prologue`          | near miss: the prologue assigns `this.x` and calls a static method                                                                                                                                                                                                                                                           |
| `J24002` | `qualified-this-of-class-under-construction`            | `Built.this` in the prologue of a `Built` constructor                                                                                                                                                                                                                                                                        |
| `J24002` | `inner-class-creation`                                  | `new Inner()` of the class's own inner class in the prologue                                                                                                                                                                                                                                                                 |
| `J24002` | `superinterface-and-inner-references`                   | superinterface `I.super` calls, inner constructor references, and local superclass inner creations in a constructor prologue, with shadowing local and static interface member near misses                                                                                                                                   |
| `J24002` | `field-in-invocation-arguments`                         | `super(count)` and `this(count + 1)` read an instance field in the invocation's arguments                                                                                                                                                                                                                                    |
| `J24002` | `qualified-super-invocation`                            | instance reads in the qualifier and actual arguments of a qualified superclass invocation                                                                                                                                                                                                                                    |
| `J24002` | `record-constructor-delegation`                         | non-canonical record constructors read their own instance before delegating                                                                                                                                                                                                                                                  |
| `J24002` | `inherited-instance-method`                             | the prologue calls an instance method the class inherits                                                                                                                                                                                                                                                                     |
| `J24002` | `local-named-like-field`                                | near miss: a parameter and a local named like a field, a static method and a static nested class, in the prologue and the invocation's arguments                                                                                                                                                                             |
| `J24002` | `enclosing-instance`                                    | near miss: an inner class's constructor reads `Outer.this` and a field through it in the prologue and passes `Outer.this` to `super(...)` (JLS 15.8.4)                                                                                                                                                                       |
| `J24006` | `return-in-prologue`                                    | a constructor returns before `super()`                                                                                                                                                                                                                                                                                       |
| `J24006` | `return-in-lambda-in-prologue`                          | near miss: a lambda in the prologue returns                                                                                                                                                                                                                                                                                  |
| `J24007` | `super-call-in-a-method`                                | a method calls `super()`                                                                                                                                                                                                                                                                                                     |
| `J24007` | `this-call-in-a-method`                                 | a method calls `this()`                                                                                                                                                                                                                                                                                                      |
| `J24007` | `method-call-with-type-arguments-through-this-or-super` | near miss: `this.<String>id("a")` and `super.<Integer>pick(1)` are method calls                                                                                                                                                                                                                                              |
| `J24008` | `call-inside-an-if`                                     | a constructor calls `this(1)` inside an `if`                                                                                                                                                                                                                                                                                 |
| `J24008` | `call-inside-a-nested-block`                            | a constructor calls `this(2)` inside a nested block                                                                                                                                                                                                                                                                          |
| `J24008` | `call-is-a-top-level-statement`                         | near miss: `this(n)` follows a local declaration at the top level of the body                                                                                                                                                                                                                                                |
| `J24008` | `explicit-type-arguments`                               | near miss: `<String>this("x")`, `<String>super("x")` and `g.<String>super("x")`                                                                                                                                                                                                                                              |
| `J24009` | `second-this-call`                                      | a constructor calls `this(1)` and then `this(2)`                                                                                                                                                                                                                                                                             |
| `J24009` | `second-super-call`                                     | a constructor calls `super()` twice                                                                                                                                                                                                                                                                                          |
| `J24009` | `single-invocation`                                     | near miss: each constructor makes one invocation, followed by other statements                                                                                                                                                                                                                                               |
| `J24010` | `visible-class-in-exported-package-without-constructor` | with `-Xlint:missing-explicit-ctor`, a public class, a public inner class, protected and abstract nested classes and an interface's member class of an exported package                                                                                                                                                      |
| `J24010` | `constructor-declared-or-not-visible`                   | near miss: a declared constructor, private and package-private nested classes, an enum, a record, a local class and a public member of a package-private class                                                                                                                                                               |
| `J24010` | `package-not-exported-to-everyone`                      | near miss: a public class of a package exported only `to` another module                                                                                                                                                                                                                                                     |
| `J24010` | `test-descriptor-exports-package`                       | a test root's own descriptor of the main module exports the package of a public class with no constructor                                                                                                                                                                                                                    |
| `J24010` | `test-descriptor-opens-package`                         | near miss: the main descriptor exports the package, and the test root's own descriptor only opens it (REQ-2856)                                                                                                                                                                                                              |
| `J24011` | `overridable-method-call`                               | with `-Xlint:this-escape`, public and protected constructors call an overridable method of the class, an abstract method and an inherited interface default method                                                                                                                                                           |
| `J24011` | `method-declared-outside-on-this`                       | constructors call a final method of a superclass in another file, `super.toString()` and `hashCode()`                                                                                                                                                                                                                        |
| `J24011` | `this-passed-out`                                       | `this`, a local holding it, a cast and a conditional of it, `this::run` and a lambda calling an overridable method are passed to methods and a constructor declared outside the top-level class, a sibling top-level class included                                                                                          |
| `J24011` | `leak-through-followed-call`                            | the leak is reached through a private method, a final method, a static method taking `this` and `this(...)` into a private constructor, with a related location per followed call                                                                                                                                            |
| `J24012` | `static-field-read-before-its-declaration`              | with `-XDuseBeforeDeclarationWarning`, `C.second` in the initializer of a static field declared before `second`                                                                                                                                                                                                              |
| `J24015` | `static-field-read-in-its-own-initializer`              | `C.own` in `own`'s own initializer                                                                                                                                                                                                                                                                                           |
| `J24012` | `instance-field-read-through-this`                      | `this.height` in an instance field's initializer before `height`                                                                                                                                                                                                                                                             |
| `J24012` | `static-initializer-reads-a-later-field`                | a static initializer block reads `C.later`, declared after it                                                                                                                                                                                                                                                                |
| `J24012` | `lambda-in-an-initializer`                              | a lambda in a static field's initializer reads `C.later`                                                                                                                                                                                                                                                                     |
| `J24012` | `field-declared-before-or-assigned`                     | near miss: reads of earlier fields, a static field from an instance initializer, a simple assignment and an anonymous class body                                                                                                                                                                                             |
| `J24012` | `compiler-argument`                                     | the compilation passes `-XDuseBeforeDeclarationWarning` as a compiler argument, with no configuration, and a static field reads a later one (REQ-6809)                                                                                                                                                                       |
| `J24012` | `no-compiler-argument`                                  | near miss: the same read in a compilation that passes another hidden option                                                                                                                                                                                                                                                  |
| `J24013` | `constant-body-reads-a-constant`                        | a constant's class body's initializer reads a later constant                                                                                                                                                                                                                                                                 |
| `J24013` | `constructor-reads-a-static-field`                      | the constructor increments or assigns a static field, reads it outside a shadowing declaration's scope, or selects it through a type or value receiver                                                                                                                                                                       |
| `J24013` | `constructor-reads-a-non-constant-final-field`          | the constructor reads `static final` fields whose initializers are not constant expressions                                                                                                                                                                                                                                  |
| `J24013` | `instance-field-initializer-reads-a-static-field`       | an instance field's initializer reads a static field                                                                                                                                                                                                                                                                         |
| `J24013` | `lambda-in-an-instance-initializer`                     | a lambda in an instance initializer reads a constant                                                                                                                                                                                                                                                                         |
| `J24013` | `constants-and-later-code`                              | near miss: constant variables, a shadowing local, and reads in methods, a static initializer, a nested class and an anonymous class                                                                                                                                                                                          |
| `J24013` | `enum-ctor-param-shadows-static-field`                  | near miss: an enum constructor reads its parameter `size`, named like a static field of the enum                                                                                                                                                                                                                             |
| `J24014` | `super-call-in-patched-java-base-object`                | `java/lang/Object.java` patched into `java.base` calls `super()`                                                                                                                                                                                                                                                             |
| `J24014` | `super-call-in-object-below-release-9`                  | `java/lang/Object.java` at release 8 calls `super()`                                                                                                                                                                                                                                                                         |
| `J24014` | `object-outside-java-base`                              | near miss: an unpatched `java.lang.Object` calls `super()` in the unnamed module, which is `J25016` alone                                                                                                                                                                                                                    |
| `J24014` | `object-constructor-without-super-call`                 | near miss: the patched `java.lang.Object`'s constructor delegates with `this(0)`                                                                                                                                                                                                                                             |
| `J24014` | `class-named-object-in-another-package`                 | near miss: `p.Object` calls `super()`                                                                                                                                                                                                                                                                                        |
| `J24011` | `field-initializer`                                     | each instance field initializer reports on its own, through two constructors, the default constructor and `this(...)` into a private constructor                                                                                                                                                                             |
| `J24011` | `one-per-unit-first-in-source`                          | a constructor with three leaks reports the first, and one whose helper leaks later in the source reports its own earlier leak                                                                                                                                                                                                |
| `J24011` | `class-or-constructor-not-reachable-from-a-subclass`    | near miss: a final class, a package-private class, a protected or sealed nested class, an enum, a record, and package-private and private constructors                                                                                                                                                                       |
| `J24011` | `use-that-cannot-reach-a-subclass`                      | near miss: private, final and static calls, storing and concatenating `this`, `getClass()`, a call on another instance, `super(...)`, `this()` into a public constructor, a lambda and an anonymous class created, a harmless method reference, `Outer.this` from an inner class and a public method of a private base class |
| `J24011` | `suppressed`                                            | near miss: `@SuppressWarnings("this-escape")` on a constructor, which also silences the initializers only it runs, also when a prologue precedes the `this()` reaching it, on a field and on a class                                                                                                                         |
| `J24011` | `package-not-exported`                                  | near miss: a public class in a package its named module doesn't export                                                                                                                                                                                                                                                       |
| `J24011` | `local-assigned-before-use`                             | a local passed out after an `if` that assigns it `this`, in an `else if` after the assigning branch, in a later catch clause, after a reassignment of another value and, in a `for` and a `while` loop and in a `for` statement's init, before the assignment that a later pass makes                                        |
| `J24011` | `enhanced-for-on-this`                                  | the constructor iterates over itself through a final iterator method returning its receiver, with overridable hasNext or next, and a near miss with both final                                                                                                                                                               |
| `J24011` | `local-assigned-after-use`                              | near miss: a local passed out or called before it's assigned `this`, in the `then` branch when the `else` assigns it, in an earlier `switch` case or in the `try` block when a catch clause assigns it, a copy taken before the assignment, and the value of an assignment expression                                        |
| `J24011` | `initializer-block`                                     | instance initializer blocks calling overridable methods or private helpers, directly, via the default constructor, and via `this(...)` into a private constructor, with near misses for static initializers, private calls, suppressed constructors, and final classes                                                       |
| `J24011` | `class-creation`                                        | member, local, and anonymous class creations whose constructors, initializer blocks, invoked methods, or passed public inner instances leak `this`, with near misses for static nested classes, safe inner classes, and non-public inner or anonymous classes passed out                                                     |
| `J24011` | `invoked-lambda`                                        | lambdas and method references stored in locals or cast and invoked, lambdas returning `this`, and stored leaking lambdas passed out, with near misses for uninvoked lambdas and safe invoked lambdas or method references                                                                                                    |
| `J24011` | `returned-this`                                         | return values of followed instance and static methods returning `this` or an array holding `this`, with near misses for discarded returns, private calls on returned `this`, and null or fresh instance returns                                                                                                              |
| `J24011` | `array-holding-this`                                    | array initializers and creations holding `this` passed out, indexed, iterated with enhanced `for`, or cloned, with near misses for `.length`, clean arrays, and array element assignments                                                                                                                                    |
| `J24011` | `super-call`                                            | interface-qualified `I.super.m()`, `super::toString` passed out or invoked, and `super.m()` on an in-scope private superclass, with near misses for `super.getClass()`, final superclass methods, and non-leaking private interface or superclass methods                                                                    |
| `J24011` | `overloaded-concrete-dispatch`                          | overloaded anonymous `Consumer<String>` calls and bound method references selecting the overriding `accept(String)` over `accept(Integer)`, with near misses when only the non-overriding overload leaks                                                                                                                     |
| `J24011` | `qualified-class-creation`                              | explicitly qualified `this.new PrivateInner()` and `this.new PublicInner()` carrying the public qualifier type when passed out, with a near miss for unqualified `new PrivateInner()`                                                                                                                                        |
| `J24011` | `class-qualified-super`                                 | self-qualified `Sub.super.open()` and inner `Sub.this.open()`, with near misses for `Sub.super.fixed()` and an inner class's enclosing `Sub.super.open()`                                                                                                                                                                    |
| `J24011` | `long-loop-propagation`                                 | a `while` loop propagating `this` through 70 reverse-ordered local assignments to fixed-point convergence                                                                                                                                                                                                                    |
| `J24011` | `switch-and-throw`                                      | a `switch` expression returning or yielding `this` whose result escapes, and `throw this` in an exception subclass constructor, with near misses for unused or null `switch` results, pattern guards, and plain `throw`                                                                                                      |
| `J24011` | `qualified-super-constructor`                           | a qualified superclass constructor invocation `outer.super(...)` whose qualifier expression leaks `this` or reads uninitialized state                                                                                                                                                                                        |

## Failure paths

| Code                        | Recovery                                                                                     | `quickfix` code action          |
| --------------------------- | -------------------------------------------------------------------------------------------- | ------------------------------- |
| `J24001`                    | resolve the field and continue with the rest of the initializer                              | reorder the declarations        |
| `J24002`                    | resolve the member and flag the early read                                                   | reorder after the chaining call |
| `J24003`                    | keep the binding and flag the early assignment                                               | move it after `super`/`this`    |
| `J24004`                    | cap the walk, report once on the revisit, break the cycle, keep each constructor's signature | not recorded                    |
| `J24005`                    | drop the `super(...)` for analysis and continue with the constructor                         | not recorded                    |
| `J24006`–`J24009`           | report at the offending statement or invocation and continue analyzing the body              | not recorded                    |
| `J24010`–`J24012`, `J24015` | report the warning and keep the declaration or initializer                                   | not recorded                    |
| `J24013`, `J24014`          | report at the reference or `super` keyword and continue analyzing the class                  | not recorded                    |
