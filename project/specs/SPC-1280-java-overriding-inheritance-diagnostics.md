---
id: SPC-1280
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-6894,
    REQ-6892,
    REQ-5723,
    REQ-6884,
    REQ-6869,
    REQ-5446,
    REQ-5447,
    REQ-5448,
    REQ-5449,
    REQ-5450,
    REQ-4763,
    REQ-5689,
    REQ-4766,
    REQ-4767,
    REQ-4750,
    REQ-4751,
    REQ-4752,
    REQ-4753,
    REQ-4754,
    REQ-4755,
    REQ-4756,
    REQ-6846,
    REQ-4758,
    REQ-4759,
    REQ-4760,
    REQ-4761,
    REQ-9739,
    REQ-9756,
    REQ-9757,
    REQ-5462,
    REQ-5623,
    REQ-6828,
    REQ-6829,
    REQ-5763,
  ]
---

# Java overriding and inheritance diagnostics (theme 13)

## Status

Theme `13` implements **30** diagnostic codes (`J13001`–`J13030`) and
has **0** reserved codes: **25** errors and **5** warnings (`J13015` and
`J13018` in `unchecked`; `J13016`, `J13017` and `J13025` in `overrides`,
all off by default). The **192** gold fixtures in theme `13` count once
for each code they name in the table below.

- **Emitting crates:** `vlie-analysis-inheritance-java`
  (`inheritance.rs`,
  `inheritance/{abstract_methods,conflicts,cycles,hierarchy,members,overrides}.rs`,
  `name_clash.rs`) for `J13001`–`J13005`, `J13007`–`J13014`, and
  `J13016`–`J13030`; `vlie-analysis-declarations-java` (`checked.rs` for
  `J13006` and `J13015`, `redeclaration/members.rs` for type-parameter
  `J13001`).

| Code     | Variant                             | Level   | Lint        | Stage      | Emitting crate                                                      | Fixtures |
| -------- | ----------------------------------- | ------- | ----------- | ---------- | ------------------------------------------------------------------- | -------- |
| `J13001` | `CyclicInheritance`                 | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`, `vlie-analysis-declarations-java` | 6        |
| `J13002` | `InheritsGenericWithDifferentArgs`  | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 5        |
| `J13003` | `RepeatedInterface`                 | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 10       |
| `J13004` | `OverrideIncompatibleReturn`        | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 17       |
| `J13005` | `OverrideWeakerAccess`              | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 9        |
| `J13006` | `OverrideThrowsBroaderChecked`      | Error   | —           | `Semantic` | `vlie-analysis-declarations-java`                                   | 15       |
| `J13007` | `OverridesFinalStaticOrPrivate`     | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 5        |
| `J13008` | `AbstractMethodNotImplemented`      | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 32       |
| `J13009` | `NameClashSameErasure`              | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 6        |
| `J13010` | `InheritsUnrelatedDefaults`         | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 13       |
| `J13026` | `InheritsDefaultAndAbstract`        | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 4        |
| `J13027` | `InheritsIncompatibleReturns`       | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 2        |
| `J13011` | `CannotInheritFromFinal`            | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 5        |
| `J13028` | `CannotInheritFromAnonymous`        | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 2        |
| `J13012` | `NotAnOverride`                     | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 19       |
| `J13013` | `InstanceMethodOverridesStatic`     | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 5        |
| `J13029` | `StaticMethodHidesInstance`         | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 4        |
| `J13014` | `StaticMethodAnnotatedOverride`     | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 2        |
| `J13015` | `UncheckedOverrideThrows`           | Warning | `unchecked` | `Semantic` | `vlie-analysis-declarations-java`                                   | 5        |
| `J13016` | `EqualsWithoutHashCode`             | Warning | `overrides` | `Semantic` | `vlie-analysis-inheritance-java`                                    | 7        |
| `J13017` | `OverrideDropsVarargs`              | Warning | `overrides` | `Semantic` | `vlie-analysis-inheritance-java`                                    | 4        |
| `J13025` | `OverrideAddsVarargs`               | Warning | `overrides` | `Semantic` | `vlie-analysis-inheritance-java`                                    | 1        |
| `J13018` | `UncheckedOverrideReturn`           | Warning | `unchecked` | `Semantic` | `vlie-analysis-inheritance-java`                                    | 6        |
| `J13019` | `DefaultOverridesObjectMember`      | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 3        |
| `J13020` | `AnonymousDiamondMethodNotOverride` | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 7        |
| `J13021` | `ConcreteMethodsCollide`            | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 2        |
| `J13022` | `InheritedReturnTypesCollide`       | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 3        |
| `J13023` | `InheritedNameClash`                | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 13       |
| `J13024` | `InheritedMethodsNameClash`         | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 2        |
| `J13030` | `InheritedStaticNameClash`          | Error   | —           | `Semantic` | `vlie-analysis-inheritance-java`                                    | 1        |

## Scope

Theme `13` covers Java inheritance- and override-legality diagnostics
(`J13001`–`J13030`): cyclic inheritance, conflicting generic supertype
parameterizations, repeated interfaces, incompatible return types,
weaker access privileges, broadened checked exceptions, overriding
`final` methods, unimplemented abstract methods, same-erasure name
clashes (same-class and inherited), concrete and return-type inheritance
conflicts, inheriting from `final` or anonymous classes, invalid
`@Override` annotations, static/instance override mismatches, default
methods overriding `Object` members, non-overriding methods in diamond
anonymous classes, `equals` without `hashCode`, varargs override
mismatches, and unchecked override `throws` and return conversions.

## Boundary

- Every code runs as a `Semantic`-stage visitor in `vlie-analysis` over
  the typed model, pairing each member with the supertype members it
  overrides or hides; none is produced while typing an expression.
  Declaration-relationship checks belong in `vlie-analysis` rather than
  item-tree construction (item trees stay single-file without cross-file
  Salsa dependencies), syntax analysis (resolved declarations and
  supertypes are required), or the body-inference walk (no expression
  types are needed; rules that require expression types, such as
  `J07004`, live in `vlie-inference-bodies`).
- Semantic checks resolve a top-level or member class's own `TypeId`
  from its package and enclosing class names when it has a source class
  path (`semantic::common::declared_class`). Local classes and members
  of local or anonymous classes use the declaration sites HIR records.
  The class's simple name inside its body can denote an inherited member
  type (JLS 6.4.1, 8.5, `REQ-6869`).
- All thirty codes run on Java declarations. The overridden method can
  come from another language or a class file. Explicit methods in local,
  anonymous, and enum constant bodies are paired using their actual HIR
  member indexes. Source related locations identify the selected
  overridden declaration, including methods of local supertypes.
- Override pairing compares names and parameter erasures as members of
  the subclass. Generic subsignatures use the method variables in
  declaration order. A static mismatch ends comparison of that pair.
  Each overridden method supplies its own `throws` contract, so two
  targets can produce different diagnostics on the same override.
- Exact duplicate methods are redeclarations handled outside `J13009`
  (theme `05`).
- Every code except `J13015`–`J13018` and `J13025` has `Error` severity.
  `J13015` and `J13018` are warnings in `unchecked`, and `J13016`,
  `J13017` and `J13025` are warnings in `overrides`—all off by default
  without `-Xlint`.

## Behaviour

### Inherited methods and supertype identity

The override and hiding rules of JLS 8.4.8 apply to every inherited
method, regardless of return type or `static` modifier (`REQ-9739`). For
each type, inheritance analysis computes its inherited methods—excluding
`private` methods and static interface methods, and reading library
supertypes from stubs identically to source members—and checks JLS
8.4.8.1–8.4.8.3:

- An instance method cannot override a static method, and a static
  method cannot hide an instance method (`J13013`).
- `@Override` on a static method is an error (`J13014`, JLS 9.6.4.4).
- Return types must be substitutable (JLS 8.4.8.3) across primitive,
  `void`, and generic returns, substituting the subclass's supertype
  arguments (`J13004`).
- `private` supertype methods are never inherited, so a subclass method
  matching a `private final` superclass method never triggers `J13007`.
- Unimplemented abstract methods are checked across library supertypes
  as well (`J13008`, JLS 8.1.1.1).

`vlie_inference_bodies::inherited_method_closure` memoizes the
superclass and interface graph by `ClassViewKey` and `TypeId`. It stores
owned signatures in declaration lookup order, including member parameter
erasures, visibility, modifiers, method indices and type shapes. It
excludes private supertype members, static interface methods and
package-private methods outside their package. Interfaces see only
public `Object` methods (JLS 9.2). The query shares the inference memo
budget. Reading library stubs must keep the increase in probe-set
analysis time within 10%.

Pairwise checks use the resolved portion of the graph. Missing
supertypes or unsettled diamond arguments leave the closure incomplete,
so `J13008`, `J13010`, `J13012`, `J13020`, `J13021`, `J13022` and
`J11009` stay silent. Each declaration accounts for its superclass and
interfaces separately (`SPC-0720`). An implicit or recovery `Object`
edge leaves a missing declaration unresolved, including in local and
anonymous classes.

Field and member type lookup follows each inheritance path independently
(JLS 8.3, 8.5). `SPC-1140` defines `J06003` for ambiguous uses.

Supertypes compare by resolved type rather than source text. Repeating
the same interface in a direct `implements` or `extends` clause, however
spelled (`implements Runnable, java.lang.Runnable`), reports `J13003`
(`REQ-9756`, JLS 8.1.5, 9.1.3). Inheriting two different
parameterizations of one generic interface anywhere in the supertype
closure reports `J13002` (`REQ-9757`, JLS 8.1.5).

### J13001 CyclicInheritance

A node-capped breadth-first precheck from a class, interface, enum,
record, or local class declaration over the resolved
`extends`/`implements` and enclosing-class dependency closure (so
`class A extends A.B` forms a cycle with `A.B`) determines whether the
starting type reaches itself (`REQ-4750`). When it does, the check
collects the complete reachable direct-supertype and member-enclosing
dependency subgraph, orders its declarations by file path and source
position across both indexed and body-local declarations, and runs
declaration-ordered type completion (completing enclosing classes
outer-first before each member supertype) followed by a non-cyclic stack
walk. A cycle closed through an enclosing class of a selected member
supertype elects that qualifying enclosing owner while a direct
supertype cycle elects its earliest completed member, and overlapping
direct/enclosing cycles report consistently on every newly encountered
cyclic owner, matching `javac`.

A type variable that is its own bound through the variables declared
with it (`<A extends B, B extends A>`, JLS 4.4) reports the same code. A
depth-first walk follows bare type-variable bounds in declaration order,
including the components of an intersection bound. The report points to
the first parameter whose walk meets a cycle and names the repeated
variable. An independently reached cycle is reported separately. Each
bound edge is visited once, with the successor iterator requested once
per type variable; parameterized and array type forms are handled by
their own checks. The cyclic bound is unknown to inference (`SPC-0500`,
`SPC-0510`), so no use of the variable or of its capture reports a
second error.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance/hierarchy.rs`; `vlie-analysis-declarations-java`:
  `redeclaration/members.rs`)
