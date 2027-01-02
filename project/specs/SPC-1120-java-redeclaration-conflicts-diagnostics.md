---
id: SPC-1120
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-6865,
    REQ-5399,
    REQ-5400,
    REQ-4350,
    REQ-4351,
    REQ-4352,
    REQ-4353,
    REQ-4354,
    REQ-4355,
    REQ-4356,
    REQ-4357,
    REQ-4358,
    REQ-4359,
    REQ-4360,
    REQ-5480,
    REQ-5542,
    REQ-5548,
    REQ-6833,
  ]
---

# Java redeclaration and conflict diagnostics (theme 05)

## Status

- **Implemented codes**: 16 descriptors in
  `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`
  (`J05001`–`J05016`): 15 `Error` and 1 `Warning` (`J05015`, lint
  category `always`). All 16 have live emission paths and gold fixtures.
- **Emitting crates**: `vlie-parse-queries`
  (`crates/syntax/vlie-syntax-check-java/src/label.rs`) for `J05004`;
  `vlie-analysis`
  (`crates/analysis/vlie-analysis-declarations-java/src/redeclaration.rs`
  for `J05001`–`J05003` and `J05005`–`J05015`,
  `crates/analysis/vlie-analysis-hir-java/src/java/pattern_redeclaration.rs`
  for `J05005` and `J05011` over pattern variables, and
  `crates/analysis/vlie-analysis-hir-java/src/java/synthetic_names.rs`
  for `J05016`).

## Scope

Theme `05` covers 16 implemented naming-collision and redeclaration
diagnostics (`J05001` through `J05016`): two top-level types sharing a
fully-qualified name across files, two types in one scope sharing a
simple name, a type whose fully-qualified name clashes with a package
(or vice versa), a reused enclosing label, a variable, field, method, or
type parameter declared where one of its name already exists, a public
type in a file of another name, a compact source file whose name is not
a Java identifier, duplicate pattern variables, two methods whose array
and varargs parameters produce the same signature, two types with the
same binary name, duplicate record components, duplicate
`package-info.java` files for one package, and an inner class whose
synthetic enclosing-instance field clashes with a superclass field.

## Boundary

- `J05004` is a syntax-analysis check (`DuplicateLabel` in
  `crates/syntax/vlie-syntax-check-java/src/label.rs`).
- `J05001`, `J05003`, and `J05015` are cross-unit semantic-analysis
  checks (`CrossUnitDuplicateCheck` in
  `crates/analysis/vlie-analysis-declarations-java/src/redeclaration.rs`)
  that query the workspace type index, file compilations, and
  `package-info.java` registry.
- `J05002`, `J05005`–`J05014` are single-unit semantic-analysis checks
  in
  `crates/analysis/vlie-analysis-declarations-java/src/redeclaration.rs`
  (`RedeclarationCheck`, `MemberRedeclarationCheck`,
  `SameBinaryNameCheck`, and `FileNameCheck`) that inspect the CST and
  source file name.
- `J05005` and `J05011` over pattern variables are a HIR-analysis file
  check (`PatternRedeclarationCheck` in
  `crates/analysis/vlie-analysis-hir-java/src/java/pattern_redeclaration.rs`)
  that inspects lowered pattern scopes and the switches inference finds
  must be exhaustive, because the semantic tier reads no inference
  result (REQ-2912).
- `J05016` is a HIR-analysis file check (`SyntheticNameConflictCheck` in
  `crates/analysis/vlie-analysis-hir-java/src/java/synthetic_names.rs`)
  that inspects inferred bodies and superclass fields.
- `J05001` reports cross-file top-level duplicates and `J05002` reports
  same-unit duplicates, so the two never double-report.
- Every code in theme `05` has `Error` severity except `J05015`, which
  is a `Warning` in the `always` lint category.

## Behaviour

### J05001 DuplicateClass

`CrossUnitDuplicateCheck` looks up each top-level type's
`(package, simple name)` in `workspace_type_index` and counts the
distinct Java source files declaring it; a Kotlin file's class reaches
javac as the class file kotlinc writes, which a source class shadows
without error. Because JLS §7.6 is a per-compilation rule—separate build
modules declaring the same class, such as duplicated test utilities
across subprojects, compile separately in `javac` without error—only two
or more Java source files in the same compilation fire (REQ-4350),
reported at each copy after the first in workspace file order (which
stands in for javac's command line, because `Enter.visitClassDef`
reports `duplicate.class` at the copy it enters second, REQ-4350).
Compilation membership uses `same_compilation` over `CompilationScope`
(`crates/frontend/vlie-item-tree/src/compilation_scope.rs`): a file's
recorded `CompilationId` from `FileCompilations`, else its build module
from `ModuleAssignments` (including convention-detected modules in
unsynced builds), else the workspace. Two files match only when their
`CompilationScope` values are equal, excluding source-path files. Thus a
module's `main` and `test` compilations never collide, two views of one
shared file count as one declaration, and a file in a recorded
compilation never matches a file without one (whether they share a build
module assignment or have none). In an unsynced workspace with neither
compilations nor module assignments, every file shares the workspace
scope and is compared workspace-wide. javac ref:
`compiler.err.duplicate.class`. Message:
`"Duplicate class. A public type must be the only top-level type with that name; rename the type or move it to its own file."`

