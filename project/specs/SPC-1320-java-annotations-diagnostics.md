---
id: SPC-1320
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-5798,
    REQ-4850,
    REQ-4851,
    REQ-4852,
    REQ-4853,
    REQ-4854,
    REQ-4855,
    REQ-4856,
    REQ-4857,
    REQ-4858,
    REQ-4859,
    REQ-4860,
    REQ-4861,
    REQ-4862,
    REQ-4863,
    REQ-4864,
    REQ-5724,
    REQ-4867,
    REQ-5720,
    REQ-4868,
    REQ-5359,
    REQ-5360,
    REQ-5361,
    REQ-5362,
    REQ-5363,
    REQ-5364,
    REQ-5365,
    REQ-5366,
    REQ-5367,
    REQ-5368,
    REQ-5369,
    REQ-5370,
    REQ-5371,
    REQ-5372,
    REQ-5373,
    REQ-5374,
    REQ-5375,
    REQ-5376,
    REQ-5377,
    REQ-5378,
    REQ-6029,
    REQ-6030,
    REQ-5420,
    REQ-5421,
    REQ-5422,
  ]
---

# Java annotation diagnostics (theme 15)

## Status

- **Implemented codes**: 44 (`J15001`–`J15044`) — 41 `Error` diagnostics
  (`J15001`–`J15015`, `J15019`–`J15044`) and 3 `Warning` diagnostics
  (`J15016` lint `dep-ann`, `J15017` lint `deprecation`, `J15018` lint
  `varargs`).
- **Emitting crates**:
- `vlie-analysis-annotations-java` (`annotations/`,
  `annotation_values/`, `deprecation/`),
  `vlie-analysis-declarations-java` (`redeclaration.rs`):
  `J15001`–`J15015`, `J15017` (on `package-info.java`),
  `J15019`–`J15035`, `J15040`, `J15041`.
- `vlie-syntax-check-java` (`deprecation.rs`, `varargs.rs`,
  `annotation_syntax.rs`), `vlie-parser-java`
  (`declarations/01_modifiers_and_annotations.rs`): `J15016`, `J15017`
  (on local variables, parameters, catch parameters, and enhanced `for`
  variables), `J15018`, `J15036`–`J15039`, `J15042`–`J15044`.

## Scope

Theme `15` covers Java annotation use and `@interface` declaration
across 44 implemented codes (`J15001` through `J15044`): applicability
against `@Target`, required element values, value types and forms,
annotation-type kind, `@Repeatable` legality and container shape, cyclic
element types, element shape, package and local `@interface` placement,
`@FunctionalInterface`, repeated element values and targets, element
types and names, `@deprecated` doc tags without `@Deprecated`,
ineffective `@Deprecated`, redundant or invalid `@SafeVarargs`, unknown
elements, `@interface` `extends` clauses, default values outside
annotation interfaces, annotated record patterns, type annotations, and
missing element values in array initializers.

## Boundary

- **Stage split**:
- Parser error: `J15042` (`vlie-parser-java`).
- CST validator checks (`vlie-syntax-check-java`): `J15016` (lint
  `dep-ann`), `J15017` (lint `deprecation`, for local variables, formal
  parameters, catch parameters, and enhanced `for` variables), `J15018`
  (lint `varargs`), and `J15036`–`J15039`, `J15043`, and `J15044`.
  `J15038` carries `stage = Parser` because javac's parser reports it.
- Semantic analysis checks (`vlie-analysis`): `J15001`–`J15015`,
  `J15017` on `package-info.java` (`IneffectivePackageDeprecationCheck`,
  which checks the file name and resolves `java.lang.Deprecated`),
  `J15019`–`J15035`, `J15040`, and `J15041`.
- **Severities and lint categories**:
- `Warning`: `J15016` (`dep-ann`, on by default from Java 9 and below 9
  only when `-Xlint` or `[lint.rules]` enables it), `J15017`
  (`deprecation`, off by default, `Unnecessary` tag), and `J15018`
  (`varargs`, off by default, `Unnecessary` tag).
- `Error`: all other 41 codes (`J15001`–`J15015`, `J15019`–`J15044`).
- **Name resolution**: Every theme-15 annotation-use check resolves an
  annotation's full type name, qualifier included (a _TypeName_, JLS
  9.7), through one class-scope resolution path (JLS 6.5.5.1): enclosing
  classes' member types take precedence over the package and imports,
  and an annotation modifying a type declaration resolves in the
  enclosing scope outside that type's body (JLS 6.3). Source
  `@interface` lookups match the full `class_path` rather than a single
  segment so nested `@interface` declarations work uniformly across
  `J15002`–`J15004`, `J15006`, `J15040`, and `J15041`. Resolving only
  the leading segment of a qualified annotation name (such as
  `@Outer.Marker` or `@Advice.OnMethodEnter`) would bind to the
  enclosing class and produce false `J15005` diagnostics, while
  resolving through the file import map alone would hide unqualified
  nested `@interface` types in scope and bind them to same-named
  top-level types. Each annotation use performs a position-dependent
  class-scope walk before consulting the file import map.
  Meta-annotations are identified by their resolved
  `java.lang.annotation` type in the file that declares the interface,
  even when a custom annotation has the same simple name. When the
  platform cannot be read, an unresolved simple or fully qualified
  platform spelling is recognized.
- **Source-only meta-annotations**: Meta-annotation and container checks
  (`J15002`, `J15003`, `J15006`, `J15019`–`J15027`, `J15040`, `J15041`)
  apply only to source-declared `@interface` types, because bytecode
  stubs do not carry `@Target` or `@Repeatable`.
- **Element value resolution**: The element value checks (`J15004`,
  `J15028`–`J15035`) read the element's declared type from the
  annotation interface's source declaration and resolve names in values
  as far as a simple name of a field of an enclosing class or its
  supertypes, a local constant in a body, or a type-qualified field
  name. Values whose meaning cannot be settled, or whose type does not
  convert to the element's type (which javac reports as a type error
  first), are left silent.
- **Out-of-scope javac keys**: `compiler.err.annotation.array.too.large`
  (a class-file writer limit of 65,535 array elements, not a source
  rule), `compiler.err.bad.functional.intf.anno` (`@FunctionalInterface`
  on a non-type, rejected by `@Target(TYPE)` under `J15002`), and
  `compiler.err.annotation.unrecognized.attribute.name` (an unknown
  `ElementType` constant from a newer-release class file, unreachable in
  source) have no Vlie code.

## Behaviour

An error about an annotation use—such as `J15002`, `J15003`, `J15005`,
`J15006`, `J15019`, `J15020`, `J15026`, `J15027`, or `J15040`—covers the
whole annotation from its `@` through its arguments, matching where
javac reports it (REQ-5354).

### J15001 CyclicAnnotationElement

For each `@interface` element, Vlie resolves the return type (the
component type for an array) and partitions the annotation-element
dependency graph into strongly connected components for direct
(`A value`, including multiple self-cyclic elements on one annotation
type) and mutual (`X` and `Y`) cycles. Only the earliest-declared member
of a cyclic component—ordered by file path and source position—reports
`J15001`, on each direct self-referential element and each element whose
target starts a previously unvisited cyclic branch back to that member
(exploring each branch's full non-owner reachable subgraph before
checking later elements), matching javac 25 (REQ-4850). The range covers
the element's header (its type through its name).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.cyclic.annotation.element`
- Message:
  `"The type of element 'value' is cyclic. An annotation element cannot have its own (or a mutually-referencing) annotation type."`

### J15002 AnnotationNotApplicable

`AnnotationTargetCheck` reads a source `@interface`'s `@Target` and
extracts `ElementType` constants by simple name (`ElementType.METHOD`, a
statically imported bare `METHOD`, or a qualified form). Only
declaration annotations are classified: annotations in a declaration's
modifier list, annotations between a generic method's type parameters
and its return type (which modify the method in javac, JLS 8.4, 9.7.4),
or annotations ahead of the type of a package, module, type parameter,
record component, or lambda parameter.

The modified declaration maps to an `ElementType` (JLS 9.6.4.1) and is
checked for membership (REQ-4851):

- A type declaration needs `TYPE`, and an `@interface` accepts `TYPE` or
  `ANNOTATION_TYPE`.
- An enum constant is a `FIELD` (JLS 8.9.1).
- A catch clause's exception parameter and a lambda parameter are
  `PARAMETER`.