- **javac ref:** `compiler.err.cyclic.inheritance`
- **Message:**
  `"Cyclic inheritance involving '{0}'. Remove one edge so the supertype hierarchy is acyclic."`

### J13002 InheritsGenericWithDifferentArgs

A class, interface, enum, record, local class, or type parameter bound's
supertype closure—including its superclass chain—contains two different
parameterizations of the same generic type, compared by complete
attributed types including enclosing-instance type arguments and raw
versus parameterized supertypes (`REQ-4751`, `REQ-9757`). A class
reporting `J13002` does not also report `J13008`.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance/conflicts.rs`)
- **javac ref:** `compiler.err.cant.inherit.diff.arg`
- **Message:**
  `"'{0}' cannot be inherited with different arguments '{1}' and '{2}'. A type may implement a generic interface with only one parameterization."`

### J13003 RepeatedInterface

Two interface entries in one `implements` (class, enum, or record),
`extends` (interface), or `TYPE_BOUND` (type parameter) list resolve to
the same interface, regardless of type arguments (`REQ-4752`,
`REQ-9756`, JLS 4.4, 8.1.5). Non-interface and unresolved entries are
never compared here, and a type parameter bound beginning with a type
variable with additional bounds defers to `J09009`. The duplicate entry
is flagged, positioned at its type arguments when present. A local
interface in the enclosing method body is compared by its declaration
identity.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.repeated.interface`
- **Message:**
  `"Interface '{0}' is listed more than once. Remove the duplicate."`

### J13004 OverrideIncompatibleReturn

An overriding or hiding method has a return type incompatible with its
target in source or a class file (`REQ-4753`, `REQ-9739`, JLS 8.4.5,
8.4.8.3, 9.4.1). Primitive and `void` returns must match exactly.
Reference returns use subtyping after substitution of enclosing and
supertype arguments, with erasure for raw receivers. Matching generic
methods rename variables by position and compare them as rigid
variables. Non-generic overrides of generic methods compare against
erasure when the return mentions a method variable outside a lower
wildcard bound. Kotlin expression bodies supply their inferred JVM
return type.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.override.incompatible.ret`
- **Message:**
  `"Return type is not compatible with the overridden method. Use a subtype of the overridden return type."`

### J13005 OverrideWeakerAccess

The override's visibility rank is lower than the overridden method's,
with an interface method lacking an access modifier ranking as `public`
(`REQ-4754`, JLS 9.4). The same access comparison applies to source and
class-file methods after parameter substitution. Applies to interface
methods overriding superinterface methods (JLS 9.4.1).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.override.weaker.access`
- **Message:**
  `"Cannot assign weaker access privileges ('{0}') than the overridden '{1}' method. Widen the override's visibility."`

### J13006 OverrideThrowsBroaderChecked

An overriding method's `throws` clause lists a checked exception not
covered by any exception declared by an overridden method—checked across
every source and class-file method in the supertype closure matched by
name and parameter erasures
(`vlie_inference_bodies::overridden_methods`, JLS 8.4.8.1, 8.4.8.3),
never a same-named overload (`REQ-4755`). `throws` clauses are read as
members of the subclass, substituting class type variables through
direct and indirect supertypes and adapting matching method type
variables or erasing them for raw supertypes. An exception covered only
through the erasure of the overridden method's own type variable can
produce `J13015`. Each target is checked separately. If any checked
exception fails even after erasure, that target gives `J13006` on the
overriding declaration header. Otherwise a failure before erasure gives
`J13015` on its name. Each message names the last exception without
exact coverage. Distinct targets may produce both diagnostics. The
overriding member's `FileAstId` selects its syntax even when an earlier
overload declares the same exceptions. The corresponding HIR declared
member index and body syntax identify methods of local classes,
anonymous classes, and enum constant bodies.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `checked.rs`)
- **javac ref:** `compiler.err.override.meth.doesnt.throw`
- **Message:**
  `"Overridden method does not throw '{0}'. An override may not add checked exceptions — remove it, or catch internally."`

### J13007 OverridesFinalStaticOrPrivate

An overriding method targets a supertype method marked `final`,
including class-file methods matched as in `J13005` (`REQ-4756`).
`private` methods and static interface methods are never inherited (JLS
8.4.8) and therefore never overridden. Applies to both classes and
interfaces (JLS 9.4.1).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.override.meth`
- **Message:**
  `"Cannot override the final method '{0}' from the supertype. Remove 'final' on the base, or rename the method."`

### J13008 AbstractMethodNotImplemented

A concrete class—named, local, anonymous, or an enum constant's class
body—leaves an abstract method of itself or its supertype closure
unimplemented, located by
`vlie_inference_bodies::first_unimplemented_abstract` (`REQ-6846`).
Traversal checks the class's own methods, then depth-first through its
superclass and superinterface closures (each type's methods last
declared first, visiting only abstract classes and interfaces):

- A concrete superclass terminates upward search
  (`firstUnimplementedAbstractImpl` stops at concrete classes and
  searches nothing above them, so a concrete superclass from another JVM
  language such as Groovy with synthetic `GroovyObject` methods leaves
  its Java subclass clean).
- Supertypes a Java declaration names in the wrong clause (`extends`
  versus `implements`) are dropped from the closure after `J14009`. A
  Kotlin declaration lists its superclass and interfaces together, so
  each counts wherever it is written.
- A method is implemented by the first override along the superclass
  chain or by a subinterface of its owner, comparing parameter erasures
  as members of both the checked class and the overriding method's own
  class (JLS 8.4.8) so a raw subclass of `Enum` still inherits
  `compareTo` implemented. A concrete overload declared beside the
  abstract method also implements it when its substituted signature in
  the checked class is a subsignature of the abstract method. Equal
  erasures alone do not establish this relation.
- The superclass chain includes implementations generated by Kotlin
  interface delegation and Lombok delegate fields.
- `first_unimplemented_abstract` is a plain function over memoized
  member-reading queries rather than a per-class Salsa query because
  only `J13008` and `J14008` consult it once per class. This design is
  revisited only if `javac` reports every unimplemented method rather
  than the first or checks anonymous classes outside attribution.

Reports once per class for the first unimplemented method in `javac`'s
order (`Check.checkAllDefined`), positioned at the class header, an
anonymous body's `{`, or an enum constant's name. An enum with any
constant class body is checked through its constant bodies. An
unresolved supertype or unsettled diamond anonymous class leaves the
check silent.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.does.not.override.abstract`
- **Message:**
  `"'{0}' is not abstract and does not override abstract method '{1}' in '{2}'. Implement '{1}', or declare '{0}' abstract."`

### J13009 NameClashSameErasure

Two methods declared in the same class share an erased signature (type
arguments dropped and class type variables erased to their bounds) while
differing in resolved source signature (`REQ-4758`). The check includes
written methods in named, local, anonymous, record, and enum bodies.
Signature comparison is shared with redeclaration (theme 05). A written
method with the erasure of an implicit enum method but different value
parameter types also fires; the same resolved value parameter types are
a redeclaration.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.name.clash.same.erasure`
- **Message:**
  `"Name clash: both '{0}' methods have the same erasure. Rename one, or change the parameter types."`

### J13010 InheritsUnrelatedDefaults

Two unrelated interfaces contribute `default` methods of one signature
that nothing overrides (`REQ-4759`).

Two methods of one generic interface whose declared signatures the type
arguments make identical count as two methods, as javac's `Types.prune`
keeps both: two defaults are `J13010`, and a default and an abstract
method `J13026`.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:**
  `compiler.err.types.incompatible(incompatible.unrelated.defaults)`
- **Message:**
  `"Method '{0}' is inherited as defaults from unrelated interfaces, and nothing overrides it. Override it here to resolve the conflict."`

### J13026 InheritsDefaultAndAbstract

Two unrelated supertypes contribute a `default` method and an abstract
method of one signature that nothing overrides (`REQ-4759`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:**
  `compiler.err.types.incompatible(incompatible.abstract.default)`
- **Message:**
  `"Method '{0}' is inherited as a default from one interface and abstract from another, and nothing overrides it. Override it here to resolve the conflict."`

### J13027 InheritsIncompatibleReturns

Two unrelated supertypes contribute methods of one signature whose
return types neither can stand for the other (`REQ-4759`). As for
`J13010` and `J13026`, the supertypes are those of a class or an
interface, the components of a cast's intersection type or the bounds of
a type parameter (`vlie_inference_bodies::intersection_conflict`). The
type arguments a bound or component gives its class are substituted into
the parameters and return types compared, and a method that depends on a
wildcard or an argument that can't be read is left out.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`), and `vlie-type-relations` (`functional.rs`) for a
  cast