### J05002 TypeAlreadyDefinedInUnit

`RedeclarationCheck` keys type declarations on
`(enclosing scope, simple name)`, where the scope is the parent node;
the second and later declarations of a key fire (REQ-4351).
`MemberRedeclarationCheck` also reports a nested type named like an
enclosing type. Two top-level siblings or two nested types named alike
in one body collide; unrelated scopes never do. No resolution is needed.
javac ref: `compiler.err.duplicate.class` for two top-level types and
`compiler.err.already.defined` for two member types. Message:
`"Type '{0}' is already defined in this file. Rename one of the types."`

### J05003 TypePackageNameClash

In `CrossUnitDuplicateCheck`, a top-level type's FQN is passed to
`workspace_type_index.types_in_package(fqn)`; a non-empty result
containing a compiled type fires (REQ-4352). The index holds only
top-level types, so an enclosing class with nested types is never taken
for a package. `J05003` also fires at the `package` declaration of a
file whose package's fully-qualified name matches a source type's FQN
(`package p.q;` beside `package p; class q`). `J05003` lives in
`CrossUnitDuplicateCheck` rather than `file_import_map` because the
clash spans files and requires the workspace type index rather than one
file's `ItemTree`; unlike `J05001`, it compares workspace-wide rather
than per-compilation. javac ref:
`compiler.err.clash.with.pkg.of.same.name` and
`compiler.err.pkg.clashes.with.class.of.same.name`. Message:
`"This type's fully-qualified name clashes with a package of the same name. Rename the type or the package so their fully-qualified names do not collide."`

### J05004 DuplicateLabel

`DuplicateLabel` reads the traversal context’s label targets up to the
nearest class boundary. A labeled statement reusing an enclosing label
reports once, including directly nested statements and labels across a
lambda boundary (REQ-4353). Sequential siblings and labels in a local or
anonymous class may reuse the same name. javac ref:
`compiler.err.label.already.in.use`. Message:
`"This label name is already used by an enclosing statement. Rename one of the labels."`

### J05005 VariableAlreadyDefined

A local variable, parameter, enhanced `for` loop variable, exception
parameter, or lambda parameter declared while another variable of the
same name is in scope in the same method, constructor, or initializer
fires at the second name (REQ-4354, JLS 6.4). A field of the same name
never conflicts, and a name declared in a sibling block is out of scope.
A local declared in a switch block statement group is in scope in the
rest of the switch block, including later groups and their case labels
(JLS 6.3), so declaration order comes from source positions. A
try-with-resources resource is in scope in the remainder of its resource
list and the `try` block, not in `catch` clauses or the `finally` block,
which javac's `Attr.visitTry` attributes outside the resources' scope
(REQ-6865, JLS 14.20.3). `MemberRedeclarationCheck` checks CST scopes
for ordinary variables; when either variable is a pattern variable,
`PatternRedeclarationCheck` reads the scopes lowering builds for the
method under JLS 6.3.1 and 6.3.2, skipping any scope a statement does
not introduce (SPC-0610). The source map identifies written binding
names, including names with `$`; unnamed patterns and bindings
introduced by lowering declare no names. Whether it introduces reads the
switches inference finds must be exhaustive, so a switch statement
enhanced only by its selector's type, such as one over a sealed
interface with qualified enum constant labels, can't complete normally
by matching no label (JLS 14.11.2, 14.22). An arm that completes
normally or a reachable `break` still completes it. javac ref:
`compiler.err.already.defined` and
`compiler.err.already.defined.in.clinit`. Message:
`"A variable named '{0}' is already in scope here. Rename this one."`

### J05006 FieldAlreadyDefined

A second field of the same name in a class or enum body fires at its
name (REQ-4355, JLS 8.3). A method of the same name and a field of a
nested class are distinct. An enum's constants are fields of its body,
so a duplicate constant or a field named like an earlier constant fires
as well (JLS 8.9.1). javac ref: `compiler.err.already.defined`. Message:
`"This class already declares a field named '{0}'. Rename one of them."`

### J05007 MethodAlreadyDefined