- A resource, basic `for` variable, enhanced `for` variable, and type
  pattern variable (top-level or in a record pattern, explicitly typed
  or `var`) are `LOCAL_VARIABLE` (JLS 14.30.1).
- A package needs `PACKAGE` and a module needs `MODULE`.

Annotations in a type position (covered by `J15040`), annotations used
as another annotation's element value, and annotations on a
variable-less type pattern (such as `o instanceof @A String`) modify no
declaration and are not flagged here. Annotations on an unnamed pattern
(`R(@A _)`) are discarded unresolved as javac does, and annotations on a
record pattern are reported by `J15038`. `J15002` fires only for a local
`@interface` with an explicit `@Target`, and skips unclassifiable
contexts. `TYPE_USE` applies when the declaration has an annotatable
type, except void methods, packages, modules, and variables whose type
is inferred using `var` (with the lambda parameter exemption through
Java 19). Additional declaration targets still admit those contexts. An
explicit empty `@Target({})` admits no declaration context. Source
target parsing and annotation declaration lookup are shared through
`vlie_analysis_symbols::annotation_syntax`.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.annotation.type.not.applicable`
- Message:
  `"Annotation '@OnMethod' is not applicable to this kind of declaration. Apply it only to the targets allowed by its '@Target'."`

### J15003 AnnotationMissingElementValue

`AnnotationMissingElementCheck` resolves the annotation use to its local
`@interface`, collects elements with no `default` clause, and matches
them against supplied arguments: a `name = value` pair supplies `name`
and a bare single value supplies `value`. A bare value beside another
element supplies nothing (JLS 9.7.3), so `J15003` stands beside its
`J01101`. One diagnostic names every unmatched required element in
declaration order (REQ-4852). Silent when the type does not resolve to a
local `@interface`.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.annotation.missing.default.value` (one
  element), `compiler.err.annotation.missing.default.value.1` (several
  elements)
- Message:
  `"Annotation '@Tag' gives no value for 'name', which has no default. Give each listed element a value, or declare a default for it."`

### J15004 AnnotationValueWrongType

`AnnotationElementValueCheck` reads the element's declared type from the
annotation interface's item tree, resolved in that interface's scope,
and checks each supplied literal and expression made from literals under
Java assignment conversion (JLS 5.1.2 widening plus JLS 5.2 constant
narrowing of `int` and `char` values that fit `byte`, `short`, or
`char`). Signed, parenthesized, and computed literal values—including
annotations on local variables, anonymous or enum-constant members, and
lambda parameters—use the lowered annotation expression and the shared
constant evaluator and assignment conversion. It also flags a nested
annotation supplied for an element whose type is neither an annotation
interface nor an array (REQ-4853). Other values and unresolved
annotation types are handled by `J15028`–`J15035`.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.prob.found.req` (literal),
  `compiler.err.annotation.not.valid.for.type` (nested annotation)
- Message:
  `"Annotation value for 'n' must be 'int'. Provide a constant of the element type."`

### J15005 NotAnAnnotationType

An annotation `@X` whose full name resolves to a type that is not an
`@interface`—including an in-scope type parameter or a body-local class,
record, enum, or interface without crossing a static boundary—fires
(REQ-4854); `@Outer.Marker` resolves to the nested annotation `Marker`,
not `Outer`. Silent when `X` does not resolve.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.prob.found.req` (with
  `compiler.misc.inconvertible.types`)
- Message:
  `"'String' is not an annotation interface. Use an '@interface' type."`

### J15006 InvalidRepeatableAnnotation

`RepeatableAnnotationCheck` flags the second and subsequent uses of an
annotation type within one declaration's `MODIFIER_LIST`—including
annotations between a generic method's type parameters and its return
type—or at the head of a type parameter or record component, or among
the annotations on one type, when the type resolves to a local
`@interface` without `@Repeatable`. It also flags the first use when the
type is `@Repeatable` but its container declares an element other than
`value` without a default (`REQ-4855`).

Sameness is resolved type identity rather than simple name, because
generated code (such as Lombok output) places distinct `Generated`
annotations (`@javax.annotation.Generated`,
`@jakarta.annotation.Generated`, `@lombok.Generated`) on the same
declaration. Grouping is limited to single JLS 9.7.5 contexts rather
than arbitrary annotation lists, so annotations appearing as element
values (such as `@JsonAppend(attrs = { @Attr("id"), @Attr("extra") })`)
and type-use annotations on separate array dimensions (such as
`new @A String @B(1) [1] @B(2) [2]`) are not treated as repeats. Both
the repeated use and the earlier sibling must resolve, trading silence
on repeats of an unresolvable annotation type for zero false positives.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.duplicate.annotation.missing.container`,
  `compiler.err.duplicate.annotation.invalid.repeated`
- Message:
  `"'@Tag' is not repeatable here. Declare it '@Repeatable' with a matching container annotation, or remove the duplicate."`

### J15007 InvalidAnnotationElementShape

Each `@interface` element declaring a non-empty `PARAM_LIST`, a
`TYPE_PARAM_LIST`, or a `throws` clause fires (REQ-4856).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.intf.annotation.members.cant.have.params`,
  `compiler.err.intf.annotation.members.cant.have.type.params`,
  `compiler.err.throws.not.allowed.in.intf.annotation`
- Message:
  `"Annotation elements cannot declare formal parameters, type parameters, or 'throws'. Declare 'value' with no parameters."`

### J15008 PackageAnnotationOutsidePackageInfo