- **javac ref:**
  `compiler.err.types.incompatible(incompatible.diff.ret)`
- **Message:**
  `"Method '{0}' is inherited with return types neither of which can stand for the other. Override it here, or inherit from one of the interfaces only."`

### J13011 CannotInheritFromFinal

A class extends a class declared `final`, an implicitly final record, or
an enum with no constant class body (`REQ-4760`, `REQ-5623`). The
reader's declaration view supplies final modifiers for source classes,
Kotlin JVM projections, and bytecode. A local superclass name resolves
in the lexical scope to its declaration's HIR identity, unless a type
parameter shadows that name, and reads the class item of its enclosing
body. A source enum is implicitly final exactly when its class item has
no constant class body.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.cant.inherit.from.final`
- **Message:**
  `"Cannot inherit from final class '{0}'. Remove 'final' on '{0}', or use composition."`

### J13028 CannotInheritFromAnonymous

A supertype clause names an anonymous class (`REQ-4760`, `REQ-5623`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.cant.inherit.from.anon`
- **Message:**
  `"Cannot inherit from anonymous class '{0}'. Give the class a name, or use composition."`

### J13012 NotAnOverride

A method annotated `@Override` overrides no method in its type's
supertype closure (`REQ-4761`, JLS 8.4.8.1). As javac's
`Check.isOverrider` does, a same-erasure candidate whose generic
parameter signature is not a subsignature (JLS 8.4.2) or whose return
type can't stand for any inherited one
(`implementation_return_substitutable` is `Incompatible`) overrides
nothing, so it has `J13012` beside `J13023` or `J13004`.
`NotAnOverrideVisitor`
(`crates/analysis/vlie-analysis-inheritance-java/src/inheritance.rs`)
resolves the visited class through
`semantic::common::java_declared_or_anonymous_class`. Named indexed
declarations match their methods by AST ID, and local or anonymous
bodies match explicit method declarations by HIR member index. Its
source identity distinguishes it from same-named nested classes in other
compilation units and inherited member types. The visitor delegates
supertype resolution to `vlie_inference_bodies::overridden_methods`
(resolving each `extends`/`implements` clause in its declaring class's
scope via `direct_supertypes` and
`resolve_type_ref_to_id_in_class_scope`, JLS 6.5.5.1, instead of walking
CST clauses directly). The enclosing-class scope walk must agree with
JLS 6.5.5.1 and 8.1.4 scoping (without pulling a class's own inherited
member types into its own supertype clause); any case where class-scope
resolution prefers a member type where `javac` picks an import or
package type breaks override resolution and must match `javac`.
Overridden candidates are matched by name and member-instantiated
parameter erasures, with Kotlin `fun interface` declarations treated as
interfaces in the supertype closure alongside plain interfaces and
annotation types. Each source class-path segment retains the full
identifier, including any `$` characters in a Java simple name. A
top-level class with such a name resolves its same-package Kotlin
interface through the normal supertype lookup, and its overriding
methods are checked by the same signature comparison. An interface's
closure includes only `Object`'s `public` methods (JLS 9.2), and a
record's component accessors are exempt (JLS 9.6.4.4). An unreadable
closure or signature leaves the method unchecked; `Object` method names
are exempt only when the classpath lacks `Object`. Reported at the
`@Override` annotation.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.method.does.not.override.superclass`
- **Message:**
  `"Method '{0}' does not override or implement a method from a supertype. Remove '@Override', or fix the signature."`

### J13013 InstanceMethodOverridesStatic

An instance method overrides a static one (JLS 8.4.8.1) (`REQ-9739`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.override.meth`
- **Message:**
  `"'{0}' cannot override the static method of the supertype. Make both methods static or both instance methods."`

### J13029 StaticMethodHidesInstance

A static method hides an instance one (JLS 8.4.8.2) (`REQ-9739`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.override.static`
- **Message:**
  `"'{0}' cannot hide the instance method of the supertype. Make both methods static or both instance methods."`

### J13014 StaticMethodAnnotatedOverride

A `static` method carries `@Override`, which is invalid because static
methods hide rather than override (`REQ-9739`, JLS 9.6.4.4).
Zero-value-parameter `static` methods in a record named after a record
component defer to `J14013`. Reported at the `@Override` annotation.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:**
  `compiler.err.static.methods.cannot.be.annotated.with.override`
- **Message:**
  `"Static method '{0}' cannot be annotated '@Override': a static method hides and doesn't override. Remove '@Override'."`

### J13015 UncheckedOverrideThrows

A non-generic override of a generic method throws a checked exception
covered by the overridden method's `throws` clause only after erasing
the overridden method's type variable (`REQ-4763`, JLS 8.4.8.3).

- **Level:** Warning (`lint = "unchecked"`, off by default)
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `checked.rs`)
- **javac ref:** `compiler.warn.override.unchecked.thrown`
- **Message:**
  `"'{0}' throws '{1}', which the generic method it overrides allows only after erasure. Make the override generic, or throw a narrower exception."`

### J13016 EqualsWithoutHashCode

A non-abstract class (named, local, or anonymous; excluding enums and
records) declares `equals(Object)`—with resolved parameter type,
allowing an explicit `this` receiver parameter while excluding varargs
and C-style trailing array dimensions, including `native`
declarations—while neither it nor any superclass below `Object` declares
`hashCode` (including local superclasses), matching
`Types.implementation` along the superclass chain (`REQ-5689`). Reported
at the `class` keyword or an anonymous class body's `{` by
`EqualsWithoutHashCodeCheck`. Anonymous `java.util.Comparator`
subclasses (exempt in `javac`) and classes with an unresolved superclass
are skipped.

- **Level:** Warning (`lint = "overrides"`, off by default)
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.warn.override.equals.but.not.hashcode`
- **Message:**
  `"This class overrides 'equals' but not 'hashCode', so equal instances can hash differently. Override 'hashCode' too."`

### J13017 OverrideDropsVarargs

An overriding method declares an array parameter where the overridden
method declares varargs, dropping the `...` (`REQ-4766`).

- **Level:** Warning (`lint = "overrides"`, off by default)
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.warn.override.varargs.extra`
- **Message:**
  `"'{0}' overrides a method that takes a variable number of arguments, but its parameter lacks the '...'. Declare the parameter with '...' as the overridden method does."`

### J13025 OverrideAddsVarargs

An overriding method declares varargs where the overridden method
declares an array parameter, adding a `...` (`REQ-4766`).

- **Level:** Warning (`lint = "overrides"`, off by default)
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.warn.override.varargs.missing`
- **Message:**
  `"'{0}' overrides a method that takes an array, but its parameter adds a '...'. Declare the parameter as an array as the overridden method does."`

### J13018 UncheckedOverrideReturn

A source method overrides a source or class-file supertype method and
its reference return type is return-type-substitutable only through an
unchecked conversion (`REQ-4767`, JLS 8.4.8.3, 5.1.9): either it is raw
(or reaches the overridden return type's class only through a raw
supertype) while the overridden return type has a non-`?` type argument,
or the method is non-generic, overrides a generic method whose return
type mentions that method's type variable outside a `? super` bound, and
returns a subtype of the erasure of that return type. Reported at the
overriding method's name.

Also reported at the `class` keyword of a class that inherits from a
source or class-file superclass an implementation of an abstract method
in its closure whose return type—read as members of the class, with the
implementation erased when reached through a raw superclass—is
substitutable only by an unchecked conversion
(`Check.checkImplementations`, `REQ-4767`).

- **Level:** Warning (`lint = "unchecked"`, off by default)
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.warn.override.unchecked.ret`
- **Message:**
  `"'{0}' returns a type that matches the overridden method's return type only by an unchecked conversion. Give the return type its type arguments, or declare the overridden method's type parameters."`

### J13019 DefaultOverridesObjectMember

An interface (including a local interface) declares a `default` method
with the signature of `Object`'s `toString`, `hashCode`, or
`equals(Object)` (`REQ-5446`, JLS 9.4.1.2). Reported at the method's
name.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.default.overrides.object.member`
- **Message:**
  `"The default method '{0}' has the signature of a public method of 'Object', which every class implements, so the default never runs. Remove it, or make it abstract."`

### J13020 AnonymousDiamondMethodNotOverride

An anonymous class created with `<>` declares a non-`private`,
non-`static` method whose name and instantiated parameter erasures match
no instance method in its supertype closure or `Object` (`REQ-5447`, JLS
15.9.5). A parameter type written as a simple name resolves in the
anonymous class's body: a member type that the class's package can
access and that a supertype declares or inherits is inherited (JLS 8.5),
including through a local superclass, and one it can't access, such as a
package-private member type of a superclass in another package, is not
inherited but still hides the member type that superclass would inherit
under the name, so the name falls through to the file's imports. A
method with an explicit platform `@Override` is checked at its
annotation by J13012.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:**
  `compiler.err.anonymous.diamond.method.does.not.override.superclass`
- **Message:**
  `"An anonymous class created with '<>' may declare only methods that override its supertype's, and '{0}' overrides none. Make it private, give the type arguments, or remove it."`

### J13021 ConcreteMethodsCollide

A superclass, as parameterized by the subclass, declares two concrete
instance methods whose distinct declared signatures become identical,
and the subclass does not override that signature (`REQ-5448`, JLS
8.4.8.4). Reported at the subclass header. An interface's defaults that
coincide this way are `J13010` or `J13026`.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.concrete.inheritance.conflict`
- **Message:**
  `"'{1}' declares two concrete methods '{0}' that have the same signature as this class parameterizes '{1}', so the class inherits both. Give the type arguments that keep them apart, or override '{0}'."`

### J13022 InheritedReturnTypesCollide

A direct supertype, as parameterized by the subtype, declares two
instance methods whose distinct declared signatures become identical and
whose return types are mutually non-substitutable, compared as in
`J13010` (`REQ-5449`, JLS 9.4.1.3).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.incompatible.diff.ret.same.type`
- **Message:**
  `"'{1}' declares two methods '{0}' that have the same signature as this type parameterizes '{1}' but different return types. Give type arguments that keep them apart."`

### J13023 InheritedNameClash

A declared instance method has the same erasure as an inherited instance
method of the same name from a source or class-file supertype, but its
signature—read as a member of the class with supertype type arguments
substituted—is not a subsignature of that inherited member (`REQ-5450`,
JLS 8.4.2, 8.4.8.3). Generic declarations must agree in parameter count,
bounds and parameter types after renaming. Each type parameter's bounds
are compared as a set; interface-bound order does not change signature
equality. A non-generic method can also match the erased signature. An
unresolved overload leaves the remaining candidates checkable. Under
identical declared erasures, a resolved difference suffices even if
another argument is unknown. The indexed method's declaration identity
locates source method syntax, including methods of enums and records
whose synthesized members have no written declaration. HIR's declared
method indexes and corresponding body syntax locate methods of local,
anonymous and enum constant classes.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `name_clash.rs`)
- **javac ref:** `compiler.err.name.clash.same.erasure.no.override`
- **Message:**
  `"'{0}' has the same erasure as the '{0}' it inherits from '{1}' but not the same signature, so it doesn't override it, and the two clash. Rename one, or give both the same parameter types."`

### J13030 InheritedStaticNameClash

A declared static method has the same erasure as an inherited static
method of the same name, but its signature is not a subsignature of that
inherited member, so it does not hide it (`REQ-5450`, JLS 8.4.2,
8.4.8.3). The signature comparison is the one of `J13023`.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `name_clash.rs`)
- **javac ref:** `compiler.err.name.clash.same.erasure.no.hide`
- **Message:**
  `"Static '{0}' has the same erasure as the static '{0}' it inherits from '{1}' but not the same signature, so it doesn't hide it, and the two clash. Rename one, or give both the same parameter types."`