A second method or constructor in one body with the same name and
signature as an earlier one fires at its name (REQ-4356, JLS 8.4.2). The
signature consists of resolved type parameter bounds and parameter
types, with each type parameter identified by position. Written
signature keys provide recovery when a type cannot be resolved.
Equivalent qualified and unqualified type names and equivalent wildcard
bounds denote one signature. Receiver parameters and type annotations
are omitted, and the bounds of each type parameter compare without
regard to order. The bound `Object` is omitted when it resolves to
`java.lang.Object`. Renaming a method's own type parameters preserves
the member names in qualified types. Parameter names and return types
never distinguish two methods. Two methods whose signatures differ but
erase alike are reported as `J13009`. An enum implicitly declares
`values()` and `valueOf(java.lang.String)` before its body (JLS 8.9.3).
A body method with the same resolved value parameter types fires, even
when it declares unused method type parameters. A method with a
different value parameter type overloads the implicit method unless its
erasure clashes (J13009). javac ref: `compiler.err.already.defined`.
Message:
`"This class already declares '{0}' with the same parameter types. Remove one, or change its parameters."`

### J05008 TypeParameterAlreadyDefined

A type parameter listed twice in one class's or method's type parameter
list fires at the second declaration (REQ-4357, JLS 8.1.2, 8.4.4). A
method's type parameter may shadow its enclosing class's type parameter.
javac ref: `compiler.err.already.defined`. Message:
`"Type parameter '{0}' is already declared in this list. Rename one of them."`

### J05009 PublicTypeInWrongFile

A public top-level type declared in a file whose name is not the type's
name followed by `.java` fires at the declaration keyword (such as
`class`) (REQ-4358, JLS 7.6). javac ref:
`compiler.err.class.public.should.be.in.file`. Message:
`"Public type '{0}' must be declared in a file named '{0}.java'. Rename the file, or the type, or drop 'public'."`

### J05010 BadSourceFileName

A compact source file whose stem before `.java` is not a Java identifier
fires at its first top-level member, because the file stem names its
implicitly declared class (REQ-4359, JLS 7.3). javac ref:
`compiler.err.bad.file.name`. Message:
`"A compact source file's name must be a Java identifier, because it names the file's class. Rename the file."`

### J05011 DuplicatePatternVariable

A pattern variable declared where another pattern variable of the same
name is in scope fires at the later name when the earlier one reaches it
through the operands of one condition, a branch or loop body that is not
a block, or a case label's guard, rule body, or group statements outside
any block (REQ-4360, JLS 6.3.1, 6.3.3); one reached through a block, a
lambda body, a `for` statement, or a statement's introduction into the
rest of a block is reported as `J05005`, matching javac. A pattern that
declares one name twice fires at the second occurrence (JLS 14.30.1).
Two operands of one `&&`, `||`, or `?:` that introduce a pattern
variable of one name on outcomes JLS 6.3.1 pairs, where neither is in
scope where the other is declared, fire at the operator: both when true
for `||`, both when false for `&&`, and for `a ? b : c` the pairs `a`
true with `c` true or false, `a` false with `b` true or false, and `b`
and `c` both true or both false. Lowering records the paired outcomes as
it computes each operand's introductions (SPC-0610), and the check reads
them with the scopes. javac ref: `compiler.err.match.binding.exists`.
Message:
`"A pattern variable named '{0}' is already declared by this condition or case. Rename one of them."`

### J05012 ArrayAndVarargs

Two methods or constructors of one class body whose signatures, compared
as `J05007` compares them, are identical, where one declares an array as
its last parameter and the other declares a variable-arity parameter of
the same element type, fire at the later declaration's name instead of
`J05007` (REQ-5399, JLS 8.4.1, 8.4.2). javac ref:
`compiler.err.array.and.varargs`. Message:
`"'{0}' is declared both with an array parameter and with a varargs parameter of the same type, which is one signature. Remove one, or change its parameters."`

### J05013 SameBinaryName

Over each file, the binary name of every top-level and member type is
its enclosing type's binary name, `$`, and its simple name (JLS 13.1); a
local or anonymous type in a body has a numbered binary name and is
excluded. A type whose binary name matches an earlier type in the file
under a different simple name fires at its declaration header
(REQ-5400); two types sharing the same simple name in one scope are
`J05002`. javac ref: `compiler.err.same.binary.name`. Message:
`"Type '{1}' has the binary name '{0}', which another type of this file already has. Rename one of them."`

### J05014 DuplicateRecordComponent

A record header naming a component like an earlier one in the same
header fires at the later component's name (REQ-5480, JLS 8.10.1). A
nested record's components belong only to its own header. javac also
reports the implicit accessor each repeated component adds a second
time, once per repeated name, at the type of that name's first
component, and Vlie emits a second `J05014` there; a record that
explicitly declares the accessor, or uses the name of an argument-less
`Object` method, gets no accessor diagnostic (REQ-5542). javac ref:
`compiler.err.already.defined`. Message:
`"This record already has a component named '{0}'. Rename one of them."`