An annotated package declaration in a file other than
`package-info.java` fires at the first annotation (REQ-4857, JLS 7.4.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.pkg.annotations.sb.in.package-info.java`
- Message:
  `"A package declaration may be annotated only in 'package-info.java'. Move the annotation there."`

### J15009 LocalAnnotationInterface

An annotation interface declared inside a block or switch body
(including inside a field initializer) or as a member of a directly or
indirectly local or anonymous class fires over its header, from
`@interface` through its name (REQ-4858, JLS 14.3).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.annotation.decl.not.allowed.here`
- Message:
  `"An annotation interface cannot be declared locally. Declare it as a member or top-level type."`

### J15010 AnnotationInterfaceTypeParameters

An annotation interface declaring type parameters fires at its type
parameter list (REQ-4859, JLS 9.6).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.intf.annotation.cant.have.type.params`
- Message:
  `"An annotation interface cannot have type parameters. Remove them."`

### J15011 InvalidFunctionalInterfaceAnnotation

`@FunctionalInterface` (resolved to `java.lang.FunctionalInterface`) on
a class, enum, record, annotation interface, or interface whose abstract
methods (declared and inherited, excluding methods matching a public
method of `Object` and those overridden by a `default` method) do not
count to exactly one fires at the annotation (REQ-4860, JLS 9.6.4.9,
9.8). Methods are distinguished by their signature as members of the
interface, including substituted parameter types. Distinct declarations
from the same owner count as one when their substituted signatures are
override-equivalent. Equal erasures alone do not establish this
relation. The signature reader resolves source signatures in their
declaring file and class-file signatures directly in the reading class
view, then substitutes superinterface arguments in that view. A local
interface supplies its declaration kind and members through HIR to the
same shared functional-interface check. An interface whose hierarchy
cannot be read reports nothing.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.bad.functional.intf.anno.1`
- Message:
  `"'Two' is annotated '@FunctionalInterface' but is no functional interface. Give the interface exactly one abstract method, or remove the annotation."`

### J15012 DuplicateAnnotationMemberValue

An annotation use supplying a value for the same element twice fires at
the second element name (REQ-4861, JLS 9.7.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.duplicate.annotation.member.value`
- Message:
  `"Element 'min' is given a value twice in this annotation. Keep one."`

### J15013 RepeatedAnnotationTarget

A `java.lang.annotation.Target` annotation whose value lists the same
`ElementType` constant twice fires at the repetition (REQ-4862, JLS
9.6.4.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.repeated.annotation.target`
- Message:
  `"'TYPE' is listed twice in '@Target'. Remove the repetition."`

### J15014 InvalidAnnotationMemberType

An annotation interface element whose type is not a primitive type,
`String`, `Class` (or a parameterization of `Class`), an enum, an
annotation interface, or a one-dimensional array of one of those types
fires at the element's type (REQ-4863, JLS 9.6.1). The `void` return
type is invalid. Array rank includes dimensions following the method
declarator, with the diagnostic on those trailing dimensions when they
make the return type invalid. A type variable is an invalid element
type. Local classes and enums resolve to their HIR declarations.
Unresolved types are left to `J06007`.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.invalid.annotation.member.type`
- Message:
  `"Element 'any' has a type an annotation element cannot have. Use a primitive, 'String', 'Class', an enum, an annotation or a one-dimensional array of one."`

### J15015 AnnotationMemberClash

An annotation interface element with the name and parameterless shape of
a public or protected method of `Object` or
`java.lang.annotation.Annotation` (`hashCode`, `toString`,
`annotationType`, `clone`, `finalize`) fires at its name, independently
of `J15014` when its return type is also invalid for an annotation
element (REQ-4864, JLS 9.6.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.intf.annotation.member.clash`
- Message:
  `"Element 'hashCode' clashes with 'hashCode' of 'Annotation'. Rename the element."`

### J15016 JMissingDeprecatedAnnotation

A class, interface, enum, record, annotation interface, method,
constructor, field, or enum constant whose leading doc comments carry
the `@deprecated` block tag without a `@Deprecated` or
`@java.lang.Deprecated` annotation fires at its name, at each variable
declared by a field declaration, or at the keyword introducing a type
declaration (REQ-5724, JLS 9.6.4.6). A recovered declaration without an
anchor emits no warning for that missing name. It is enabled by default
from Java 9 onward (matching javac's `dep-ann` default from source
level 9) and at any release under `-Xlint:dep-ann` or `-Xlint:all`;
`-Xlint:-dep-ann` disables it (REQ-1289). A block tag starts a line
after leading `*`s and whitespace and ends at whitespace, `*`, or the
end of the comment, so `{@deprecated}` and mid-line mentions do not
trigger it. Every leading doc comment before the declaration is checked,
not only the last.

- Level: `Warning` | Lint: `dep-ann` (default on from Java 9) | Stage:
  CST validator (`vlie-syntax-check-java`)
- javac ref: `compiler.warn.missing.deprecated.annotation`
- Message:
  `"This declaration's doc comment has the '@deprecated' tag but the declaration has no '@Deprecated' annotation. Add the annotation."`

### J15017 IneffectiveDeprecatedAnnotation

An annotation resolving to `java.lang.Deprecated` on a formal parameter
(including a typed or `var` lambda parameter), exception parameter, or
local variable—including a `for` variable, enhanced `for` variable, or
try-with-resources resource—fires at each variable's name, because no
use can observe the mark (REQ-4867, JLS 9.6.4.6). A shadowed
`@interface Deprecated` that does not resolve to `java.lang.Deprecated`
is silent. An annotation resolving to `java.lang.Deprecated` on the
package declaration of a `package-info.java` fires at the package name
(at the last `.` for a qualified name), matching javac's
`Attr.attribPackage` (REQ-5720). A pattern variable is not checked by
javac, so `@Deprecated` on one is silent. An ineffective `@Deprecated`
inside an enclosing deprecated declaration (marked by `@Deprecated` or a
`@deprecated` doc tag) is suppressed (REQ-5798).

- Level: `Warning` | Lint: `deprecation` (default off, not mandatory) |
  Tag: `Unnecessary` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.warn.deprecated.annotation.has.no.effect`
- Message:
  `"'@Deprecated' has no effect on a local variable. Remove it."`
  (substituting `parameter`, `catch parameter`, or `package declaration`
  as appropriate)

### J15018 RedundantSafeVarargs

`@SafeVarargs` on a method or constructor whose varargs element type is
reifiable (a primitive, a class type with no type arguments or only
unbounded `?` wildcards, or an array of one) fires at the method's or
constructor's name (REQ-4868, JLS 9.6.4.7).

- Level: `Warning` | Lint: `varargs` (default off) | Tag: `Unnecessary`
  | Stage: CST validator (`vlie-syntax-check-java`)
- javac ref: `compiler.warn.varargs.redundant.trustme.anno`
- Message:
  `"'@SafeVarargs' is redundant here: the varargs element type is reifiable. Remove it."`

### J15019 RepeatableContainerWithoutValue

`RepeatableContainerCheck` reads `@Repeatable(C.class)` on a source
annotation interface `A`, resolves `C` in `A`'s scope, and fires at
`@Repeatable` when `C` is a source annotation interface that declares no
`value` element (REQ-5359, JLS 9.6.3). A repeated use of `A` also
reports `J15019` at each repeated annotation.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.invalid.repeatable.annotation.no.value`
- Message:
  `"Containing annotation interface 'Tags' declares no 'value' element. Declare 'Tag[] value' in 'Tags'."`

### J15020 RepeatableContainerValueType

Fires at `@Repeatable(C.class)` when the source container `C` declares
`value` with a return type other than `A[]` (REQ-5360, JLS 9.6.3). A
repeated use of `A` also reports `J15020` at each repeated annotation.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.invalid.repeatable.annotation.value.return`
- Message:
  `"Element 'value' of containing annotation interface 'Tags' must return 'Tag[]'. Change its return type."`

### J15021 RepeatableContainerElementWithoutDefault

Fires at `@Repeatable(C.class)` when the source container `C` declares
an element other than `value` with no default value, naming the last
such element as javac does (REQ-5361, JLS 9.6.3).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref:
  `compiler.err.invalid.repeatable.annotation.elem.nondefault`
- Message:
  `"Element 'origin' of containing annotation interface 'Tags' has no default value. Give it a default, or remove it."`

### J15022 RepeatableContainerRetention

Fires at `@Repeatable(C.class)` when the source container `C`'s
retention policy is shorter than `A`'s, ordered
`SOURCE < CLASS (default) < RUNTIME` (REQ-5362, JLS 9.6.3).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.invalid.repeatable.annotation.retention`
- Message:
  `"Containing annotation interface 'Tags' has retention SOURCE, shorter than the CLASS retention of 'Tag'. Give 'Tags' at least the retention of 'Tag'."`

### J15023 RepeatableContainerTarget

Fires at `@Repeatable(C.class)` when the source container `C` applies to
a target kind that `A` does not cover (REQ-5363, JLS 9.6.3). An
interface without `@Target` applies to every declaration context except
`TYPE_PARAMETER`, and to no type context, matching javac 25's reading of
JLS 9.6.4.1; `A`'s `TYPE_USE` covers `TYPE`, `ANNOTATION_TYPE`, and
`TYPE_PARAMETER`, and `TYPE` covers `ANNOTATION_TYPE`.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref:
  `compiler.err.invalid.repeatable.annotation.incompatible.target`
- Message:
  `"Containing annotation interface 'Tags' applies to more kinds of program element than 'Tag'. Narrow the '@Target' of 'Tags'."`

### J15024 RepeatableContainerNotDocumented

Fires at `@Repeatable(C.class)` when `A` is `@Documented` and its source
container `C` is not (REQ-5364, JLS 9.6.3).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.invalid.repeatable.annotation.not.documented`
- Message:
  `"Containing annotation interface 'Tags' is not '@Documented' though 'Tag' is. Annotate 'Tags' '@Documented'."`

### J15025 RepeatableContainerNotInherited

Fires at `@Repeatable(C.class)` when `A` is `@Inherited` and its source
container `C` is not (REQ-5365, JLS 9.6.3).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.invalid.repeatable.annotation.not.inherited`
- Message:
  `"Containing annotation interface 'Tags' is not '@Inherited' though 'Tag' is. Annotate 'Tags' '@Inherited'."`

### J15026 RepeatedAnnotationWithContainer

A repeatable annotation with a valid source container written more than
once on one declaration that also carries an explicit annotation of its
container fires at the container annotation (REQ-5366, JLS 9.7.5).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref:
  `compiler.err.invalid.repeatable.annotation.repeated.and.container.present`
- Message:
  `"'@Tags' is written here although the repeated annotations it contains are too. Keep the repeated annotations, or the container alone."`

### J15027 RepeatableContainerNotApplicable

A repeatable annotation with a valid source container repeated on a
declaration whose kind the container's targets do not admit, or on a
type when the repeatable interface targets `TYPE_USE` and the container
does not, fires at the first repeated annotation (REQ-5367, JLS 9.7.5).
Container declaration applicability uses the same target decision as
J15002, including the exception for inferred variables and void methods.
Javac admits an untargeted container on type parameters from Java 14.
Synthesized container applicability on record component declarations is
deferred, as in javac; the type-context rule still applies within a
component type.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.invalid.repeatable.annotation.not.applicable`
  (declaration),
  `compiler.err.invalid.repeatable.annotation.not.applicable.in.context`
  (type context)
- Message:
  `"'@Tag' is repeated where its containing annotation interface 'Tags' is not applicable. Widen the '@Target' of 'Tags', or don't repeat '@Tag'."`

### J15028 NonConstantAnnotationValue

`AnnotationElementValueCheck` checks element values of annotations whose
interface is declared in source (JLS 9.7.1). A primitive or `String`
element whose value is `null`, reads a nonconstant field or local, or
reads a callable parameter fires J15028 when the expression can convert
to the element type (REQ-5368). The check distinguishes concrete
primitive types, primitive widening and narrow numeric promotion. String
concatenation accepts known reference operands and recognizes the
platform String by resolved identity. The semantic tier reads explicit
callable header parameters and fields, including qualified fields of
local and nested classes. The HIR tier (`LocalAnnotationValueCheck`)
supplies inferred local types for body values, including `var`, pattern
and lambda bindings. The two tiers share the value-category conversion
and report each value once. A local class's field shadows the enclosing
body's same-named binding.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.attribute.value.must.be.constant`
- Message:
  `"The value of element 'value' must be a constant expression. Use a literal or a constant variable."`

### J15029 AnnotationValueNotAllowed

An annotation element value containing a method call, object creation,
lambda, method reference, assignment, increment/decrement, `instanceof`,
`switch`, or array access fires `J15029` (REQ-5369, JLS 9.7.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.expression.not.allowable.as.annotation.value`
- Message:
  `"This expression can't be an annotation element value. Use a constant expression, a class literal, an enum constant or an annotation."`

### J15030 AnnotationValueNotClassLiteral

A `Class`-typed annotation element whose value has type `Class` but is
not a class literal—such as a `Class`-typed field, a parenthesized class
literal, or a conditional expression of class literals—fires `J15030`
(REQ-5370, JLS 9.7.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.annotation.value.must.be.class.literal`
- Message:
  `"The value of element 'value' must be a class literal, such as 'String.class'."`

### J15031 AnnotationValueNotEnumConstant

An enum-typed annotation element whose value names a field of the enum's
type that is not an enum constant fires `J15031` (REQ-5371, JLS 9.7.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.enum.annotation.must.be.enum.constant`
- Message:
  `"The value of element 'mode' must be an enum constant of 'Mode'. Name the constant itself."`

### J15032 AnnotationValueNotAnnotation

An annotation-typed element supplied with any value other than an
annotation fires `J15032` (REQ-5372, JLS 9.7.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.annotation.value.must.be.annotation`
- Message:
  `"The value of element 'inner' must be an annotation '@Inner(...)'."`

### J15033 ArrayCreationInAnnotation

An array creation expression (`new T[] { ... }`) supplied as an
annotation element value fires `J15033` (REQ-5373, JLS 9.7.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.new.not.allowed.in.annotation`
- Message:
  `"'new' is not allowed in an annotation. Write the elements in braces, as '{ ... }'."`

### J15034 AnnotationArrayForNonArrayElement

An array initializer or array creation expression supplied for an
element whose type is not an array fires `J15034`, covering the
initializer from its `{` or the creation expression (REQ-5374, JLS
9.7.1).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.annotation.value.not.allowable.type`
- Message:
  `"Element 'value' is not an array, so it takes a single value, not an array."`

### J15035 UnknownAnnotationElement

An element-value pair naming no element declared by the source
annotation interface fires `J15035` at the element name (REQ-5375, JLS
9.7.1). javac reports `compiler.err.cant.resolve.location.args` for an
undeclared name, or `compiler.err.no.annotation.member` when the name
matches a method inherited from `Object` or `Annotation` (such as
`hashCode`).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.cant.resolve.location.args`,
  `compiler.err.no.annotation.member`
- Message:
  `"Annotation interface 'Range' declares no element 'low'. Use one of its elements."`

### J15036 AnnotationInterfaceExtends

An annotation interface declared with an `extends` clause fires at the
clause's first type (REQ-5376, JLS 9.6).

- Level: `Error` | Stage: CST validator (`vlie-syntax-check-java`)
- javac ref: `compiler.err.cant.extend.intf.annotation`
- Message:
  `"An annotation interface cannot extend another interface. Remove the 'extends' clause."`

### J15037 DefaultValueOutsideAnnotationInterface

A method of a class, enum, record, anonymous class, or non-annotation
interface written with a `default` value (as an annotation element is)
fires at its name (REQ-5377, JLS 9.6.2). An interface method's `default`
modifier is not a default value.

- Level: `Error` | Stage: CST validator (`vlie-syntax-check-java`)
- javac ref: `compiler.err.default.allowed.in.intf.annotation.member`
- Message:
  `"Only an annotation interface element can declare a default value. Remove 'default ...', or declare an '@interface'."`

### J15038 AnnotatedRecordPattern

An annotation ahead of a record pattern fires at the annotation and
counts as a parser-stage error (`stage = Parser`) (REQ-5378, JLS
14.30.1).

- Level: `Error` | Stage: CST validator (`vlie-syntax-check-java`,
  `stage = Parser`)
- javac ref: `compiler.err.record.patterns.annotations.not.allowed`
- Message:
  `"A record pattern cannot be annotated. Remove the annotation."`

### J15039 SafeVarargsOnNonVarargs

`@SafeVarargs` on a method or constructor with no varargs parameter
(`REQ-6029`, `REQ-6030`).

- Level: `Error` | Stage: CST validator (`vlie-syntax-check-java`)
- javac ref: `compiler.err.varargs.invalid.trustme.anno`
- Message:
  `"'@SafeVarargs' is not allowed on a method or constructor without a varargs parameter. Remove it."`

### J15043 SafeVarargsOnOverridableMethod

`@SafeVarargs` on a varargs method that can be overridden (`REQ-6029`,
`REQ-6030`).

- Level: `Error` | Stage: CST validator (`vlie-syntax-check-java`)
- javac ref: `compiler.err.varargs.invalid.trustme.anno`
- Message:
  `"'@SafeVarargs' is not allowed on a varargs method that can be overridden. Make the method static, final or private, or remove the annotation."`

### J15044 SafeVarargsOnRecordComponent

`@SafeVarargs` on a record component (`REQ-6029`, `REQ-6030`).

- Level: `Error` | Stage: CST validator (`vlie-syntax-check-java`)
- javac ref: `compiler.err.varargs.invalid.trustme.anno`
- Message:
  `"'@SafeVarargs' is not allowed on a record component, whose accessor takes no varargs. Remove it."`

### J15040 TypeAnnotationNotApplicable

An annotation of a source annotation interface whose targets lack
`TYPE_USE` (including one with no `@Target`), placed in a type context
and modifying no declaration—such as in a type argument, on an array
dimension, or on the type of an object creation—fires at the annotation
(REQ-5420, JLS 9.6.4.1, 9.7.4). Annotations in a modifier list, in an
element value, or inside an error node are skipped.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.annotation.type.not.applicable.to.type`
- Message:
  `"Annotation '@Plain' is not applicable in a type context. Add 'ElementType.TYPE_USE' to its '@Target', or move it onto a declaration."`

### J15041 InadmissibleTypeAnnotation

A field, method, parameter, or local variable modified by a
source-declared annotation that applies only as a type annotation there
(targets `TYPE_USE` and not the declaration's kind), whose declared type
is written `Outer.Inner` where `Outer` resolves to a type and `Inner` is
a static member type of `Outer`, fires once at the first such
annotation, because the annotation would annotate `Outer`, which only
scopes the name (REQ-5421, JLS 9.7.4). An annotation on a later segment
(`Outer.@A Inner`) doesn't change that, and an array type is judged by
its element type. A type with type arguments inside its name, or an
`Inner` that is a non-static inner class, is not flagged. The diagnostic
covers the annotation and records the last `.` of the type, or the last
segment's first annotation when it has one, as its reported position to
match javac.

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.type.annotation.inadmissible`
- Message:
  `"A type annotation cannot annotate 'Outer' here, because 'Outer' only qualifies 'Inner'. Write the annotation right before 'Inner', as 'Outer.@A Inner'."`

### J15042 MissingAnnotationArrayElement

An element value array initializer opening with a comma not immediately
followed by `}` fires as an empty range at the comma's end, where javac
reports the missing value (REQ-5422, JLS 9.7.1); `{,}` is a valid empty
initializer.

- Level: `Error` | Stage: parser (`vlie-parser-java`)
- javac ref: `compiler.err.annotation.missing.element.value`
- Message:
  `"An element value is missing after the opening ','. Remove the comma, or write a value before it."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                        | What the fixture shows                                                                                                                                                                                                                                                                       |
| -------- | ------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J15001` | `own-type-element`                               | an annotation interface element's type is the annotation interface itself                                                                                                                                                                                                                    |
| `J15001` | `branching-mutual-scc`                           | an earliest-declared mutual-cycle owner with two independent cyclic branches reports both branches once while suppressing duplicate and cross-linked shared-subgraph branches                                                                                                                |
| `J15001` | `own-type-as-type-argument`                      | near miss: an element of type `Class<? extends Marker>` in `Marker`                                                                                                                                                                                                                          |
| `J15001` | `array-component-cycle`                          | an annotation interface element whose array component type forms a cycle back to the annotation interface                                                                                                                                                                                    |
| `J15002` | `field-not-targeted`                             | an annotation whose `@Target` lacks `FIELD` on a field                                                                                                                                                                                                                                       |
| `J15002` | `method-not-targeted`                            | an annotation whose `@Target` lacks `METHOD` on a method                                                                                                                                                                                                                                     |
| `J15002` | `type-not-targeted`                              | an annotation whose `@Target` array lacks `TYPE` on a class                                                                                                                                                                                                                                  |
| `J15002` | `static-imported-target-constant`                | `@Target` names a statically imported bare `ElementType` constant                                                                                                                                                                                                                            |
| `J15002` | `listed-target`                                  | near miss: an annotation on each kind its `@Target` lists                                                                                                                                                                                                                                    |
| `J15002` | `no-target-annotation`                           | near miss: an annotation with no `@Target` on a field                                                                                                                                                                                                                                        |
| `J15002` | `record-component-not-targeted`                  | an annotation targeting only `TYPE` or `LOCAL_VARIABLE` on a record component                                                                                                                                                                                                                |
| `J15002` | `record-component-propagated-target`             | near miss: annotations targeting `FIELD`, `METHOD`, `PARAMETER` or `RECORD_COMPONENT` on record components, each of which a component propagates to                                                                                                                                          |
| `J15002` | `enum-constant-not-targeted`                     | an annotation targeting only `TYPE`, `METHOD` or `PARAMETER` on an enum constant, with or without a body                                                                                                                                                                                     |
| `J15002` | `enum-constant-field-target`                     | near miss: an annotation targeting `FIELD` on enum constants with arguments and with a body, `METHOD` and `FIELD` on members of the body, and `TYPE_USE` on a constant                                                                                                                       |
| `J15002` | `exception-parameter-not-targeted`               | an annotation targeting only `LOCAL_VARIABLE` or `FIELD` on a catch clause's exception parameter, single and multi-catch                                                                                                                                                                     |
| `J15002` | `exception-parameter-target`                     | near miss: an annotation targeting `PARAMETER` on an exception parameter                                                                                                                                                                                                                     |
| `J15002` | `enhanced-for-variable-not-targeted`             | an annotation targeting only `FIELD` or `PARAMETER` on an enhanced `for` variable                                                                                                                                                                                                            |
| `J15002` | `enhanced-for-variable-target`                   | near miss: an annotation targeting `LOCAL_VARIABLE` on an enhanced `for` variable                                                                                                                                                                                                            |
| `J15002` | `lambda-parameter-not-targeted`                  | an annotation targeting only `LOCAL_VARIABLE` or `FIELD` on an explicitly typed, a `var` and a second lambda parameter                                                                                                                                                                       |
| `J15002` | `lambda-parameter-target`                        | near miss: an annotation targeting `PARAMETER` on an explicitly typed and a `var` lambda parameter                                                                                                                                                                                           |
| `J15002` | `element-value-annotation`                       | near miss: an annotation targeting only `FIELD` as the element value of an annotation on a method                                                                                                                                                                                            |
| `J15002` | `package-not-targeted`                           | an annotation targeting only `TYPE` on a package declaration in `package-info.java`                                                                                                                                                                                                          |
| `J15002` | `package-targeted`                               | near miss: an annotation targeting `PACKAGE` on a package declaration                                                                                                                                                                                                                        |
| `J15002` | `module-not-targeted`                            | an annotation targeting only `PACKAGE` on a module declaration                                                                                                                                                                                                                               |
| `J15002` | `module-targeted`                                | near miss: an annotation targeting `MODULE` on a module declaration                                                                                                                                                                                                                          |
| `J15002` | `after-type-parameters-not-targeted`             | an annotation targeting only `FIELD` between a generic method's type parameters and its result                                                                                                                                                                                               |
| `J15002` | `after-type-parameters-targeted`                 | near miss: annotations targeting `METHOD`, `TYPE_USE`, both or nothing between a generic method's type parameters and its result, in a class and an interface                                                                                                                                |
| `J15002` | `pattern-variable-not-targeted`                  | an annotation targeting only `FIELD`, `PARAMETER` or `METHOD` and `TYPE` on a type pattern's variable, top level, in a record pattern and in a case label                                                                                                                                    |
| `J15002` | `pattern-variable-target`                        | near miss: an annotation targeting `LOCAL_VARIABLE` on a type pattern's variable, explicitly typed and `var`                                                                                                                                                                                 |
| `J15002` | `unnamed-pattern-annotation`                     | near miss: an annotation targeting only `PARAMETER` on an unnamed pattern                                                                                                                                                                                                                    |
| `J15002` | `shadowed-target`                                | near miss: a custom `TYPE.Target` marker does not restrict its annotated interface                                                                                                                                                                                                           |
| `J15002` | `empty-target`                                   | an annotation carrying `@Target({})` rejected on every declaration site                                                                                                                                                                                                                      |
| `J15002` | `type-use-needs-type`                            | a `@Target(TYPE_USE)`-only annotation rejected on a `void` method and an inferred `var` local where no type is written                                                                                                                                                                       |
| `J15003` | `no-value-supplied`                              | a use supplies no value for the one required element                                                                                                                                                                                                                                         |
| `J15003` | `only-defaulted-element-supplied`                | a use supplies only the element that has a default                                                                                                                                                                                                                                           |
| `J15003` | `one-of-two-required-supplied`                   | a use supplies one of two required elements                                                                                                                                                                                                                                                  |
| `J15003` | `every-element-defaulted-or-supplied`            | near miss: each element has a default or a supplied value                                                                                                                                                                                                                                    |
| `J15003` | `unnamed-pattern-annotation`                     | near miss: an annotation with a required element and no value on an unnamed pattern, which javac discards                                                                                                                                                                                    |
| `J15004` | `string-for-integral-element`                    | a string literal for an `int` element                                                                                                                                                                                                                                                        |
| `J15004` | `integral-for-boolean-element`                   | an integer literal for a `boolean` element                                                                                                                                                                                                                                                   |
| `J15004` | `integral-for-string-element`                    | an integer literal for a `String` element                                                                                                                                                                                                                                                    |
| `J15004` | `matching-literal-kinds`                         | near miss: an `int`, a `String` and a `boolean` literal for elements of those types                                                                                                                                                                                                          |
| `J15004` | `integral-widened-to-floating`                   | near miss: an integer literal for a `double` element                                                                                                                                                                                                                                         |
| `J15004` | `int-constant-narrowed-to-char`                  | near miss: an `int` or `char` constant literal narrowed to `char`, `byte`, or `short` in range (JLS 5.2)                                                                                                                                                                                     |
| `J15004` | `int-constant-out-of-char-range`                 | an out-of-range `int` literal or a `long` literal supplied for a `char` element (JLS 5.2)                                                                                                                                                                                                    |
| `J15004` | `folded-negative-out-of-byte-range`              | a folded negative integer constant out of `byte` range on a local variable and a lambda parameter                                                                                                                                                                                            |
| `J15004` | `wraparound-and-unicode-boundaries`              | folded `int` and `long` overflow wraparound and `char` `0`/`0xFFFF`/`-1`/`0x10000` boundaries, including non-BMP trivia and `\u` escapes                                                                                                                                                     |
| `J15004` | `unnamed-pattern-annotation`                     | near miss: a string literal for an `int` element of an annotation on an unnamed pattern, which javac discards                                                                                                                                                                                |
| `J15005` | `source-class`                                   | `@` names a class declared in source                                                                                                                                                                                                                                                         |
| `J15005` | `type-variable-and-local-class`                  | `@` names an in-scope type parameter or a local class                                                                                                                                                                                                                                        |
| `J15005` | `source-interface`                               | `@` names an interface declared in source                                                                                                                                                                                                                                                    |
| `J15005` | `source-enum`                                    | `@` names an enum declared in source                                                                                                                                                                                                                                                         |
| `J15005` | `jdk-class`                                      | `@` names a JDK class                                                                                                                                                                                                                                                                        |
| `J15005` | `enclosing-class-of-nested-annotation`           | `@` names the class that encloses a nested annotation interface                                                                                                                                                                                                                              |
| `J15005` | `nested-annotation-shadows-class`                | near miss: inside a class body, a nested annotation interface shadows a top-level class of its name                                                                                                                                                                                          |
| `J15005` | `member-class-outside-its-scope`                 | near miss: a class's member class doesn't shadow the annotation that modifies the class                                                                                                                                                                                                      |
| `J15005` | `unnamed-pattern-annotation`                     | near miss: `@` names a JDK class on an unnamed pattern, which javac discards                                                                                                                                                                                                                 |
| `J15006` | `repeat-on-type`                                 | an annotation with no `@Repeatable` twice on a class                                                                                                                                                                                                                                         |
| `J15006` | `repeat-on-field`                                | an annotation with no `@Repeatable` twice on a field                                                                                                                                                                                                                                         |
| `J15006` | `repeat-on-method`                               | an annotation with no `@Repeatable` three times on a method                                                                                                                                                                                                                                  |
| `J15006` | `repeat-on-lambda-parameter`                     | an annotation with no `@Repeatable` twice on typed and `var` lambda parameters                                                                                                                                                                                                               |
| `J15006` | `nested-annotation-type`                         | a nested annotation interface with no `@Repeatable` twice, by its qualified name                                                                                                                                                                                                             |
| `J15006` | `repeated-after-type-parameters`                 | an annotation with no `@Repeatable` among a generic method's modifiers and again between its type parameters and its result                                                                                                                                                                  |
| `J15006` | `repeatable-declared`                            | near miss: an annotation declared `@Repeatable` twice on a class                                                                                                                                                                                                                             |
| `J15006` | `element-value-annotations`                      | near miss: one annotation twice as element values of another                                                                                                                                                                                                                                 |
| `J15006` | `same-simple-name-other-type`                    | near miss: two annotation interfaces of one simple name from different packages                                                                                                                                                                                                              |
| `J15006` | `shadowed-repeatable`                            | a custom `Repeatable` annotation does not allow repetition                                                                                                                                                                                                                                   |
| `J15006` | `unnamed-pattern-annotations`                    | near miss: an annotation with no `@Repeatable` twice on an unnamed pattern, which javac discards                                                                                                                                                                                             |
| `J15007` | `formal-parameters`                              | an annotation interface element declares formal parameters                                                                                                                                                                                                                                   |
| `J15007` | `type-parameters`                                | an annotation interface element declares type parameters                                                                                                                                                                                                                                     |
| `J15007` | `throws-clause`                                  | an annotation interface element declares `throws`                                                                                                                                                                                                                                            |
| `J15008` | `annotated-package-in-an-ordinary-file`          | `@Deprecated package shapes;` in `Square.java`                                                                                                                                                                                                                                               |
| `J15008` | `annotation-in-package-info`                     | near miss: the same annotated package declaration in `package-info.java`                                                                                                                                                                                                                     |
| `J15009` | `annotation-interface-in-a-method`               | an `@interface` declared in a method body                                                                                                                                                                                                                                                    |
| `J15009` | `field-initializer-switch-local-annotation`      | an `@interface` declared inside a field initializer's `switch` block                                                                                                                                                                                                                         |
| `J15009` | `member-annotation-interface`                    | near miss: an `@interface` member of a class and of a nested class                                                                                                                                                                                                                           |
| `J15009` | `indirectly-local`                               | an `@interface` nested inside a local class, an anonymous class, or an enum constant body                                                                                                                                                                                                    |
| `J15010` | `annotation-interface-with-a-type-parameter`     | `@interface Tagged<T>`                                                                                                                                                                                                                                                                       |
| `J15010` | `annotation-interface-without-type-parameters`   | near miss: an `@interface` with a `Class<?>` element                                                                                                                                                                                                                                         |
| `J15010` | `generic-interface`                              | a generic `@interface` declared inside a local context reporting both placement and type-parameter errors                                                                                                                                                                                    |
| `J15011` | `interface-without-an-abstract-method`           | `@FunctionalInterface` on an empty interface                                                                                                                                                                                                                                                 |
| `J15011` | `interface-with-two-abstract-methods`            | `@FunctionalInterface` on an interface declaring two abstract methods                                                                                                                                                                                                                        |
| `J15011` | `class-annotated-as-functional`                  | `@FunctionalInterface` on a class                                                                                                                                                                                                                                                            |
| `J15011` | `one-abstract-method`                            | near miss: one abstract method beside defaults, statics and `Object` methods, one inherited from `Function`, and one redeclared from a superinterface                                                                                                                                        |
| `J15011` | `local-class`                                    | `@FunctionalInterface` on a body-local class                                                                                                                                                                                                                                                 |
| `J15011` | `local-empty`                                    | `@FunctionalInterface` on a body-local interface with no abstract methods                                                                                                                                                                                                                    |
| `J15011` | `local-several`                                  | `@FunctionalInterface` on a body-local interface with two abstract methods                                                                                                                                                                                                                   |
| `J15012` | `element-given-twice`                            | `@Range(min = 1, max = 2, min = 3)`                                                                                                                                                                                                                                                          |
| `J15012` | `each-element-once`                              | near miss: `@Range(min = 1, max = 2)`                                                                                                                                                                                                                                                        |
| `J15013` | `target-listed-twice`                            | `@Target({TYPE, METHOD, TYPE})`                                                                                                                                                                                                                                                              |
| `J15013` | `distinct-targets`                               | near miss: `@Target({TYPE, METHOD, TYPE_USE})`                                                                                                                                                                                                                                               |
| `J15014` | `object-element`                                 | an element of type `Object`                                                                                                                                                                                                                                                                  |
| `J15014` | `interface-element`                              | an element of type `List<String>`                                                                                                                                                                                                                                                            |
| `J15014` | `void-element`                                   | an element declared with `void`                                                                                                                                                                                                                                                              |
| `J15014` | `two-dimensional-array-element`                  | an element of type `int[][]`                                                                                                                                                                                                                                                                 |
| `J15014` | `allowed-element-types`                          | near miss: `int`, `String`, `Class<?>`, an enum, an annotation and `long[]` elements                                                                                                                                                                                                         |
| `J15014` | `clashing-object-element-return`                 | annotation elements clashing with `Object` methods whose return types are also invalid                                                                                                                                                                                                       |
| `J15014` | `invalid-body-class-member-type`                 | annotation elements returning a body-local class, interface, or record rather than a local enum or annotation                                                                                                                                                                                |
| `J15014` | `invalid-type-variable-member-type`              | annotation elements returning an in-scope type variable                                                                                                                                                                                                                                      |
| `J15015` | `element-named-hash-code`                        | an element `int hashCode`                                                                                                                                                                                                                                                                    |
| `J15015` | `clashing-element-with-invalid-return`           | annotation elements clashing with `clone` and `hashCode` also carrying invalid return types                                                                                                                                                                                                  |
| `J15015` | `element-named-to-string`                        | an element `String toString`                                                                                                                                                                                                                                                                 |
| `J15015` | `element-named-protected-object-method`          | an annotation element named `clone` or `finalize`                                                                                                                                                                                                                                            |
| `J15015` | `element-names-no-object-method`                 | near miss: elements `hash` and `text`                                                                                                                                                                                                                                                        |
| `J15016` | `deprecated-tag-without-annotation`              | a class, a method, a constructor, a two-variable field, an enum constant, an interface and a record carry `@deprecated` in their doc comment and no annotation                                                                                                                               |
| `J15016` | `tag-in-an-earlier-doc-comment`                  | the tag is in the first of two doc comments before a method                                                                                                                                                                                                                                  |
| `J15016` | `annotated-or-no-block-tag`                      | near miss: `@Deprecated` and `@java.lang.Deprecated` with the tag, a mid-line mention, `{@deprecated}`, `@deprecatedSoon`, a plain block comment and a local variable                                                                                                                        |
| `J15016` | `after-failed-parse`                             | a `@deprecated` tag without the annotation in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                            |
| `J15016` | `below-release-9-without-the-lint`               | near miss: a class, a method and a field with the tag and no annotation at release 8 with no `-Xlint` option                                                                                                                                                                                 |
| `J15016` | `below-release-9-lint-on`                        | the same declarations at release 8 with `-Xlint:dep-ann`                                                                                                                                                                                                                                     |
| `J15016` | `lint-all-wins-over-none`                        | a class and a method at release 8 with `-Xlint:all,-deprecation -Xlint:none`                                                                                                                                                                                                                 |
| `J15016` | `lint-turned-off-by-the-build`                   | near miss: a class and a method with `-Xlint:-dep-ann`                                                                                                                                                                                                                                       |
| `J15017` | `deprecated-on-local-or-parameter`               | with `-Xlint:deprecation`, `@Deprecated` on a method parameter, a typed or `var` lambda parameter (with untyped lambda parameter near misses), a local and a `for` variable                                                                                                                  |
| `J15017` | `deprecated-on-catch-foreach-resource`           | with `-Xlint:deprecation`, `@Deprecated` on an exception parameter, a multi-catch one, an enhanced `for` variable with comments among its modifiers, and a resource; near miss: two pattern variables                                                                                        |
| `J15017` | `deprecated-on-member`                           | near miss: `@Deprecated` on a field and a method                                                                                                                                                                                                                                             |
| `J15017` | `inside-deprecated-declaration`                  | near miss: `@Deprecated` on a parameter, a lambda parameter, and a local of a method `@Deprecated` deprecates, on a parameter of one a doc comment's `@deprecated` tag deprecates, and on one of a method of a deprecated class (REQ-5798)                                                   |
| `J15017` | `deprecated-annotation-not-java-lang-deprecated` | near miss: `@Deprecated` on typed and `var` lambda parameters naming a nested `@interface Deprecated`                                                                                                                                                                                        |
| `J15017` | `after-failed-parse`                             | `@Deprecated` on a parameter in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                          |
| `J15017` | `deprecated-package-declaration`                 | `@Deprecated` on the package of a `package-info.java`, with a simple name, a qualified name and one split across lines, and `@java.lang.Deprecated(forRemoval = true)` beside another annotation                                                                                             |
| `J15017` | `package-deprecation-suppressed`                 | near miss: `@SuppressWarnings("deprecation")` on the same package declaration                                                                                                                                                                                                                |
| `J15017` | `package-annotation-not-java-lang-deprecated`    | near miss: `@Deprecated` naming a same-package annotation type `Deprecated`                                                                                                                                                                                                                  |
| `J15017` | `without-warnings`                               | near miss: `@Deprecated` on a parameter and a local with `-Xlint:deprecation -nowarn`, because javac logs this warning as one that is not mandatory                                                                                                                                          |
| `J15018` | `reifiable-varargs-element`                      | with `-Xlint:varargs`, `@SafeVarargs` on `int...`, `String...` and `List<?>...`                                                                                                                                                                                                              |
| `J15018` | `non-reifiable-varargs-element`                  | near miss: `@SafeVarargs` on `T...` and `List<String>...`                                                                                                                                                                                                                                    |
| `J15018` | `after-failed-parse`                             | `@SafeVarargs` on `int...` in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                            |
| `J15003` | `several-required-missing`                       | a use supplies neither of two required elements, reported once                                                                                                                                                                                                                               |
| `J15003` | `bare-value-beside-another-element`              | `@Named("a", size = 1)`: a value without a name beside another element supplies no `value`, and `J01101` reports it                                                                                                                                                                          |
| `J15004` | `annotation-for-non-annotation-element`          | `@Count(@Deprecated)` for an `int` element                                                                                                                                                                                                                                                   |
| `J15006` | `container-element-without-default`              | a `@Repeatable` annotation repeated whose container has an element without a default, at the first use                                                                                                                                                                                       |
| `J15006` | `declaration-heads`                              | a non-repeatable annotation repeated on a type parameter head and on a record component head                                                                                                                                                                                                 |
| `J15019` | `container-without-value`                        | a container with no `value`, at `@Repeatable` and at each repeated use                                                                                                                                                                                                                       |
| `J15020` | `value-not-an-array-of-the-repeatable-type`      | containers whose `value` returns `String` and the repeatable type itself, at `@Repeatable` and at each repeated use                                                                                                                                                                          |
| `J15021` | `element-without-default`                        | a container with an element `origin` and no default                                                                                                                                                                                                                                          |
| `J15022` | `shorter-default-retention`                      | a `RUNTIME` repeatable type whose container has no `@Retention`                                                                                                                                                                                                                              |
| `J15022` | `shorter-explicit-retention`                     | a container with `SOURCE` retention for a repeatable type of the default retention                                                                                                                                                                                                           |
| `J15023` | `container-adds-a-target`                        | a `METHOD` repeatable type with a `METHOD` and `FIELD` container                                                                                                                                                                                                                             |
| `J15023` | `container-without-target`                       | a `METHOD` repeatable type with a container with no `@Target`                                                                                                                                                                                                                                |
| `J15023` | `container-targets-a-type-parameter`             | a repeatable type with no `@Target` and a `TYPE_PARAMETER` container                                                                                                                                                                                                                         |
| `J15023` | `covered-targets`                                | near miss: `TYPE_USE` covering `TYPE`, `TYPE_PARAMETER` and `ANNOTATION_TYPE`, `TYPE` covering `ANNOTATION_TYPE`, and no `@Target` covering `MODULE` and `PACKAGE`                                                                                                                           |
| `J15024` | `container-not-documented`                       | a `@Documented` repeatable type with a container that isn't                                                                                                                                                                                                                                  |
| `J15024` | `container-documented-and-inherited`             | near miss: a valid container repeated on a class, a method and a field and on a type argument, and written beside one annotation                                                                                                                                                             |
| `J15025` | `container-not-inherited`                        | an `@Inherited` repeatable type with a container that isn't                                                                                                                                                                                                                                  |
| `J15026` | `container-after-repeats`                        | `@Tag @Tag @Tags({})` on a method                                                                                                                                                                                                                                                            |
| `J15026` | `container-before-repeats`                       | `@Tags({}) @Tag @Tag` on a method                                                                                                                                                                                                                                                            |
| `J15026` | `container-beside-one-annotation`                | near miss: `@Tag("c") @Tags({})`, a container written beside a single annotation of its repeatable type                                                                                                                                                                                      |
| `J15027` | `container-not-applicable-on-declaration`        | a repeat on a method of a type whose container targets only `FIELD`                                                                                                                                                                                                                          |
| `J15027` | `container-not-applicable-in-type-context`       | a type-use repeat in a type argument whose container targets only `METHOD`                                                                                                                                                                                                                   |
| `J15027` | `container-applicable`                           | near miss: repeats on a class, a field and a type argument whose containers apply there                                                                                                                                                                                                      |
| `J15027` | `container-needs-type`                           | a `@Repeatable` annotation repeated on a `void` method or `var` local when its container targets only `TYPE_USE`                                                                                                                                                                             |
| `J15028` | `non-final-field`                                | a non-final static field for an `int` element                                                                                                                                                                                                                                                |
| `J15028` | `non-constant-operand`                           | a non-final field as an operand of `+` for an `int` and a `String` element                                                                                                                                                                                                                   |
| `J15028` | `local-or-parameter-in-body`                     | in a method body, a local that isn't `final` and a parameter for an `int` element, a `String` local for a `String` element, and a local as an operand of `+`                                                                                                                                 |
| `J15028` | `local-kinds`                                    | a `var` local, a `for` `var`, a record-pattern binding, a parameter of an anonymous class's method and a lambda parameter as an `int` element's value                                                                                                                                        |
| `J15028` | `callable-header-parameter`                      | a constructor, method, or parameter annotation and an unshadowed outer expression-lambda parameter inside an anonymous class body, while an inner `static final` field shadows the outer lambda parameter                                                                                    |
| `J15028` | `inferred-lambda-anonymous-field`                | an unshadowed inferred `(n)` or `(var n)` expression-lambda parameter read by an annotation on an anonymous class field (HIR tier), while an inner `static final` field shadows it                                                                                                           |
| `J15028` | `qualified-local-field`                          | a non-final static field on a body-local class or its nested class read as an annotation element value                                                                                                                                                                                       |
| `J15028` | `reference-concatenation`                        | a `"" + ref` concatenation with a non-constant reference variable supplied for a `String` annotation element                                                                                                                                                                                 |
| `J15028` | `constant-local-in-body`                         | near miss: `final` locals with constant initializers for an `int` and a `String` element, and one as an operand beside a constant field                                                                                                                                                      |
| `J15028` | `null-for-string`                                | `null` for a `String` element                                                                                                                                                                                                                                                                |
| `J15028` | `constant-variable`                              | near miss: an own, a qualified, a library and an inherited constant, a folded expression, a cast and a concatenation                                                                                                                                                                         |
| `J15028` | `plugin-constant-variable`                       | near miss: a `@FieldNameConstants` field Lombok adds, holding its field's name, as an element value and as `switch` labels beside the source field's own initializer                                                                                                                         |
| `J15028` | `text-block-value`                               | near miss: a text block, one with escapes and a line continuation, one in an array value and one concatenated with a text-block constant, each a string literal (JLS 3.10.6)                                                                                                                 |
| `J15028` | `nonconstant-operators-casts-and-div-zero`       | integral division or remainder by zero (literal, folded, or constant field), relational, equality, logical, ternary conditional (including wrapper unboxing), and JLS-valid primitive/reference cast expressions over non-constant fields, while floating-point division by zero is constant |
| `J15029` | `method-call`                                    | `System.getProperty(...)`, `Mode.valueOf(...)` and a call taking a lambda as values                                                                                                                                                                                                          |
| `J15029` | `array-access`                                   | `VALUES[0]` as a value                                                                                                                                                                                                                                                                       |
| `J15029` | `increment`                                      | `counter++` as a value                                                                                                                                                                                                                                                                       |
| `J15030` | `class-typed-field`                              | a `Class<?>` constant for a `Class` element                                                                                                                                                                                                                                                  |
| `J15030` | `parenthesized-class-literal`                    | `(Holder.class)` for a `Class` element                                                                                                                                                                                                                                                       |
| `J15030` | `class-literals`                                 | near miss: `int.class`, `int[].class`, a qualified class literal and an array of class literals                                                                                                                                                                                              |
| `J15031` | `enum-typed-field`                               | a `static final` field of the enum's type for an enum element                                                                                                                                                                                                                                |
| `J15031` | `enum-constant`                                  | near miss: an enum constant and an array of them                                                                                                                                                                                                                                             |
| `J15032` | `non-annotation-for-annotation-element`          | a string literal for an annotation-typed element                                                                                                                                                                                                                                             |
| `J15032` | `nested-annotation`                              | near miss: a nested annotation and an array of them                                                                                                                                                                                                                                          |
| `J15033` | `array-creation-for-array-element`               | `new int[] { 1, 2, 3 }` for an `int[]` element                                                                                                                                                                                                                                               |
| `J15033` | `array-creation-for-non-array-element`           | `new int[] { 1 }` for an `int` element, with J15034                                                                                                                                                                                                                                          |
| `J15034` | `braces-for-non-array-element`                   | `{1}` for an `int` element                                                                                                                                                                                                                                                                   |
| `J15034` | `array-creation-for-non-array-element`           | `new int[] { 1 }` for an `int` element                                                                                                                                                                                                                                                       |
| `J15034` | `single-value-for-array-element`                 | near miss: a single value, `{}` and a trailing comma for an `int[]` element                                                                                                                                                                                                                  |
| `J15035` | `undeclared-element`                             | `@Range(low = 1)` where `Range` declares `min` and `max`                                                                                                                                                                                                                                     |
| `J15035` | `inherited-method-name`                          | `@Range(hashCode = 1)`                                                                                                                                                                                                                                                                       |
| `J15035` | `declared-element`                               | near miss: declared element names, and a library annotation's                                                                                                                                                                                                                                |
| `J15036` | `extends-clause`                                 | `@interface Derived extends Base`                                                                                                                                                                                                                                                            |
| `J15036` | `no-extends-clause`                              | near miss: an annotation interface without the clause and an interface with one                                                                                                                                                                                                              |
| `J15037` | `default-value-in-interface`                     | `String value default "";` in an interface                                                                                                                                                                                                                                                   |
| `J15037` | `default-value-in-annotation-interface`          | near miss: default values in an annotation interface and an interface's `default` method                                                                                                                                                                                                     |
| `J15038` | `annotated-record-pattern`                       | `o instanceof @Deprecated Point(int x, int y)`                                                                                                                                                                                                                                               |
| `J15038` | `annotated-type-pattern`                         | near miss: an annotation on a type pattern nested in a record pattern                                                                                                                                                                                                                        |
| `J15039` | `fixed-arity-method`                             | `@SafeVarargs` on a static method taking `String[]`                                                                                                                                                                                                                                          |
| `J15043` | `overridable-varargs-method`                     | `@SafeVarargs` on an instance varargs method                                                                                                                                                                                                                                                 |
| `J15039` | `fixed-arity-constructor`                        | `@SafeVarargs` on a constructor taking an `int`                                                                                                                                                                                                                                              |
| `J15044` | `record-component`                               | `@SafeVarargs` on a varargs record component                                                                                                                                                                                                                                                 |
| `J15039` | `non-overridable-varargs`                        | near miss: static, final and private varargs methods, a varargs constructor, and private and static interface methods                                                                                                                                                                        |
| `J15040` | `no-target-in-type-argument`                     | an annotation with no `@Target` in `List<@Plain String>`                                                                                                                                                                                                                                     |
| `J15040` | `declaration-target-on-array-type`               | a `FIELD` annotation on an array dimension                                                                                                                                                                                                                                                   |
| `J15040` | `no-target-in-object-creation`                   | an annotation with no `@Target` in `new @Plain Object`                                                                                                                                                                                                                                       |
| `J15040` | `type-use-target`                                | near miss: `TYPE_USE` annotations in those places, and annotations with no `@Target` on a field, a type parameter and a parameter                                                                                                                                                            |
| `J15040` | `element-default-value`                          | near miss: an annotation with no `TYPE_USE` target as an annotation element's default value, alone and in an array, which is an element value and no type context (JLS 9.6.2)                                                                                                                |
| `J15041` | `static-member-type`                             | `@Use Outer.Inner field` where `Inner` is a member interface                                                                                                                                                                                                                                 |
| `J15041` | `annotated-member-type`                          | `@Use Outer.@Use Inner field`, and the same type as an array's element                                                                                                                                                                                                                       |
| `J15041` | `admissible-type-annotation`                     | near miss: `@Use Outer`, `Outer.@Use Inner`, an inner class `Owner.Member`, and an annotation also applicable to the field                                                                                                                                                                   |
| `J15041` | `static-member-type-on-lambda-parameter`         | multiple type-only annotations `@Use @Use2 Outer.Inner x` on a lambda parameter, reported on the first type-only annotation                                                                                                                                                                  |
| `J15041` | `admissible-type-annotation-on-lambda-parameter` | near miss: `Outer.@Use Inner x` and `@DeclAndUse Outer.Inner x` on lambda parameters                                                                                                                                                                                                         |
| `J15042` | `comma-before-first-value`                       | `@SuppressWarnings({, "unchecked"})`                                                                                                                                                                                                                                                         |
| `J15042` | `lone-comma`                                     | near miss: `@SuppressWarnings({,})`                                                                                                                                                                                                                                                          |

## Failure paths

Each failure keeps the annotated declaration usable so a bad annotation
never masks it.

| Code     | Recovery                                                                                         |
| -------- | ------------------------------------------------------------------------------------------------ |
| `J15001` | break the cycle, pin the element type to `TypeKind::Error`, keep the rest of the annotation type |
| `J15002` | drop the offending annotation                                                                    |
| `J15003` | treat missing elements as defaulted to `TypeKind::Error` and keep the annotation                 |
| `J15004` | pin the value to `TypeKind::Error`                                                               |
| `J15005` | drop the annotation and keep the declaration                                                     |
| `J15006` | keep the first annotation                                                                        |
| `J15007` | enter the element with a corrected no-parameter shape                                            |