### J13024 InheritedMethodsNameClash

A declared instance method overrides an inherited method (read as a
member of the class) whose declared parameter types share the erasure of
another inherited instance method that it does not override, causing the
two inherited methods to clash (`REQ-5462`, JLS 8.4.8.3). Generic
methods use the same subsignature comparison as `J13023`.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `name_clash.rs`)
- **javac ref:** `compiler.err.name.clash.same.erasure.no.override.1`
- **Message:**
  `"'{0}' overrides the '{0}' of '{1}', whose erasure is that of the '{0}' of '{2}', which it doesn't override, so the two clash. Override both with one signature, or rename one."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(REQ-9433). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                        | What the fixture shows                                                                                                                                                                                                                                                                                                               |
| -------- | ------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `J13004` | `class-file-generic-return`                      | `Object get(int)` conflicts with `ArrayList<String>.get`                                                                                                                                                                                                                                                                             |
| `J13004` | `inferred-primitive-return`                      | a Kotlin expression body returns `int` and its Java override returns `long`                                                                                                                                                                                                                                                          |
| `J13004` | `rigid-method-variable`                          | `Object` cannot replace the renamed return variable                                                                                                                                                                                                                                                                                  |
| `J13005` | `class-file-weaker-access`                       | `size` narrows public access                                                                                                                                                                                                                                                                                                         |
| `J13006` | `indirect-class-variable`                        | a type argument narrows an indirect throws clause                                                                                                                                                                                                                                                                                    |
| `J13029` | `class-file-instance-method`                     | a static declaration hides an instance method of a library                                                                                                                                                                                                                                                                           |
| `J13017` | `class-file-varargs`                             | an override of `printf` drops varargs                                                                                                                                                                                                                                                                                                |
| `J13020` | `same-name-different-parameters`                 | the name matches and the parameter erasures differ                                                                                                                                                                                                                                                                                   |
| `J13023` | `generic-over-non-generic`                       | a generic method has the same erasure as a non-generic method                                                                                                                                                                                                                                                                        |
| `J13023` | `unequal-bounds`                                 | method bounds differ after renaming                                                                                                                                                                                                                                                                                                  |
| `J13023` | `resolved-argument-mismatch`                     | a known type argument proves a clash beside an unknown one                                                                                                                                                                                                                                                                           |
| `J13024` | `generic-bridge-clash`                           | two inherited generic declarations erase alike and only one is overridden                                                                                                                                                                                                                                                            |
| `J13001` | `self-extends`                                   | a class names itself in `extends`                                                                                                                                                                                                                                                                                                    |
| `J13001` | `enclosing-member-and-local-cycle`               | a class extending its own member class, and a local class extending itself                                                                                                                                                                                                                                                           |
| `J13001` | `type-variables-bounded-by-each-other`           | `class Cyclic<A extends B, B extends A>` is reported at `A` alone; a member read from a capture of either has an unknown type and reports nothing                                                                                                                                                                                    |
| `J13002` | `direct-different-arguments`                     | one class implements two parameterizations of one generic interface directly                                                                                                                                                                                                                                                         |
| `J13002` | `enum-record-and-local-different-arguments`      | an enum, a record, and a local class inherit two parameterizations of one generic interface                                                                                                                                                                                                                                          |
| `J13003` | `class-implements-twice`                         | a class names one interface twice in a row in `implements`                                                                                                                                                                                                                                                                           |
| `J13003` | `type-bound-repeated-interface`                  | a type parameter bound repeats an interface, and a local class repeats a generic interface                                                                                                                                                                                                                                           |
| `J13003` | `local-interface-repeated`                       | a local class repeats a local interface in `implements`                                                                                                                                                                                                                                                                              |
| `J13003` | `non-adjacent-repeat`                            | a class repeats an interface with another interface between the two entries                                                                                                                                                                                                                                                          |
| `J13003` | `interface-extends-twice`                        | an interface names one superinterface twice in `extends`                                                                                                                                                                                                                                                                             |
| `J13003` | `same-parameterization-twice`                    | a class names one parameterization of a generic interface twice                                                                                                                                                                                                                                                                      |
| `J13004` | `supertype-of-overridden-return`                 | an override returns a supertype of the overridden method's return type                                                                                                                                                                                                                                                               |
| `J13004` | `unrelated-return-type`                          | an override returns a class unrelated to the overridden method's return type                                                                                                                                                                                                                                                         |
| `J13004` | `covariant-return`                               | near miss: an override returns a subtype of the overridden return type                                                                                                                                                                                                                                                               |
| `J13004` | `qualified-nested-return-type`                   | near miss: an implementation spells the overridden nested return type with its qualifier                                                                                                                                                                                                                                             |
| `J13004` | `class-type-variable-return`                     | near miss: the overridden method returns a class type variable the subclass binds to the override's type                                                                                                                                                                                                                             |
| `J13004` | `return-type-in-declaring-file`                  | near miss: both returns name a member type of an interface in another file, each in its own scope                                                                                                                                                                                                                                    |
| `J13005` | `public-to-protected`                            | a `protected` override of a `public` method                                                                                                                                                                                                                                                                                          |
| `J13005` | `public-to-package-private`                      | a package-private override of a `public` method                                                                                                                                                                                                                                                                                      |
| `J13005` | `protected-to-private`                           | a `private` method with the signature of a `protected` superclass method                                                                                                                                                                                                                                                             |
| `J13005` | `implicitly-public-interface-method`             | a package-private implementation of an interface method, which is implicitly `public`                                                                                                                                                                                                                                                |
| `J13004` | `interface-overrides-interface`                  | an interface method returns `String` where its superinterface's returns `int`                                                                                                                                                                                                                                                        |
| `J13005` | `object-method-narrowed`                         | package-private `toString` and private `hashCode` of a class                                                                                                                                                                                                                                                                         |
| `J13005` | `protected-object-method-narrowed`               | a package-private `finalize`, which `Object` declares `protected`                                                                                                                                                                                                                                                                    |
| `J13005` | `class-file-method-kept-or-widened`              | near miss: interface redeclarations of `compareTo` and `toString`, public `clone`, protected `finalize`, an overload of `hashCode`, a static method and a public override of a generic class-file method                                                                                                                             |
| `J13029` | `interface-static-method-clashes`                | a static interface method with the signature of a superinterface's abstract method                                                                                                                                                                                                                                                   |
| `J13005` | `same-name-other-signature`                      | near miss: a `public` override beside an enclosing class's same-named method with another parameter list                                                                                                                                                                                                                             |
| `J13005` | `body-class-weaker-access`                       | an overriding method in a local or anonymous class declaring weaker access privileges than the overridden supertype method                                                                                                                                                                                                           |
| `J13006` | `throws-added`                                   | an override declares a checked exception the overridden method, with no `throws`, doesn't declare                                                                                                                                                                                                                                    |
| `J13006` | `source-checked-exception`                       | the added exception is a checked exception class declared in source                                                                                                                                                                                                                                                                  |
| `J13006` | `jdk-checked-exception`                          | the added exception is a JDK checked exception                                                                                                                                                                                                                                                                                       |
| `J13006` | `interface-method`                               | an interface method's implementation adds a checked exception                                                                                                                                                                                                                                                                        |
| `J13006` | `narrower-checked-exception`                     | near miss: an override throws a subclass of the exception the overridden method declares                                                                                                                                                                                                                                             |
| `J13006` | `unchecked-exception`                            | near miss: an override adds an unchecked exception                                                                                                                                                                                                                                                                                   |
| `J13006` | `type-variable-throws`                           | near miss: overrides throw a method's own type variable, a class type variable's substitute, and `Throwable` against a raw supertype's erased type variable                                                                                                                                                                          |
| `J13006` | `class-type-variable-substituted`                | `extends Generic<IOException>` makes the overridden `throws E` allow `IOException`, so an override throwing `Exception` is rejected                                                                                                                                                                                                  |
| `J13006` | `overload-in-supertype`                          | near miss: an abstract `writeInternal(Object, Type, Writer) throws Exception` beside a generic supertype's `writeInternal(T, Type, OutputStream)`, which it overloads, and a `call throws Exception` implementing `Callable<String>`                                                                                                 |
| `J13006` | `override-of-indirect-supertype-method`          | an override adds `IOException` to a method its superclass inherits from its own superclass                                                                                                                                                                                                                                           |
| `J13006` | `override-of-class-file-method`                  | `run throws Exception` implements `Runnable.run`, read from a class file                                                                                                                                                                                                                                                             |
| `J13006` | `same-exception-by-another-name`                 | near miss: the interface throws an imported `FormException` and the override `Descriptor.FormException`, the same class                                                                                                                                                                                                              |
| `J13006` | `local-method`                                   | an overriding method on a body-local class declaring a broader checked exception                                                                                                                                                                                                                                                     |
| `J13006` | `anonymous-method`                               | an overriding method on an anonymous class declaring a broader checked exception                                                                                                                                                                                                                                                     |
| `J13006` | `enum-constant-method`                           | an overriding method on an enum constant body declaring a broader checked exception                                                                                                                                                                                                                                                  |
| `J13015` | `non-generic-override-of-generic-method`         | with `-Xlint:unchecked`, a non-generic `run throws Exception` overrides `<T extends Exception> run throws T`                                                                                                                                                                                                                         |
| `J13015` | `off-by-default`                                 | near miss: the same override with no lint category on, and an override against a raw supertype's erased type variable, which javac doesn't warn about                                                                                                                                                                                |
| `J13016` | `equals-without-hash-code`                       | with `-Xlint:overrides`, a class overriding `equals(Object)` alone                                                                                                                                                                                                                                                                   |
| `J13016` | `hash-code-declared-or-no-equals-override`       | near miss: a class with both methods, an `equals(Overload)` overload, an abstract `equals` and a record's `equals`                                                                                                                                                                                                                   |
| `J13016` | `abstract-class`                                 | near miss: abstract classes, generic or not, that override `equals(Object)` and keep `Object`'s `hashCode`, which javac's `Check.checkClassOverrideEqualsAndHashIfNeeded` passes over                                                                                                                                                |
| `J13016` | `after-failed-parse`                             | an `equals` override without `hashCode` in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                                                       |
| `J13016` | `superclass-native-or-unnamed-class`             | with `-Xlint:overrides`, `equals(Object)` under a source superclass and under `Thread`, a `native` `equals`, an anonymous class at its body's `{` and a local class (REQ-5689)                                                                                                                                                       |
| `J13016` | `superclass-hash-code-or-comparator`             | near miss: `hashCode` from a source superclass, an abstract one overridden and `AbstractList`'s, an anonymous `Comparator`, and an anonymous class's `equals(String)`                                                                                                                                                                |
| `J13016` | `receiver-parameter-and-trailing-array`          | with `-Xlint:overrides`, `equals` with an explicit receiver parameter fires while C-style trailing array `equals(Object o[])` is a near miss                                                                                                                                                                                         |
| `J13017` | `varargs-dropped`                                | with `-Xlint:overrides`, `v(String[])` overriding `v(String...)`                                                                                                                                                                                                                                                                     |
| `J13025` | `varargs-added`                                  | with `-Xlint:overrides`, `w(String...)` overriding `w(String[])`                                                                                                                                                                                                                                                                     |
| `J13017` | `same-parameter-form`                            | near miss: overrides declaring the parameter as the overridden method does                                                                                                                                                                                                                                                           |
| `J13017` | `body-class-varargs`                             | a varargs/array override arity-form mismatch in a local or anonymous class with `-Xlint:overrides`                                                                                                                                                                                                                                   |
| `J13018` | `raw-return-for-parameterized`                   | with `-Xlint:unchecked`, a raw `Box box` implements `Box<String> box`                                                                                                                                                                                                                                                                |
| `J13018` | `raw-subclass-return`                            | a raw `SubBox sub` implements `Box<Integer> sub`                                                                                                                                                                                                                                                                                     |
| `J13018` | `non-generic-override-of-generic-method`         | a non-generic `Person read` implements `<T extends Named> T read`                                                                                                                                                                                                                                                                    |
| `J13018` | `class-type-variable-for-method-type-variable`   | `N read` in `Context<N extends Named>` implements `<T extends Named> T read`                                                                                                                                                                                                                                                         |
| `J13018` | `inherited-unchecked-override`                   | a class inheriting that `read` from its superclass, reported at its `class` keyword                                                                                                                                                                                                                                                  |
| `J13018` | `class-file-implementation-reached-raw`          | `class RawEnum extends Enum {}` inherits `Enum.describeConstable`, erased to `Optional`, as the implementation of `Constable.describeConstable`                                                                                                                                                                                      |
| `J13018` | `class-file-implementation-parameterized`        | near miss: classes extending `AbstractList<String>`, raw `AbstractList` and `AbstractMap<String, Integer>` inherit class-file implementations whose return types are checked                                                                                                                                                         |
| `J13018` | `checked-return`                                 | near miss: a parameterized subclass return, a generic override of a generic method, a raw return for `Box<?>`, a return naming no method type variable, a `? super T` return, a class type argument's substitute, and a raw supertype                                                                                                |
| `J13018` | `method-suppression-on-abstract-override`        | an interface method's and an abstract method's raw-return overrides, each under its own `@SuppressWarnings("unchecked")`, which javac reports in its class's context (REQ-3434)                                                                                                                                                      |
| `J13018` | `class-suppression-or-concrete-override`         | near miss: a raw-return override in a class carrying `@SuppressWarnings("unchecked")`, and a concrete method's override under the method's own suppression                                                                                                                                                                           |
| `J13018` | `concrete-override-not-repeated`                 | near miss: an override of a concrete class method, silenced by `@SuppressWarnings("unchecked")`, and a subclass inheriting it, which javac doesn't warn at                                                                                                                                                                           |
| `J13004` | `outside-erasure-of-method-type-variable`        | a non-generic `Other read` overrides `<T extends Named> T read`, and `Other` isn't a subtype of `Named`                                                                                                                                                                                                                              |
| `J13007` | `final-method`                                   | a subclass method overrides a `final` superclass method                                                                                                                                                                                                                                                                              |
| `J13007` | `subclass-also-implements-interface`             | the overriding class also implements an unrelated interface                                                                                                                                                                                                                                                                          |
| `J13008` | `unresolved-supertype`                           | near miss: a concrete class with an unresolved superclass inherits an abstract method; Vlie stays silent on the incomplete closure, while javac reports the missing implementation                                                                                                                                                   |
| `J13008` | `abstract-class-method`                          | a concrete class leaves an abstract superclass method unimplemented                                                                                                                                                                                                                                                                  |
| `J13008` | `interface-method`                               | a concrete class leaves an interface method unimplemented                                                                                                                                                                                                                                                                            |
| `J13008` | `through-abstract-superclass`                    | an interface method reaches a concrete class through an abstract superclass that doesn't implement it                                                                                                                                                                                                                                |
| `J13008` | `method-implemented`                             | near miss: the concrete class implements the interface method                                                                                                                                                                                                                                                                        |
| `J13008` | `kotlin-delegation`                              | near miss: a Java subclass inherits a Kotlin interface delegation implementation                                                                                                                                                                                                                                                     |
| `J13008` | `lombok-delegation`                              | near miss: a Java subclass inherits a Lombok delegate field implementation                                                                                                                                                                                                                                                           |
| `J13008` | `kotlin-internal-overload`                       | near miss: A concrete Java subclass inherits Kotlin implementations of both a public and a module-suffixed internal overload.                                                                                                                                                                                                        |
| `J13008` | `inherited-member-type-parameter`                | near miss: the implementation names a parameter type by a member type it inherits from another interface                                                                                                                                                                                                                             |
| `J13008` | `object-method-redeclared`                       | near miss: an interface redeclares `Object` methods, which `Object` implements                                                                                                                                                                                                                                                       |
| `J13008` | `class-file-interface-method`                    | a class implements the JDK's `Runnable` without `run`                                                                                                                                                                                                                                                                                |
| `J13008` | `class-file-supertypes-implemented`              | near miss: classes implement JDK interfaces and extend `AbstractList`, giving every abstract method                                                                                                                                                                                                                                  |
| `J13008` | `member-type-shadows-import`                     | near miss: a supertype named by a member type that shadows an imported type of the same name                                                                                                                                                                                                                                         |
| `J13008` | `implementation-types-in-declaring-file`         | near miss: an inherited implementation names its parameter type through an import only its own file has                                                                                                                                                                                                                              |
| `J13008` | `generic-superclass-implementation`              | near miss: a method inherited from a generic superclass implements an interface method once the class's type argument substitutes for its parameter's type variable                                                                                                                                                                  |
| `J13008` | `class-file-generic-supertype-implementation`    | near miss: a generic superclass implements the JDK's `Spliterator.OfPrimitive` methods for `Spliterator.OfInt` through its type arguments                                                                                                                                                                                            |
| `J13008` | `substituted-signature-unmet`                    | a class implementing `Gen<Integer>` leaves `accept(T)`, which reads `accept(Integer)` in the class, unimplemented                                                                                                                                                                                                                    |
| `J13009` | `different-type-arguments`                       | two methods of one class differ only in a parameter's type arguments                                                                                                                                                                                                                                                                 |
| `J13009` | `nested-type-arguments`                          | two methods differ only in a parameter's nested type arguments, beside an identical parameter                                                                                                                                                                                                                                        |
| `J13009` | `type-variable-and-its-bound`                    | a method taking a class type variable `T` and one taking `Object`, `T`'s erasure                                                                                                                                                                                                                                                     |
| `J13009` | `different-erasure`                              | near miss: two same-named methods whose parameter lists erase differently                                                                                                                                                                                                                                                            |
| `J13009` | `generic-implicit-enum-erasure`                  | a generic `<T extends java.lang.String> E valueOf(T)` whose erasure clashes with an enum's implicit `valueOf(String)`                                                                                                                                                                                                                |
| `J13009` | `generic-implicit-local-enum-erasure`            | a generic `<T extends java.lang.String> E valueOf(T)` whose erasure clashes with a local enum's implicit `valueOf(String)`                                                                                                                                                                                                           |
| `J13009` | `same-erasure-body-class`                        | two methods in a local or anonymous class body whose signatures have the same erasure without overriding                                                                                                                                                                                                                             |
| `J13010` | `unresolved-supertype`                           | near miss: an unresolved superclass may settle unrelated defaults; Vlie stays silent on the incomplete closure, while javac reports the conflict                                                                                                                                                                                     |
| `J13010` | `unrelated-defaults`                             | a class inherits one parameterless default method from two unrelated interfaces                                                                                                                                                                                                                                                      |
| `J13010` | `unrelated-defaults-with-parameters`             | a class inherits one default method with parameters from two unrelated interfaces                                                                                                                                                                                                                                                    |
| `J13008` | `private-superclass-method-implements-nothing`   | a class whose superclass declares a private `run` implements `Runnable`, which the private method doesn't implement                                                                                                                                                                                                                  |
| `J13008` | `anonymous-class-creation`                       | `new Shape {}`, a generic class's and `AbstractList`'s anonymous subclass leave a method unimplemented, reported at the class body's `{`                                                                                                                                                                                             |
| `J13008` | `qualified-anonymous-class`                      | `outer.new Task {}` leaves the member class's `run` unimplemented; near miss: one that implements it (REQ-5723)                                                                                                                                                                                                                      |
| `J13008` | `anonymous-class-in-anonymous-method`            | an anonymous class created in a method of another anonymous class leaves `run` unimplemented                                                                                                                                                                                                                                         |
| `J13008` | `enum-constant-body`                             | an enum constant's class body leaves its enum's abstract method unimplemented, reported at the constant's name                                                                                                                                                                                                                       |
| `J13008` | `first-unimplemented-only`                       | a class leaving two interface methods unimplemented reports one, the last the interface declares                                                                                                                                                                                                                                     |
| `J13008` | `own-abstract-method`                            | a class that isn't abstract declares an abstract method                                                                                                                                                                                                                                                                              |
| `J13008` | `local-class`                                    | a local class implements `Runnable` without `run`                                                                                                                                                                                                                                                                                    |
| `J13008` | `record`                                         | a record implements `Runnable` without `run`                                                                                                                                                                                                                                                                                         |
| `J13008` | `enum-without-constant-bodies`                   | an enum none of whose constants has a class body implements `Runnable` without `run`                                                                                                                                                                                                                                                 |
| `J13008` | `anonymous-and-constant-bodies-implemented`      | near miss: anonymous classes, a diamond one included, constant bodies, a record's accessor, a local class and an inherited superclass method implement every abstract method                                                                                                                                                         |
| `J13008` | `concrete-superclass-not-searched`               | a class leaves an interface method unimplemented; near miss: its subclass, whose concrete superclass javac takes as complete                                                                                                                                                                                                         |
| `J13008` | `kotlin-fun-interface`                           | a concrete class implements a source-declared Kotlin `fun interface` without implementing its abstract method, beside a class that implements it and a class that `extends` it (reporting only `J14030`)                                                                                                                             |
| `J13010` | `interface-inherits-unrelated-defaults`          | an interface extends two interfaces that give one method as a default                                                                                                                                                                                                                                                                |
| `J13010` | `intersection-components`                        | a cast's intersection type or a type parameter's bounds inherit the conflicting methods from two components                                                                                                                                                                                                                          |
| `J13010` | `generic-intersection-components`                | a method of a generic component conflicts once its type arguments are substituted into its parameters and return type; near miss: the same components with other arguments                                                                                                                                                           |
| `J13026` | `interface-inherits-default-and-abstract`        | an interface extends an interface with a default and one with an abstract method of one signature                                                                                                                                                                                                                                    |
| `J13026` | `abstract-class-inherits-default-and-abstract`   | an abstract class implements the same two interfaces                                                                                                                                                                                                                                                                                 |
| `J13026` | `intersection-components`                        | a cast's intersection type or a type parameter's bounds inherit the conflicting methods from two components                                                                                                                                                                                                                          |
| `J13026` | `generic-intersection-components`                | a method of a generic component conflicts once its type arguments are substituted into its parameters and return type; near miss: the same components with other arguments                                                                                                                                                           |
| `J13027` | `interface-inherits-incompatible-returns`        | an interface extends interfaces whose abstract methods return `int` and `long`                                                                                                                                                                                                                                                       |
| `J13027` | `intersection-components`                        | a cast's intersection type or a type parameter's bounds inherit the conflicting methods from two components                                                                                                                                                                                                                          |
| `J13027` | `generic-intersection-components`                | a method of a generic component conflicts once its type arguments are substituted into its parameters and return type; near miss: the same components with other arguments                                                                                                                                                           |
| `J13010` | `substitutable-return-types`                     | near miss: abstract methods returning `Object` and `String`, and ones that differ only in `throws`                                                                                                                                                                                                                                   |
| `J13010` | `one-interface-overrides-the-other`              | near miss: an interface extends an interface and the subinterface that redeclares its default abstract                                                                                                                                                                                                                               |
| `J13010` | `superclass-method-wins-over-interfaces`         | near miss: an abstract class whose superclass declares the method abstract implements an interface giving it as a default                                                                                                                                                                                                            |
| `J13019` | `default-to-string`                              | an interface's default `toString`                                                                                                                                                                                                                                                                                                    |
| `J13019` | `default-equals`                                 | an interface's default `equals(Object)`                                                                                                                                                                                                                                                                                              |
| `J13019` | `default-hash-code`                              | an interface's default `hashCode`                                                                                                                                                                                                                                                                                                    |
| `J13019` | `overloads-and-abstract-redeclarations`          | near miss: default overloads of `toString` and `equals`, and abstract redeclarations of `toString` and `hashCode`                                                                                                                                                                                                                    |
| `J13019` | `local-interface-default-object-member`          | a local interface declares a default `toString`                                                                                                                                                                                                                                                                                      |
| `J13020` | `method-overrides-nothing`                       | a diamond anonymous class of `Handler<T>` declares `log` beside `handle`                                                                                                                                                                                                                                                             |
| `J13020` | `private-or-explicit-type-arguments`             | near miss: a private helper and `toString` in a diamond anonymous class, and `log` in one with explicit type arguments                                                                                                                                                                                                               |
| `J13020` | `inaccessible-member-type-in-parameter`          | near miss: a diamond anonymous class of a superclass in another package whose package-private member type hides an interface's, overrides with the imported member type                                                                                                                                                              |
| `J13020` | `accessible-member-type-in-parameter`            | near miss: a diamond anonymous class of a same-package superclass overrides with the superclass's member type, which shadows the import                                                                                                                                                                                              |
| `J13021` | `superclass-parameterized-into-equal-signatures` | a class extends `Base<String>`, whose `put(T)` and `put(String)` then coincide                                                                                                                                                                                                                                                       |
| `J13021` | `type-argument-keeps-signatures-apart`           | near miss: the same superclass parameterized with `Integer`                                                                                                                                                                                                                                                                          |
| `J13022` | `supertype-parameterized-into-equal-signatures`  | an interface extends `Source<String>`, whose `byte read(String)` and `char read(T)` then coincide                                                                                                                                                                                                                                    |
| `J13022` | `type-argument-keeps-signatures-apart`           | near miss: the same interface parameterized with `Integer`                                                                                                                                                                                                                                                                           |
| `J13022` | `inferred-getter-result-beside-a-written-one`    | near miss: two extension getters that coincide, one typed by its body, return `int`                                                                                                                                                                                                                                                  |
| `J13023` | `instance-method-same-erasure-no-override`       | `put(Box<Integer>)` in a subclass of a class with `put(Box<String>)`                                                                                                                                                                                                                                                                 |
| `J13030` | `static-method-same-erasure-no-hide`             | the same with static methods                                                                                                                                                                                                                                                                                                         |
| `J13023` | `same-signature-or-erased-signature`             | near miss: the same signature, and a raw parameter type, which is the erasure and overrides                                                                                                                                                                                                                                          |
| `J13023` | `type-variable-parameter`                        | `compareTo(Object)` under a class implementing `Comparable<Ordered>`, and `put(Object)` in a class extending `Box<String>` with `put(T)`                                                                                                                                                                                             |
| `J13023` | `erased-type-variable-override`                  | near miss: `getIfPresent(Object, boolean)` for `getIfPresent(K, boolean)`, `weigh(Object, Object)` for `weigh(K, V)`, `deserialize(String, Object)` for `deserialize(String, T)`, and `Iterable<?>` for `Iterable<? extends Object>`                                                                                                 |
| `J13023` | `inner-class-of-a-generic-superclass`            | near miss: `Tree<R, C, V>.TreeRow extends Row`, `Row` an inner class of `Tree`'s superclass `Standard<R, C, V>`, overrides `Row.put(C, V)`, read with `Tree`'s `C` and `V` (JLS 8.1.3, REQ-6884)                                                                                                                                     |
| `J13023` | `wildcards-equivalent-through-declared-bound`    | `wide(List<?>)` beside `wide(List<? extends Number>)`, and as a near miss `apply(Job<?, ?>)` overriding `apply(Job<? extends Job, ? extends Run>)`, whose arguments contain each other through `Job`'s declared bounds (REQ-6892)                                                                                                    |
| `J13023` | `overrides-through-type-arguments`               | near miss: overrides of `put(T)`, `compare`, `add` and `get` through the type arguments a class gives, a raw supertype, generic methods and overloads of another erasure                                                                                                                                                             |
| `J13023` | `kotlin-declaration-site-wildcards`              | near miss: Java overrides of Kotlin interfaces using declaration-site variance wildcards (`Set<Annotation>`, `List<Number>`, `Map<Number, Number>`, `Map.Entry<Number, Number>`, `Comparable<String>`, user-defined `out`/`in` types, and `@JvmSuppressWildcards(false)`)                                                            |
| `J13023` | `kotlin-final-type-arg-no-wildcard`              | a Java override adding `? extends String` against Kotlin `Set<String>`, whose final type argument projects without a wildcard                                                                                                                                                                                                        |
| `J13023` | `local-method`                                   | a method declared on a local class clashing by erasure with an inherited supertype method without overriding it                                                                                                                                                                                                                      |
| `J13023` | `inherited-local-method`                         | a local class inheriting two clashing same-erasure non-override-equivalent methods from supertypes                                                                                                                                                                                                                                   |
| `J13023` | `anonymous-method`                               | a method declared on an anonymous class clashing by erasure with an inherited supertype method                                                                                                                                                                                                                                       |
| `J13023` | `enum-constant-method`                           | a method declared on an enum constant body clashing by erasure with an inherited enum method                                                                                                                                                                                                                                         |
| `J13023` | `record-method`                                  | a method declared on a record clashing by erasure with an inherited superinterface method                                                                                                                                                                                                                                            |
| `J13024` | `override-meets-another-erasure`                 | `put(Integer)` overriding `Sink<Integer>`'s `put(X)` in a class whose superclass has `put(Object)`                                                                                                                                                                                                                                   |
| `J13010` | `class-overrides-conflict`                       | near miss: the class overrides the method both interfaces supply                                                                                                                                                                                                                                                                     |
| `J13011` | `final-source-class`                             | a class extends a `final` class declared in source                                                                                                                                                                                                                                                                                   |
| `J13011` | `nested-class-shadows-final`                     | near miss: a nested class's simple name shadows a top-level `final` class                                                                                                                                                                                                                                                            |
| `J13011` | `qualified-non-final-nested-class`               | near miss: a `final` class extends a qualified non-final nested class of the same simple name                                                                                                                                                                                                                                        |
| `J13011` | `enum-implicitly-final`                          | a class extends an enum none of whose constants has a class body, which javac reports as `cant.inherit.from.final` beside `enum.types.not.extensible`                                                                                                                                                                                |
| `J13012` | `empty-superclass`                               | an `@Override` method in a class whose superclass declares no methods                                                                                                                                                                                                                                                                |
| `J13012` | `empty-interface`                                | an `@Override` method in a class whose only interface declares no methods                                                                                                                                                                                                                                                            |
| `J13012` | `no-method-of-that-name`                         | an `@Override` method whose name no supertype method has                                                                                                                                                                                                                                                                             |
| `J13012` | `override-after-type-parameters`                 | a generic method with `@Override` between its type parameters and its result, whose name no supertype method has                                                                                                                                                                                                                     |
| `J13012` | `annotation-on-its-own-line`                     | an `@Override` on its own line above a method no supertype declares, reported at the annotation's line                                                                                                                                                                                                                               |
| `J13012` | `overrides-superclass-method`                    | near miss: an `@Override` method that overrides a superclass method                                                                                                                                                                                                                                                                  |
| `J13012` | `overrides-object-method`                        | near miss: an `@Override` method that overrides an `Object` method                                                                                                                                                                                                                                                                   |
| `J13012` | `implements-abstract-method`                     | near miss: an `@Override` method that implements an abstract method of a nested abstract base class                                                                                                                                                                                                                                  |
| `J13012` | `shadowed-override-annotation`                   | near miss: methods overriding nothing carry `@Override` where a member annotation interface `Override` shadows `java.lang.Override` (JLS 6.4.1), whose use alone javac's `Check.checkOverrideAnnotations` checks                                                                                                                     |
| `J13012` | `body-class-override`                            | a local, anonymous or enum constant body has an explicit non-overriding method annotation                                                                                                                                                                                                                                            |
| `J13012` | `explicit-anonymous-diamond-override`            | an anonymous diamond method has an explicit non-overriding annotation                                                                                                                                                                                                                                                                |
| `J13012` | `interface-overrides-protected-object-method`    | an interface's `@Override Object clone`, since an interface declares only `Object`'s public methods (JLS 9.2); its `@Override String toString` overrides                                                                                                                                                                             |
| `J13012` | `interface-method-of-no-supertype`               | an interface's `@Override void draw` beside an `@Override` of the `compareTo` it inherits from `Comparable`                                                                                                                                                                                                                          |
| `J13012` | `record-method-of-no-supertype`                  | a record's `@Override int y`, which accesses no component, beside an `@Override` component accessor and `equals`                                                                                                                                                                                                                     |
| `J13012` | `enum-method-of-no-supertype`                    | an enum's `@Override String label` beside an `@Override toString`                                                                                                                                                                                                                                                                    |
| `J13012` | `supertype-named-through-another-file`           | near miss: `@Override getAuthMethod` in a class whose superclass, in another file, implements the `Authenticator` its own file imports, while the class's file imports another `Authenticator`                                                                                                                                       |
| `J13012` | `overrides-platform-class-over-foreign-stub`     | an `@Override` method no method of the platform `com.sun.nio.sctp.MessageInfo` declares, beside overrides of its `address`, `association` and `streamNumber(int)`, in a class extending it from a module that depends on another module's methodless source `MessageInfo`                                                            |
| `J13012` | `kotlin-fun-interface-class-file`                | an `@Override` of an unrelated `intercept(String)` beside overrides taking `Chain` and `Interceptor.Chain` from a compiled Kotlin `fun interface`                                                                                                                                                                                    |
| `J13012` | `top-level-dollar-kotlin-interface`              | near miss: a top-level Java class with `$` in its simple name implements a source Kotlin `fun interface`, alongside a plain Kotlin interface variant whose incompatible overload reports J13012                                                                                                                                      |
| `J13012` | `incompatible-result-overrides-nothing`          | an `@Override` method whose return type cannot stand for the inherited one                                                                                                                                                                                                                                                           |
| `J13012` | `same-erasure-non-subsignature-override`         | an `@Override` method has the same erasure as an inherited generic parameter type without being a subsignature                                                                                                                                                                                                                       |
| `J13012` | `setter-parameter-against-inferred-property`     | a setter of another parameter type than the Kotlin property whose value gives its type                                                                                                                                                                                                                                               |
| `J13013` | `instance-overrides-static`                      | an instance method has the signature of a superclass's static method                                                                                                                                                                                                                                                                 |
| `J13029` | `static-hides-instance`                          | a static method has the signature of a superclass's instance method                                                                                                                                                                                                                                                                  |
| `J13029` | `body-class-instance-method`                     | a `static` method in a local or anonymous class attempting to hide an instance method of its supertype                                                                                                                                                                                                                               |
| `J13013` | `static-hides-static`                            | near miss: a static method hides a superclass's static method                                                                                                                                                                                                                                                                        |
| `J13013` | `package-private-in-another-package`             | an instance `before` of a subclass in the superclass's package beside its `static void before`, and as a near miss one in another package, which overrides nothing (JLS 8.4.8.1, REQ-6894)                                                                                                                                           |
| `J13013` | `body-class-static-method`                       | an instance method in a local or anonymous class attempting to override a `static` supertype method                                                                                                                                                                                                                                  |
| `J13014` | `override-annotation-on-static`                  | a static method that hides a superclass's static method carries `@Override`                                                                                                                                                                                                                                                          |
| `J13014` | `annotation-on-its-own-line`                     | the `@Override` of a hiding static method stands on its own line, reported at the annotation's line                                                                                                                                                                                                                                  |
| `J13004` | `primitive-return-widened`                       | an override returns `long` where the overridden method returns `int`                                                                                                                                                                                                                                                                 |
| `J13003` | `same-interface-written-two-ways`                | a class names `Runnable` and `java.lang.Runnable` in one `implements` list                                                                                                                                                                                                                                                           |
| `J13003` | `same-arguments-spelled-twice`                   | `Comparable<String>` and `Comparable<java.lang.String>` in one list, reported at the second's type arguments                                                                                                                                                                                                                         |
| `J13003` | `different-parameterizations-repeat`             | two parameterizations of one interface in one list repeat it, beside `J13002`                                                                                                                                                                                                                                                        |
| `J13002` | `through-superclass`                             | a class implements `Comparable<Integer>` and extends a class implementing `Comparable<String>`, and gets no `J13008`                                                                                                                                                                                                                 |
| `J13002` | `parameterizations-through-two-interfaces`       | two superinterfaces extend two parameterizations of `Comparable`                                                                                                                                                                                                                                                                     |
| `J13002` | `enclosing-instance-and-raw-arguments`           | direct and indirect superinterfaces with differing enclosing-instance type arguments (`Box<Outer<String>.Inner>` versus `Box<Outer<Integer>.Inner>`), raw versus parameterized forms, header self-member scoping, and method type-parameter bounds (`<T, U extends Box<T> & Box<A>>`), with equivalent spellings silent for `J13002` |
| `J13004` | `void-return-replaced`                           | an `int` method overrides a `void` one                                                                                                                                                                                                                                                                                               |
| `J13004` | `generic-return-with-other-arguments`            | `List<Integer> names` overrides `List<String> names`                                                                                                                                                                                                                                                                                 |
| `J13004` | `substituted-generic-return`                     | near miss: overrides of a generic superclass's methods return its type variable's substitute, a subtype of a wildcard return, a raw type and an array of the substitute (JLS 8.4.8.3)                                                                                                                                                |
| `J13004` | `incompatible-return-type`                       | an override returns `String` where the overridden method returns `int`                                                                                                                                                                                                                                                               |
| `J13004` | `return-type-against-inferred-getter`            | an override returns `String` where a Kotlin property typed by its value is `int`                                                                                                                                                                                                                                                     |
| `J13004` | `body-class-incompatible-return`                 | a method in a local or anonymous class returning a type incompatible with the supertype method it overrides                                                                                                                                                                                                                          |
| `J13008` | `raw-generic-supertype`                          | a class extends a generic class raw, and another implements `Comparable` raw, implementing nothing                                                                                                                                                                                                                                   |
| `J13008` | `type-variable-through-class-files`              | a class implements `UnaryOperator<String>` without `apply`, which `Function`'s type variable declares through class files                                                                                                                                                                                                            |
| `J13008` | `implemented-through-class-files`                | near miss: classes implement `UnaryOperator`, `BinaryOperator` and `AbstractList` through their class files' type variables                                                                                                                                                                                                          |
| `J13008` | `class-named-as-an-inherited-member-type`        | a member class named like the interface it implements reported at its own name; near miss: one named like a member type it inherits implements its method, checked by its binary name (REQ-6869)                                                                                                                                     |
| `J13008` | `inherited-member-type-in-signature`             | near miss: an anonymous and a local class of `Rule` implement `Handler matchAndApply(Handler)`, where `Handler` names the member class `Rule.Handler` they inherit, not the imported interface of the name (REQ-5763)                                                                                                                |
| `J13008` | `lombok-getter-implements-interface-method`      | near miss: a Lombok getter implements an interface's method (SPC-0331)                                                                                                                                                                                                                                                               |
| `J13008` | `lombok-delegate-implements-interface-methods`   | near miss: `@Delegate List<String>` implements `Collection<String>`'s methods, and `@Delegate(types = Sizes.class)` `Sizes.size` (REQ-1495)                                                                                                                                                                                          |
| `J13011` | `lombok-value-makes-the-class-final`             | a class extends a `@Value` class, which Lombok makes final (REQ-1470)                                                                                                                                                                                                                                                                |
| `J13011` | `implicit-final-record`                          | a class explicitly extending a record                                                                                                                                                                                                                                                                                                |
| `J13011` | `local-final-class`                              | a local class extending a locally declared final class                                                                                                                                                                                                                                                                               |
| `J13028` | `anonymous-class-of-a-class-file`                | `extends Outer$1` and `implements Outer$1` in `Outer`'s package; near miss: a class that extends the member class `Outer.Named`                                                                                                                                                                                                      |
| `J13010` | `closure-with-library-interface`                 | two source interfaces' defaults conflict, one interface extending `Runnable`                                                                                                                                                                                                                                                         |
| `J13010` | `superclass-method-wins`                         | near miss: a superclass's concrete method settles two interfaces' defaults, and a subinterface's default overrides its superinterface's (JLS 8.4.8)                                                                                                                                                                                  |
| `J13010` | `inherited-member-type-parameter`                | two interfaces' defaults take one member type, one naming it simply as a member its superinterface inherits and the other qualified                                                                                                                                                                                                  |
| `J13026` | `library-type-argument`                          | an abstract class implements `Consumer<String>` and an interface with a default `accept(String)`, which `Consumer`'s type variable reaches through its class file                                                                                                                                                                    |
| `J13026` | `default-and-abstract-of-one-interface-coincide` | a default and an abstract method of one generic interface coincide                                                                                                                                                                                                                                                                   |
| `J13010` | `library-type-argument-differs`                  | near miss: the same with a default `accept(Integer)`, an overload of `accept(String)`                                                                                                                                                                                                                                                |
| `J13010` | `defaults-of-one-interface-coincide`             | two defaults of one generic interface coincide under its type argument                                                                                                                                                                                                                                                               |
| `J13002` | `type-parameter-bound-different-arguments`       | a type parameter's intersection bound inherits two different parameterizations of one generic interface                                                                                                                                                                                                                              |
| `J13010` | `enum-record-and-local-unrelated-defaults`       | an enum, a record, and a block-local class each inherit unrelated default implementations of the same method                                                                                                                                                                                                                         |
| `J13007` | `lombok-accessors-make-final`                    | a subclass overrides the getter and setter `@Accessors(makeFinal = true)` makes final, and the getter `lombok.accessors.makeFinal = true` makes final (REQ-1492)                                                                                                                                                                     |
| `J13007` | `private-final-method-not-inherited`             | near miss: a subclass declares a final method beside a superclass's `private final` one                                                                                                                                                                                                                                              |
| `J13007` | `body-class-final-method`                        | a local or anonymous class attempting to override a `final` supertype method                                                                                                                                                                                                                                                         |

## Failure paths

Each failure enters or retains the member best-effort so downstream
references and typing continue without cascading errors.

| Code     | Recovery                                                                                                 |
| -------- | -------------------------------------------------------------------------------------------------------- |
| `J13001` | The supertype walk is node-capped and never recurses through a revisited type.                           |
| `J13002` | Pick one parameterization, suppress `J13008` on the class, and continue member resolution.               |
| `J13003` | Deduplicate the superinterface list; `quickfix` code action removes the duplicate entry.                 |
| `J13004` | Use the declared return type and keep the member entered.                                                |
| `J13005` | Retain the declared visibility on the overriding method.                                                 |
| `J13006` | Ignore the extra checked exception for downstream typing.                                                |
| `J13007` | Retain both members so callers keep resolving.                                                           |
| `J13008` | Synthesize a stub member so the class's API resolves; `quickfix` code action implements missing methods. |
| `J13009` | Enter one member and keep typing other declarations.                                                     |
| `J13010` | Enter one method; `quickfix` code action inserts an explicit overriding method.                          |
| `J13026` | Enter one method; `quickfix` code action inserts an explicit overriding method.                          |
| `J13027` | Enter one method; `quickfix` code action inserts an explicit overriding method.                          |
| `J13011` | Inheritance still resolves and inherited members stay visible.                                           |
| `J13028` | Inheritance still resolves and inherited members stay visible.                                           |
| `J13012` | Ignore the `@Override` assertion and keep the method declaration.                                        |
| `J13013` | Stop further override checks on the mismatched pair and retain both declarations.                        |
| `J13029` | Stop further override checks on the mismatched pair and retain both declarations.                        |
| `J13014` | Ignore `@Override` and keep the static method hiding declaration intact.                                 |
| `J13015` | Warning only; keep the method's `throws` clause intact.                                                  |
| `J13016` | Warning only; keep `equals(Object)` and inherited `Object.hashCode` intact.                              |
| `J13017` | Warning only; keep the overriding method's declared parameter form intact.                               |
| `J13025` | Warning only; keep the overriding method's declared parameter form intact.                               |
| `J13018` | Warning only; keep the overriding or inherited method's return type intact.                              |
| `J13019` | Retain the interface's default method declaration without further cascade.                               |
| `J13020` | Keep the declared method on the anonymous class body for internal calls.                                 |
| `J13021` | Keep the superclass parameterization and members visible for body analysis.                              |
| `J13022` | Keep the direct supertype parameterization and members visible for body analysis.                        |
| `J13023` | Keep the declared method without treating it as overriding the clashing member.                          |
| `J13030` | Keep the declared method without treating it as hiding the clashing member.                              |
| `J13024` | Keep the declared override and inherited methods intact without further cascade.                         |

## javac 25 reachability notes

On `javac` 25.0.5 (`jdk-25.0.5+8`), two theme-13 diagnostic keys have
special reachability constraints:

- `compiler.warn.override.bridge` is unreachable from Java source.
  `Check.checkOverride` warns only when the overridden method carries
  `BRIDGE`, which `TransTypes` attaches to post-attribution bridges and
  `ClassReader` reads only from `ACC_BRIDGE` or a legacy `Bridge`
  attribute; `ClassReader.enterMember` skips synthetic non-lambda
  members, and every bridge `javac` writes carries
  `ACC_BRIDGE | ACC_SYNTHETIC`. Only a hand-crafted class file with a
  non-synthetic bridge reaches it (`examples.not-yet.txt` in `javac`).
- `compiler.err.cant.inherit.from.anon` is reachable only through a
  class file: `Attr.checkBase` reports it when a supertype clause names
  an anonymous class by binary name (for example,
  `class X extends Outer$1 {}` in the same package as `Outer`). `J13028`
  detects this from the stub reader's mark (`REQ-5623`), and its
  fixtures hold the class files as bytes. The class body then checks no
  constructor of the rejected superclass, so no `J11001` follows.