### J05015 DuplicatePackageInfo

A `package-info.java` whose package is declared by an earlier
`package-info.java` in the same compilation scope (`same_compilation`,
excluding source-path files) and named module (in workspace file order)
fires at its package name (REQ-5548). Workspace walk order stands in for
javac's command-line order, because javac warns at the second file it
enters. A package in another named module is distinct, so
`package-info.java` files of the same package name in different modules
do not collide, and a `package-info.java` in a recorded compilation
never collides with one outside it. javac ref:
`compiler.warn.pkg-info.already.seen` (`Enter.visitTopLevel`). Message:
`"Package '{0}' already has a 'package-info.java' in this compilation, so this one is ignored. Keep one of them."`

### J05016 SyntheticNameConflict

An inner class (a non-static member class, or a local or anonymous class
declared in an instance member's body) with an accessible enclosing
instance receives a synthetic field `this$N` for its enclosing instance,
where `N` is the number of enclosing instances its enclosing class has,
with `$` appended while the class itself declares a member of that name
(`Lower.outerThisName`). Below release 18, javac always keeps the field;
from release 18 onward, it keeps the field when the class is
serializable or an enclosing-instance access traverses the field
(`Lower.shouldEmitOuterThis`). `SyntheticNameConflictCheck` follows the
accessible enclosing-instance links from each inferred body to the class
named by a qualified `this` or class-qualified `super`, the nearest
instance declaring or inheriting the resolved non-static field or method
of a bare name or unqualified call, or the instance implicitly passed by
an inner-class creation, constructor reference, or superclass
constructor call. A directly or indirectly local class takes its exact
accessible enclosing instance; a named member class can take an instance
of a subclass of its enclosing class. An unqualified superclass
constructor call starts outside the instance under construction. Private
members are not inherited, a hidden field is excluded by the
member-closure lookup, and package access must survive each inheritance
step. Traversed links retain their fields, including links in classes
enclosing a nested body. A constructor supplies the first link from its
own parameter. A class declared in the constructor's prologue or
explicit invocation arguments skips the inaccessible instance under
construction, including further enclosing early construction contexts. A
static context interrupts the chain. Simple constant-variable reads are
replaced with their constants. A constant `if` or conditional
expression's discarded branch is pruned except when it contains a class
declaration (`Lower.noClassDefIn`). Unresolved receivers and uses whose
target inference cannot identify are unobserved. The depth and name of
each field come from this same accessible chain. A kept field conflicts
with a superclass field of its name whose declared type erases to the
enclosing class (JLS 4.6). The superclass may come from source or a
class file, where the stub reader drops synthetic fields so only
user-declared fields remain. The diagnostic fires at the inner class's
`class` keyword, or at the `{` of an anonymous class's body, with the
field's name and the superclass (REQ-6833). Local and anonymous
superclass members are read in their declaration scopes. javac reports
the conflict while lowering (`Lower.checkConflicts`). javac ref:
`compiler.err.cannot.generate.class`. Message:
`"This inner class keeps its enclosing instance in a field named '{0}', and '{1}', which it extends, declares a field of that name and type, so the class can't be compiled. Rename that field."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                           | What the fixture shows                                                                                                                                                                                                                                                 |
| -------- | --------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J05001` | `two-files-one-module`                              | two files of one module declare the same top-level type                                                                                                                                                                                                                |
| `J05001` | `second-copy-in-compile-order`                      | two copies of `p.C` patched into two modules of one compilation, reported at the second; a unit test shows the first copy silent                                                                                                                                       |
| `J05001` | `two-modules`                                       | near miss: two modules each declare it, which javac compiles apart                                                                                                                                                                                                     |
| `J05001` | `mixed-compilation-scope`                           | near miss: one file belongs to a build module and another has workspace scope, which do not share a compilation                                                                                                                                                        |
| `J05001` | `kotlin-class-of-the-same-name`                     | near miss: a Kotlin class of the same name, which javac reads as the class file kotlinc writes for it                                                                                                                                                                  |
| `J05002` | `two-top-level-types`                               | two top-level types in one file share a simple name                                                                                                                                                                                                                    |
| `J05002` | `two-member-types`                                  | two member types of one class share a simple name                                                                                                                                                                                                                      |
| `J05002` | `same-name-in-different-bodies`                     | near miss: member types of different classes share a simple name                                                                                                                                                                                                       |
| `J05003` | `type-named-like-a-package`                         | a top-level type's fully-qualified name is also a package's                                                                                                                                                                                                            |
| `J05004` | `nested-same-label`                                 | a labeled statement reuses the label of one that encloses it                                                                                                                                                                                                           |
| `J05004` | `class-boundary`                                    | near miss: an inner class can reuse an enclosing label                                                                                                                                                                                                                 |
| `J05004` | `sequential-same-label`                             | near miss: two labeled statements in a row reuse one label                                                                                                                                                                                                             |
| `J05004` | `after-failed-parse`                                | a nested label reusing its enclosing label's name in a file whose parse failed, which javac reports past the parse error                                                                                                                                               |
| `J05005` | `local-declared-twice-in-one-block`                 | `int count` declared twice in one block                                                                                                                                                                                                                                |
| `J05005` | `local-redeclares-enhanced-for-variable`            | a local variable inside an enhanced `for` loop body redeclares the loop variable, while a lambda parameter of the same name in the iterable expression and a local after the loop remain legal                                                                         |
| `J05005` | `local-named-as-a-parameter`                        | a local named like a parameter of its method                                                                                                                                                                                                                           |
| `J05005` | `lambda-parameter-named-as-a-local`                 | a lambda parameter named like a local in scope                                                                                                                                                                                                                         |
| `J05005` | `same-name-in-sibling-scopes`                       | near miss: one name in sibling blocks and loops, and a local named like a field                                                                                                                                                                                        |
| `J05005` | `local-redeclares-pattern-variable`                 | a local is declared after an `if` that introduces a pattern variable of its name, and inside the branch that sees one (JLS 6.3.2, 6.4)                                                                                                                                 |
| `J05005` | `catch-parameter-redeclares-pattern-variable`       | an exception parameter is declared inside the branch that sees a pattern variable of its name, and after an `if` that introduces one                                                                                                                                   |
| `J05005` | `for-each-variable-redeclares-pattern-variable`     | an enhanced `for` variable is declared inside the branch that sees a pattern variable of its name, and after an `if` that introduces one                                                                                                                               |
| `J05005` | `local-named-as-out-of-scope-pattern`               | near miss: a local takes the name of a pattern variable whose `if` introduces nothing after it                                                                                                                                                                         |
| `J05005` | `local-redeclares-pattern-after-exhaustive-switch`  | a local is declared after an `if` whose abrupt branch ends in an exhaustive switch over a sealed interface with qualified enum constant labels (JLS 14.11.2, 14.22)                                                                                                    |
| `J05005` | `exhaustive-else-switch-introduces-nothing`         | near miss: that switch ends the other branch too, so the `if` introduces nothing and the local after it is only unreachable (JLS 6.3.2.2)                                                                                                                              |
| `J05005` | `local-redeclares-pattern-past-unreachable-break`   | a local is declared after a loop or a labeled statement whose only `break` follows an exhaustive switch whose arms all throw, so no reachable `break` leaves it (JLS 6.3.2)                                                                                            |
| `J05005` | `exhaustive-switch-that-can-complete`               | near miss: an arm of the exhaustive switch completes normally or reaches a `break`, so the `if` around it introduces nothing                                                                                                                                           |
| `J05005` | `pattern-redeclares-variable-in-scope`              | a pattern variable is declared where a local or an earlier `if`'s pattern variable of its name is in scope (JLS 6.4)                                                                                                                                                   |
| `J05005` | `pattern-redeclares-pattern-variable-through-block` | a pattern variable is declared inside a block, a lambda body or a `for` statement where a pattern variable of its name is in scope                                                                                                                                     |
| `J05005` | `local-redeclares-case-label-variable`              | a local is declared in a case's group or rule block where its label's pattern variable of the name is in scope (JLS 6.3.3)                                                                                                                                             |
| `J05005` | `case-label-redeclares-group-local`                 | one or two later case labels declare a pattern variable named like a local of an earlier switch group (JLS 6.3)                                                                                                                                                        |
| `J05005` | `local-redeclared-in-later-group`                   | a later switch group declares a local, in its statements or a block among them, named like a local of an earlier group (JLS 6.3)                                                                                                                                       |
| `J05005` | `local-redeclares-try-resource`                     | a local declared in the try block is named like a resource of its statement (JLS 14.20.3)                                                                                                                                                                              |
| `J05005` | `try-resource-named-as-a-local`                     | a resource is named like a local in scope                                                                                                                                                                                                                              |
| `J05005` | `try-resource-named-as-an-earlier-resource`         | a resource is named like an earlier resource of its list                                                                                                                                                                                                               |
| `J05005` | `try-resource-out-of-scope`                         | near miss: a catch parameter, a local in a catch clause or the finally block, and a local after the statement, each named like a resource                                                                                                                              |
| `J05005` | `local-without-a-platform-library`                  | `int count` and `String count` in one block of a compilation with no platform library, where `String` is unresolved (`J33062`)                                                                                                                                         |
| `J05006` | `two-fields-of-one-name`                            | an `int size` and a `String size` in one class                                                                                                                                                                                                                         |
| `J05006` | `field-and-method-share-a-name`                     | near miss: a field and a method named `size`, and a nested class's field                                                                                                                                                                                               |
| `J05007` | `same-parameter-types-other-names-and-return`       | `void run(int n)` and `int run(int m)`                                                                                                                                                                                                                                 |
| `J05006` | `enum-constant-and-field-share-a-name`              | an enum's constant listed twice, and a field named like a constant                                                                                                                                                                                                     |
| `J05006` | `enum-fields-of-one-name`                           | two fields `int x` in an enum's body                                                                                                                                                                                                                                   |
| `J05006` | `field-without-a-platform-library`                  | `int value` and `String value`, and two fields `String text`, in a compilation with no platform library (`J33062`)                                                                                                                                                     |
| `J05007` | `enum-methods-of-one-signature`                     | two methods `m` in an enum's body                                                                                                                                                                                                                                      |
| `J05007` | `enum-declares-implicit-method`                     | an enum's body declares `valueOf(String)` and `values`, which the enum declares implicitly                                                                                                                                                                             |
| `J05007` | `enum-overloads-implicit-value-of`                  | near miss: an enum declares `valueOf(double)` and `values(int)` beside the implicit methods                                                                                                                                                                            |
| `J05007` | `duplicate-constructor`                             | two constructors taking one `int` each, under other parameter names                                                                                                                                                                                                    |
| `J05007` | `method-without-a-platform-library`                 | `f(String a)` and `f(String b)` in a compilation with no platform library (`J33062`)                                                                                                                                                                                   |
| `J05007` | `method-named-like-its-class`                       | near miss: methods named like their class with a constructor's parameter types, which declare no second constructor                                                                                                                                                    |
| `J05007` | `overloads-differ-in-parameter-types`               | near miss: overloads taking `int`, `long`, two `int`s and a `T`                                                                                                                                                                                                        |
| `J05007` | `receiver`                                          | explicit method receiver does not distinguish signatures                                                                                                                                                                                                               |
| `J05007` | `annotation-on-array`                               | differently annotated array parameter types denote one signature                                                                                                                                                                                                       |
| `J05007` | `type-parameter-annotation`                         | type parameter annotations do not distinguish generic signatures                                                                                                                                                                                                       |
| `J05007` | `bound-order`                                       | reordered intersection bounds denote one signature                                                                                                                                                                                                                     |
| `J05007` | `implicit-object-bound`                             | explicit and implicit Object bounds denote one signature                                                                                                                                                                                                               |
| `J05007` | `qualified-receiver`                                | explicit enclosing-instance receiver does not distinguish constructors                                                                                                                                                                                                 |
| `J05007` | `duplicate-resolved-type`                           | two methods whose parameter types resolve to the same class under distinct spellings                                                                                                                                                                                   |
| `J05007` | `duplicate-resolved-bound`                          | two generic methods whose type-parameter bounds resolve to the same erasure                                                                                                                                                                                            |
| `J05007` | `duplicate-resolved-wildcard`                       | two methods whose parameterized parameter types carry equivalent wildcard bounds                                                                                                                                                                                       |
| `J05007` | `duplicate-resolved-constructor`                    | two constructors whose parameter types resolve to the same class under distinct spellings                                                                                                                                                                              |
| `J05007` | `duplicate-local-constructor`                       | duplicate constructors declared on a body-local class                                                                                                                                                                                                                  |
| `J05007` | `duplicate-local-method`                            | duplicate methods declared on a body-local class                                                                                                                                                                                                                       |
| `J05007` | `duplicate-anonymous-method`                        | duplicate methods declared on an anonymous class body                                                                                                                                                                                                                  |
| `J05007` | `enum-resolved-implicit-parameter`                  | a written `valueOf(java.lang.String)` clashing with the enum's implicit `valueOf(String)`                                                                                                                                                                              |
| `J05007` | `enum-generic-implicit-values`                      | a generic `<T> T[] values()` clashing with the enum's implicit `values()`                                                                                                                                                                                              |
| `J05007` | `local-enum-resolved-implicit-parameter`            | a written `valueOf(java.lang.String)` on a local enum clashing with its implicit `valueOf(String)`                                                                                                                                                                     |
| `J05007` | `local-enum-generic-implicit-values`                | a generic `<T> T[] values()` on a local enum clashing with its implicit `values()`                                                                                                                                                                                     |
| `J05008` | `class-type-parameter-listed-twice`                 | `class Pair<T, T>`                                                                                                                                                                                                                                                     |
| `J05008` | `method-type-parameter-listed-twice`                | `<U, U> void swap`                                                                                                                                                                                                                                                     |
| `J05008` | `method-type-parameter-shadows-a-class-one`         | near miss: `<T> T first(T)` in `class Pair<T, U>`                                                                                                                                                                                                                      |
| `J05009` | `public-type-named-otherwise-than-its-file`         | `public class Elsewhere` in a file of another name                                                                                                                                                                                                                     |
| `J05009` | `public-type-named-as-its-file`                     | near miss: `public class Matching` in `Matching.java`, beside a package-private class                                                                                                                                                                                  |
| `J05010` | `compact-file-named-by-a-non-identifier`            | a compact source file named `my-script.java`                                                                                                                                                                                                                           |
| `J05010` | `compact-file-named-by-an-identifier`               | near miss: a compact source file named `MyScript.java`                                                                                                                                                                                                                 |
| `J05010` | `compact-file-named-by-a-keyword`                   | a compact source file named `switch.java`                                                                                                                                                                                                                              |
| `J05011` | `operand-redeclares-pattern-variable`               | a pattern variable is declared in the right operand of `&&` or `\|\|`, a branch of `?:`, or a branch or loop body that isn't a block, where an earlier one of its name is in scope (JLS 6.3.1)                                                                         |
| `J05011` | `case-label-variable-redeclared`                    | a pattern variable is declared in a case's guard, rule expression or group statement, outside any block, with its label's pattern variable's name (JLS 6.3.3)                                                                                                          |
| `J05011` | `record-pattern-declares-name-twice`                | a record pattern declares one name twice, flat or nested, in `instanceof` and in a case label (JLS 14.30.1)                                                                                                                                                            |
| `J05011` | `operands-introduce-one-name`                       | two operands of `\|\|`, `&&` or `?:` introduce one name on outcomes JLS 6.3.1 pairs, neither in the other's scope, reported at the operator                                                                                                                            |
| `J05011` | `name-reused-out-of-scope`                          | near miss: a later case group, a sibling rule and the unpaired outcomes of `?:` reuse a name                                                                                                                                                                           |
| `J05003` | `package-named-like-a-type`                         | a file's package `com.example.data` is also the fully-qualified name of the class `data` in `com.example`                                                                                                                                                              |
| `J05012` | `varargs-after-array`                               | `fill(int...)` declared after `fill(int[])`                                                                                                                                                                                                                            |
| `J05012` | `array-after-varargs`                               | a constructor taking `String[]` declared after one taking `String...`                                                                                                                                                                                                  |
| `J05012` | `array-and-varargs-of-other-types`                  | near miss: `int[]` beside `long...`, and an array and varargs parameter lists of different lengths                                                                                                                                                                     |
| `J05012` | `annotated-varargs`                                 | an annotation on a varargs dimension cannot distinguish its signature from an array                                                                                                                                                                                    |
| `J05012` | `duplicate-resolved-varargs`                        | a varargs method and an array-parameter method whose element types resolve to the same class                                                                                                                                                                           |
| `J05013` | `member-type-with-a-taken-binary-name`              | a member `Box` of a member `Shelf` beside a member `Shelf$Box`                                                                                                                                                                                                         |
| `J05013` | `distinct-binary-names`                             | near miss: `Shelf$Box` beside `Shelf.Crate` and `Rack.Box`                                                                                                                                                                                                             |
| `J05015` | `second-package-info-of-a-package`                  | `p/package-info.java` and then `package-info.java`, both of package `p`                                                                                                                                                                                                |
| `J05015` | `second-package-info-of-a-qualified-package`        | a second `package-info.java` of `a.b` in another directory, reported over the name holding javac's last dot                                                                                                                                                            |
| `J05015` | `package-infos-of-other-packages`                   | near miss: `package-info.java` files of `p`, `p.q` and `q`                                                                                                                                                                                                             |
| `J05015` | `package-infos-in-two-modules`                      | near miss: modules `a` and `b` each with a `package-info.java` of `p`                                                                                                                                                                                                  |
| `J05015` | `mixed-compilation-scope`                           | near miss: one `package-info.java` belongs to a build module and another has workspace scope, which do not share a compilation                                                                                                                                         |
| `J05016` | `enclosing-instance-read`                           | inner classes extending a class with a field `Outer this$0` read `Outer.this` in an initializer, a field in a method, a method in a lambda, a field in a field initializer, and a qualified `this` in a nested member class; near miss: the nested class reads nothing |
| `J05016` | `serializable-inner-class`                          | a serializable inner class extending that class, reading nothing                                                                                                                                                                                                       |
| `J05016` | `local-and-anonymous-class`                         | a local and an anonymous class in an instance method, each reading a field; near miss: a local class in a static method                                                                                                                                                |
| `J05016` | `nested-body-class-capture`                         | a local class's member class and an anonymous class in its method, and an anonymous class's member class, read the outer instance; a nested constructor reads its ancestor's field; near miss: accesses stop at the immediate enclosing class                          |
| `J05016` | `early-construction-capture`                        | near miss: anonymous classes in `super` and `this` arguments and a local class in a constructor prologue capture the accessible outer instance                                                                                                                         |
| `J05016` | `constant-variable-capture`                         | near miss: direct and nested simple reads of a constant variable; a qualified `Outer.this` read retains the field                                                                                                                                                      |
| `J05016` | `pruned-branch-capture`                             | near miss: constant `if` and conditional expression branches are discarded; a discarded branch containing a local class still retains its captures                                                                                                                     |
| `J05016` | `member-class-creation-capture`                     | a nested class implicitly supplies the enclosing instance of `new A()`; near miss: an explicit outer instance supplies it                                                                                                                                              |
| `J05016` | `anonymous-class-creation-capture`                  | an anonymous creation passes an implicit enclosing instance to its superclass; near miss: an explicit outer instance supplies it                                                                                                                                       |
| `J05016` | `local-class-creation-capture`                      | a nested class implicitly creates a local class of an enclosing method                                                                                                                                                                                                 |
| `J05016` | `superclass-constructor-capture`                    | implicit and explicit superclass constructor calls require an outer instance; near miss: a qualified superclass call                                                                                                                                                   |
| `J05016` | `constructor-reference-capture`                     | a nested class references an inner class constructor with `A::new`                                                                                                                                                                                                     |
| `J05016` | `qualified-super-capture`                           | a nested class reads `Outer.super`                                                                                                                                                                                                                                     |
| `J05016` | `non-inherited-private-member-capture`              | a private enclosing member that a subclass does not inherit is read directly and from a nested class                                                                                                                                                                   |
| `J05016` | `package-member-capture`                            | a package-private member is lost through a superclass in another package and is read from the enclosing instance; near miss: inheritance stays in the same package                                                                                                     |
| `J05016` | `hidden-member-capture`                             | an intervening superclass hides the enclosing field with a private field, so the nested class accesses the enclosing instance                                                                                                                                          |
| `J05016` | `erased-superclass-field-capture`                   | a named and a local superclass declare a field of a type variable whose erasure is the enclosing class                                                                                                                                                                 |
| `J05016` | `class-file-superclass`                             | an inner class reading a field extends a class-path class declaring `Outer this$0`; near miss: one reading nothing, and one extending a class-path class whose `this$0` is a `String`                                                                                  |
| `J05016` | `field-kept-below-release-18`                       | at release 17, an inner class reading nothing and one reading the enclosing instance only in its constructor                                                                                                                                                           |
| `J05016` | `field-dropped-or-distinct`                         | near miss: at release 25 the same two classes, a field `String this$0`, a static nested class, and a class two levels in, whose field is `this$1`                                                                                                                      |
| `J05014` | `repeated-component`                                | `record Point(int x, int x)`                                                                                                                                                                                                                                           |
| `J05014` | `second-accessor`                                   | `record Point(int x, int x)` also repeats the accessor `x`, at the first component's type                                                                                                                                                                              |
| `J05014` | `accessor-once-per-name`                            | three components named `i` give two component errors and one accessor error                                                                                                                                                                                            |
| `J05014` | `interleaved-accessors`                             | three later components repeat two names, but only the name without a declared accessor produces an accessor error                                                                                                                                                      |
| `J05014` | `declared-accessor`                                 | a declared `i` leaves only the component error                                                                                                                                                                                                                         |
| `J05014` | `annotated-first-component`                         | the accessor error stands at the first component's type, past its annotation                                                                                                                                                                                           |
| `J05014` | `object-method-name`                                | components named `hashCode` get no accessor error, and the repeated one's error takes `J14011`'s position                                                                                                                                                              |
| `J05014` | `distinct-components`                               | near miss: a record of distinct components with a nested record reusing one's name                                                                                                                                                                                     |

## Failure paths

| Code                                 | Recovery                                                                                                  | `quickfix` code action                               |
| ------------------------------------ | --------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| `J05001`                             | keep the first declaration as the canonical binding; poison the duplicate but resolve its members locally | rename the type or move it to a matching file        |
| `J05002`                             | bind the first declaration; poison the second while resolving its members                                 | rename one type                                      |
| `J05003`                             | treat the declared type as authoritative for the file; continue resolving siblings                        | rename the type or the package                       |
| `J05004`                             | record the outer label binding as canonical; flag the inner reuse                                         | rename the inner label                               |
| `J05005`–`J05008`, `J05011`–`J05014` | keep the first declaration in scope and continue analyzing the enclosing body or header                   | rename or remove the duplicate declaration           |
| `J05009`–`J05010`                    | continue analyzing the file normally using the declared or implicit type name                             | rename the file, rename the type, or remove `public` |
| `J05015`                             | emit the warning on the later `package-info.java` and continue analyzing remaining files                  | remove the duplicate `package-info.java`             |
| `J05016`                             | emit the conflict on the inner class and continue analyzing its members and siblings                      | rename the conflicting superclass field              |
