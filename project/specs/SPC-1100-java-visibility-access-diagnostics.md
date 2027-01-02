---
id: SPC-1100
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-2326,
    REQ-9308,
    REQ-5461,
    REQ-6861,
    REQ-5463,
    REQ-6928,
    REQ-5550,
    REQ-9994,
    REQ-9902,
    REQ-9714,
    REQ-9779,
    REQ-9784,
    REQ-9785,
    REQ-4300,
    REQ-4301,
    REQ-4302,
    REQ-4303,
    REQ-4304,
    REQ-4305,
    REQ-4306,
    REQ-4307,
    REQ-5628,
    REQ-6033,
    REQ-6034,
    REQ-6035,
    REQ-5433,
    REQ-6842,
    REQ-6880,
  ]
---

# Java visibility and access diagnostics (theme 04)

## Status

| Field                         | Value                                                                                                                                                                                                                                                                                                                                                                                                     |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state          | **Implemented** (12 active descriptors, all emitted, each with gold fixtures)                                                                                                                                                                                                                                                                                                                             |
| Implemented codes (`kind.rs`) | **12** descriptors (**11** `Error`, **1** `Warning`): `J04001`–`J04012`                                                                                                                                                                                                                                                                                                                                   |
| Emitting crates               | `vlie-inference-member-attribution` (`call.rs`, `overload.rs`), `vlie-inference-receiver-lookup` (`lib.rs`), `vlie-inference-diagnostics` (`deprecation.rs`), `vlie-analysis-modules` (`module_graph/diagnostics.rs`, `module_graph/visibility.rs`, `module_graph/member_access.rs`), `vlie-analysis-annotations-java` (`class_file_access.rs`, `auxiliary.rs`), `vlie-name-resolution` (`import_map.rs`) |

All 12 descriptors in theme `04` are active in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs` carry
`Counterpart::Javac` mappings and have requirements in force. All 12
(`J04001`–`J04012`) have gold fixtures under
`tests/diagnostics/java/04-visibility-and-access/`.

## Scope

Theme `04` covers Java access-control diagnostics: members or types that
resolve but whose access modifier, JPMS module boundary, or
enclosing-type visibility forbids use from the call site, classes a
class-path signature names that the unnamed module can't find,
unreadable class files, non-public service implementations, and javac's
`auxiliaryclass` warning. It defines 12 implemented codes
(`J04001`–`J04012`). The whole-catalog contract lives in `SPC-1000`.

## Boundary

- **Resolve-then-flag (`REQ-4306`)**: An inaccessible but resolved
  member or type is never downgraded to "cannot find symbol". Type
  resolvers shared with declaration positions
  (`vlie_resolve::resolve_type_ref_to_id`) must not filter by
  visibility, because declaration positions need the resolved type
  regardless of accessibility to type-check the rest of the declaration;
  instead, each use-site consumer (`check_member_visible`,
  `report_inaccessible_type`, `report_inaccessible_enclosing_type`,
  `InaccessibleTypeUseCheck`) flags visibility after resolution.
- **Module identity**: Module identity for theme `04` visibility checks
  is the module name. Per JLS §6.6.1, `exports` and `requires` govern
  access across modules only, so multiple `module-info.java` files in
  different roots declaring the same module name (such as a main root
  and a patched test root) share one module identity, and accesses
  between them are intra-module (emitting none of `J04002`, `J04003`, or
  `J04011`). Another module reads only the `exports` and `requires` of
  the module's main descriptors, so a package a test compilation's
  descriptor alone exports stays hidden from it (`REQ-2856`).
- **Module membership (`REQ-9784`)**: The cross-module checks decide
  first which module a file compiles into, one of three facts. A file is
  of a named module when `--patch-module` compiles it into one — its own
  patch, or, in a compilation that places no file on a module source
  path, the module another source of the compilation is patched into,
  because javac then compiles every source of that compilation into the
  patched module — or else when a descriptor's module owns it; it reads
  what that module's descriptor, project or module-path, requires. A
  file no patch, descriptor, or module source path places is of the
  unnamed module when its compilation is recorded, when the workspace
  declares no named module, or when its options name a module path.
  Every other file is of an unknown module — a placed file with no
  descriptor, a file patched into a module whose descriptor isn't known,
  or an unattributed file of a workspace with a named module and no
  module path — and reports none of `J04002`, `J04003`, or
  `J04009`–`J04012`. Pre-Java-9 targets report none of them either
  (`REQ-9714`). The module of a source class a file names is decided the
  same way, from the class's own file, with one exception for a reader
  in the unnamed module: a class another compilation patches into a
  module reaches the unnamed module through its class path, where javac
  reads it as the unnamed module's own class, so it is checked against
  no module's exports.
- **Package owners**: A package several modules hold — workspace
  modules, module-path modules (the first of a name in module-path
  order), JDK modules, and patch archives
  (`--patch-module <module>=<jar>`, whose packages belong to the patched
  module) — is looked up across all of them. A star import is visible
  when any owner the file's module reads exports the package to it;
  otherwise it reports against the first owner the module reads, or the
  first owner when it reads none. A file of the unnamed module reads a
  workspace module only when the unnamed module resolves it: a type of
  one it doesn't resolve, and a star import of a package such a module
  holds, report nothing, because the module's place on the module path
  isn't known. For a star import in the unnamed module, a package that a
  source of the unnamed module or a class-path archive also holds is the
  unnamed module's own regardless of any named module holding it beside
  them, so it reports nothing.
- **Emitting stages**:
- `vlie-inference-bodies` emits `J04001`, `J04004`, `J04006`, and
  `J04007` (static qualifiers in bodies), surfaced through
  `type_diagnostics`.
- `vlie-analysis` emits `J04002`, `J04003`, `J04008`, `J04009`,
  `J04010`, `J04011`, and `J04012` through `module_diagnostics`
  (`module_graph/diagnostics.rs`, with `module_graph/visibility.rs` for
  import and qualified-name checks, `module_graph/member_access.rs` for
  member-site checks, `module_graph/membership.rs` for per-file
  membership, `module_graph/ownership.rs` for type/package ownership,
  `module_graph/services.rs` for the services and implementations a
  module declaration names, where it emits `J04006` and `J04008`, and
  `module_graph/sites.rs` for site collection), `J04005`
  (`ClassFileAccessCheck`) and `J04006` (`InaccessibleTypeUseCheck`)
  through `semantic/java/class_file_access.rs`, and `J04007`
  (`AuxiliaryClassUseCheck`) through `semantic/java/auxiliary.rs`.
  Because `module_graph` lives above name resolution in `vlie-analysis`,
  `module_diagnostics` owns all cross-module visibility codes (`J04002`,
  `J04003`, `J04009`–`J04012`).
- `vlie-name-resolution` emits `J04005` and `J04006` during
  `file_import_map` (`import_map.rs`); `file_import_map` deliberately
  emits neither `J04002` nor `J04003`.
- **Related themes**: An unresolved field or name belongs to theme `06`
  (`SPC-1140`), an unresolved import to theme `03` (`SPC-1080`), an
  unreadable class file with a `bad.class.file.header` verdict to
  `J06009` (`SPC-1140`), and JPMS module-declaration rules to theme `25`
  (`SPC-1460`).
- **Severities and lint activation**: Every code in theme `04` has
  default severity `Error` except `J04007`, which has default severity
  `Warning` in javac's `auxiliaryclass` lint category, off by default.
  Both `AuxiliaryClassUseCheck` (type positions, creations, imports,
  annotations) and type inference's post-pass (static qualifiers in
  bodies) consult `vlie_def::auxiliary_class_file`.

## Behaviour

A Java file reads a Kotlin declaration's visibility from its JVM
projection (`vlie_def::jvm_projection`), where `internal` projects as
`public`, top-level Kotlin `private` declarations (classes, enums,
objects, interfaces) project as `package-private` so same-package Java
callers access them while cross-package Java type uses report `J04006`
(matching package-private Java top-level classes; single-type imports do
not emit `J04006` separately), and an `override` without a written
visibility modifier inherits the overridden member's visibility:

- The Kotlin collector marks an `override` function or property with no
  written visibility keyword using `Modifiers::INHERITED_VISIBILITY`
  while keeping `Visibility::Public` in the raw `ItemTree`.
- During JVM projection, `inherited_visibility` walks the class's
  supertypes strictly in the declared view (`ClassViewKey::declared` —
  each Kotlin class's raw `ItemTree` plus Java and bytecode
  declarations) and never another file's JVM projection, preventing
  Salsa query cycles when two files' classes mutually inherit.
- A candidate is a supertype function of the same name, or for a
  property a property of the same name or its Java or class-file getter
  (`is<Upper>...` / `get<Name>`), that is neither `private` nor
  `static`, is `suspend` exactly when the override is, and takes the
  same erased parameters: context parameters, extension receiver, then
  value parameters. An extension and a member never match, nor do
  members with different numbers of context parameters.
- Type arguments of the supertype clauses are substituted first, and a
  Kotlin type compares as the JVM type it maps to: `Int` as `int`, and
  `Int?` as `Integer`. `Int` also matches a Java `Integer` of unknown
  nullness, or a type parameter given `Int`, when no candidate takes
  `int` itself. An `Array<*>` or `Array<in T>` is an `Object` array, and
  a function type is its `kotlin.jvm.functions.Function<N>`.
- A compiled Kotlin candidate's parameters are those its metadata
  declares, and a compiled Java candidate's those of its class file. A
  source candidate's parameter types and type parameter bounds are read
  as the declaring file writes them, through its imports, Kotlin's
  default imports and typealiases, without a class lookup, which could
  read another file's JVM projection. Two types compare by qualified
  name when both state one, and by simple name otherwise. An unresolved
  supertype argument matches any type.
- The walk goes past intermediate overrides carrying
  `INHERITED_VISIBILITY` and takes the widest declared visibility of the
  members found on the supertype paths, preferring `public` to
  `internal` when both occur. It defaults to `public` when no supertype
  declares a matching member. For a property, the setter inherits its
  visibility independently, following an intermediate override's
  implicit setter even if that property states its own visibility. The
  JVM projection retains `internal` until it determines the
  module-suffixed name (SPC-0700), then exposes it as `public`.
- Java's JVM projection applies this inherited visibility (preventing
  false `J13005` diagnostics on `protected` Java overrides), and so does
  Kotlin's exposed-visibility check through
  `vlie_def::OverrideVisibilityIndex`, which keeps `internal`
  (`SPC-1550`). The item tree reads unmarked overrides as `public`.

### J04001 InaccessibleMember

Right after `infer_field_access` or a method/constructor call resolves
to `(owner TypeId, member_index)`, `check_member_visible` reads the
member's `Visibility` for both source and bytecode owners in Java
(`REQ-4300`). Java `private` access is decided by the declaring
top-level class (JLS §6.6.1), package-private access requires the same
package via `vlie_resolve::visible_by_origin`, and cross-package
`protected` access for Java non-constructor members enforces the JLS
§6.6.2 subclass rule (`REQ-6898`). An inaccessible field still hides
fields of the same name declared by supertypes along that class's
supertype path (`members_over_type_closure_keyed`), so a simple name or
qualifier (`LOG.debug`) reaching the hiding field fires here
(`REQ-6842`, `REQ-6880`). Methods do not hide across accessibility:
overload selection considers only accessible methods declared or
inherited by the receiver type (JLS §15.12.2.1), so an inaccessible
method never shadows an accessible one (`REQ-2326`). `CallMembers`
(`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`)
gates `lookup_method_in_type` per declaring class (`contributes`) rather
than by membership in `members_over_type_closure`'s deduplicated set,
because the deduplicated set keeps one method per signature and a
shallower interface redeclaration would otherwise hide a deeper
interface's method with a more specific return type. When the call can
access no method of the name (`owners.is_empty`), the walk falls back to
asking every class declaring a method the receiver owns or inherits so
`J04001` still reports the inaccessible method while non-inherited
interface static methods remain excluded (`J06005`). Per-class gating
applies only to Java calls (Kotlin calls ask every class in the chain).
javac ref: `compiler.err.report.access`,
`compiler.err.not.def.public.cant.access`,
`compiler.err.cant.apply.symbol(report.access)`. Message:
`"'{0}' has {1} access in '{2}' and cannot be used here. Widen its visibility, add an accessor, or reference it from within its declaring type."`,
where `{0}` is the member name, `{1}` the access word, and `{2}` the
declaring type.

A `new`, anonymous class, `this(...)` or `super(...)` of a class none of
whose constructors the caller can access reports `J04001` only when a
lone constructor compared applies to the arguments, as javac checks
access after applicability. When none applies, the call is reported by
its arguments, such as `J11001`, or `J10001` for a diamond creation.
Where the overload set compared holds another constructor and one
applies, the report is `J11002`, or `J10001` for a diamond.

### J04002 TypeNotVisibleAcrossModule

`module_diagnostics`
(`crates/analysis/vlie-analysis-modules/src/module_graph/visibility.rs`
and `member_access.rs`) checks Java 9+ single-type, static, and star
imports, package-qualified type names, annotations, class literals,
constructor references, qualified `uses` and `provides ... with`
service/implementation names in `module-info.java`, the type qualifiers
of expressions in method, constructor, and initializer bodies, field
initializers, and annotation values (`InferenceResult::type_names`,
which also covers the qualifier of a method reference), and member
accesses in those same bodies through expressions whose static type
belongs to another module (`REQ-4301`, `REQ-9779`, `REQ-9994`). A dotted
name is read as a package-qualified type only where its first segment
names no variable, field, or type in scope, because such a name obscures
a package (JLS 6.4.2), and the walk reads a dotted name of any length
without recursion (`REQ-9889`). It fires when the target type or package
belongs to a different named source, `--module-path`, JDK platform, or
`--patch-module` archive module that the current named (or
`--patch-module`-patched) module reads, but that does not export the
package to it (unqualified, `exports ... to <this module>`, or
`--add-exports <owner>/<package>=<this module>`). A member access from
the unnamed module fires the same way when the module the receiver's
class belongs to is read but doesn't export the package to all modules
or by `--add-exports <owner>/<package>=ALL-UNNAMED`, and only when the
call or field access that produces the receiver is declared by a class
of a named module: a class-path signature, or one of an unnamed-module
source of another compilation, names a class javac never finds from the
unnamed module, reported as `J04012` at the call instead. Several
`module-info.java` files declaring the same module name share one module
identity, so accesses between them are intra-module; pre-Java-9
compilations suppress module visibility checks (`REQ-9714`). javac ref:
`compiler.err.package.not.visible`,
`compiler.err.not.def.access.class.intf.cant.access`,
`compiler.err.not.def.access.class.intf.cant.access.reason`,
`compiler.err.not.def.access.package.cant.access`. Message:
`"Type '{0}' is not visible: module '{1}' does not export package '{2}' to module '{3}'. Add an 'exports {2}' directive (optionally 'to {3}') in '{1}'."`,
where `{0}` is the type, `{1}` the owning module, `{2}` the package, and
`{3}` the reader’s name or `the unnamed module`.

### J04003 PackageNotVisible

The readability half of the named-module check: an import or
package-qualified reference (including qualified `uses` and
`provides ... with` names in `module-info.java`) at Java 9+ resolves to
a source, `--module-path`, JDK platform, or `--patch-module` archive
type or package owned by a different named module that the current named
(or patched) module does not read, decided by `reads_through_with_path`
following JLS §7.7.1 — implicit `java.base`, direct `requires`,
`requires transitive` closure with an `FxHashSet` visited guard and no
depth cap, automatic-module readability, and
`--add-reads <this module>=<owner>` for a resolved owner (`REQ-4302`,
`REQ-9779`). A read of `ALL-UNNAMED` reaches the compilation’s resolved
modules, so it grants access to `java.sql` only if a dependency or
`--add-modules` brings that module into the graph. Files in the unnamed
module use `J04009` and `J04010` instead. javac ref:
`compiler.err.package.not.visible`. Message:
`"Package '{0}' is not visible: module '{1}' does not read module '{2}' that owns it. Add 'requires {2};' to '{1}'."`,
where `{0}` is the package, `{1}` the current module, and `{2}` the
owning module.

### J04004 InaccessibleEnclosingType

During the inference walk, a `.Name` selection whose owner has no field
of that name but has a nested type
(`vlie_resolve::resolve_nested_type_in`) types to that nested type, and
`report_inaccessible_enclosing_type` fires when
`vlie_resolve::visible_by_origin` fails (`REQ-4303`). Bare type names
resolve as static receivers through `infer_path`
(`resolve_name_as_type_id`). Accessing `.length` on an array whose
innermost element class is an inaccessible source class fires the same
way (JLS §10.7). Checked for Java source and bytecode enclosing types
(Java-only). javac ref: `compiler.err.report.access`,
`compiler.err.not.def.public.cant.access`,
`compiler.err.not.def.access.class.intf.cant.access`. Message:
`"This member is declared in an inaccessible enclosing type. Make the enclosing type accessible, or reach the member through an accessible type."`

### J04005 CannotAccessClassFile

javac's `cant.access` for a class whose class file it can't load
(`REQ-4304`). `vlie_def::classpath_class_unloadable` decides it for the
copy of the class the reading compilation takes (`class_copy_from`),
such as one release's entry of a multi-release archive, in three cases:

- **Missing.** A class file's `InnerClasses` attribute declares a member
  class whose own class file no archive the reader takes holds. javac
  enters the member class and then finds no class file for it, so a Java
  reader resolves the name to that class (`ClassStub::member_classes`,
  `ClassViewKey::of_file`). A Kotlin reader resolves a member class by
  its class file alone, so the name is unresolved there, as kotlinc
  reports it.
- **Unreadable.** The archive lists the entry but its data can't be
  read.
- **Corrupt.** The bytes don't parse as a class file, such as a wrong
  magic number or a truncated header, or hold another class than the one
  the file's path names. A parse failure has a named stub with its
  decoding error, but no declaration facts are exposed to analysis.

A class file that parses but that javac rejects, such as one with an
unsupported major version, is `J06009 ClassFileUnreadable` through
`class_file_unreadable` (`REQ-6040, REQ-6042`), not `J04005`. A missing
supertype or signature type of a class file is not `J04005` either.

javac reads a qualified name left to right and reports the first class
it can't complete, and nothing else about the name.
`vlie_resolve::uncompletable_prefix` is that rule, and each reader of a
qualified name gives it its own way to resolve a prefix. The report is
at the `.` that selects the class's name:

- `file_import_map`
  (`crates/frontend/vlie-declaration-resolution/src/import_map.rs`)
  checks every Java import form: single-type, single-static, on-demand
  and static on-demand. A static import from such a class also reports
  `J03006`.
- `ClassFileAccessCheck`
  (`crates/analysis/vlie-analysis-types-java/src/class_file_access.rs`)
  reports each type reference (`CLASS_TYPE`), skipping type parameters
  and enclosing member types.
- An expression that names such a class (`walk/resolve.rs`) is typed as
  an error, so no member selected from it reports, and
  `walk/deprecation.rs` reports `J04005` at the name.
- The `J06007` reporters of qualified type names (`resolution.rs`,
  `java_body_class_signature.rs`) report nothing about a name the rule
  claims.

The descriptor maps to `cant.access`, alone and with the reasons
`class.file.not.found` and `bad.class.file.header`, in `kind.rs` (javac
ref: `compiler.err.cant.access`). Message:
`"Cannot access this type — its class file is missing, unreadable, or corrupt. Check the dependency on the classpath or module-path."`

### J04006 InaccessibleType

Five sites report `J04006`: `inaccessible_import`
(`crates/frontend/vlie-declaration-resolution/src/import_map.rs`, at
each kind of import), `resolve_name_as_type_id` (bare single-segment
name via `vlie_resolve::resolve_type_ref_to_id`), `classify_qualifier`
(each non-leading segment of a dotted qualifier chain, spanning `.` and
the segment), `emit_service_diagnostics`
(`crates/analysis/vlie-analysis-modules/src/module_graph/services.rs`,
for the services and implementations a module declaration names), and
`InaccessibleTypeUseCheck`
(`crates/analysis/vlie-analysis-types-java/src/class_file_access.rs`,
for a type written `p.C` that names a non-public top-level source or
bytecode class of another package, and for a type written as the simple
name of a class a single-type import binds, which the place of the
reference can't use). Each checks the type's own `Visibility` without
double-reporting (`REQ-4305`).

A module declaration stands in no package and no class, so a service its
`uses` or `provides` names, and an implementation another module holds,
report the first class of their path that isn't `public`, also in a
package of the module itself. An implementation of the module itself is
checked for `J04008` instead. The range is the name, and the recorded
position is the `.` before the class, or for a top-level class with a
member class selected from it the `.` after it.

javac reads an import from outside every class, so an import reports the
first class of its path that is `private`, even in its own file, or that
is `protected` or package-private in another package. The range is the
import, and the recorded position is the `.` before the class. For an
import that isn't static, a top-level class that isn't `public` is no
class to another package, whose name reads as a package, so the class
selected from it is reported in its place, and an on-demand import from
it reports `J03002` instead. What the import binds follows javac's
recovery:

- A single-type import binds the class it names, also when that class or
  its top-level class is the one reported, and each use reports on its
  own. A class inside a member class that is reported is not found, so
  its uses report `J06007`.
- An on-demand or static import through a reported class binds nothing.
  A single-static one reports `J03006` as well.
- A single-static import finds a member type only when the whole
  importing package can use it, and otherwise reports `J03001`.

javac ref: `compiler.err.not.def.public.cant.access`,
`compiler.err.report.access`,
`compiler.err.not.def.access.class.intf.cant.access`. Message:
`"'{0}' has {1} access and cannot be used here. Widen its visibility, or reference it from within its declaring package."`,
where `{0}` is the type name and `{1}` the access word.

### J04007 AuxiliaryClassUse

A top-level class declared in a source file whose stem differs from the
class's name is an auxiliary class (JLS §7.6). Naming one from another
file fires at the name (or `.` plus name for a qualified selection)
across field/parameter/local types, qualified types (`p.Helper`),
creations, static qualifiers (`Helper.v`, `REQ-4307`), and annotations
(`@Marker`, `@p.Marker`, including `package-info.java`, `REQ-5628`).
Each class segment in a qualified name (`Helper.Inner`) is checked,
while in-scope type parameters shadow class names
(`REQ-6033, REQ-6034, REQ-6035`).

Because javac marks a class auxiliary only in `TypeEnter.HeaderPhase`
and checks annotations and raw `extends`/`implements` names in
`HierarchyPhase`, Vlie applies an intersection rule for same-compilation
header and import references: build tools such as Maven pass source
files in unspecified order, so file-order-dependent header warnings
would produce false positives. For a non-local type declaration, header
annotations and raw `extends`/`implements` references to a
same-compilation auxiliary class report `J04007` only when an earlier
non-local class in the same file names that auxiliary class in its
header or member signatures (excluding bodies), and the warning is
withheld if an earlier class names the declaration itself (which pulls
it into that earlier `TypeEnter` round); transitive supertype chains
from earlier classes are not followed. Same-compilation imports
(`TypeEnter.ImportsPhase`, before any class header) never report
`J04007`—only imports of auxiliary classes from another compilation or
build module do. Type arguments, bounds, parsed `permits` clauses (where
`JavaFeature::SealedClasses.parsed_in` holds for the file's release),
member signatures and annotations, bodies, and auxiliary classes from
another compilation or build module always report
(`REQ-6033, REQ-6034, REQ-6035`). Unread `permits` clauses neither
report `J04007` nor count in an earlier class's signature names. Nested
classes of an auxiliary class and class-file types are not flagged.
javac ref:
`compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file`.
Message:
`"Class '{0}' is declared in '{1}', a file of another name, so a compiler looking for it by name can't find it. Move it to its own file."`

### J04008 ServiceImplementationNotPublic

A `provides ... with` implementation of the providing module that is not
`public` fires at its name in the directive (`REQ-5433`, JLS §7.7.4),
before every other rule on it: whether or not it declares a `provider()`
method, and also when it is abstract, an inner class or no subtype of
the service. Only the class's own access counts, so a `public` member
class of a package-private class is accepted. An implementation another
module holds is `J04006`. Emitted by `module_diagnostics`
(`module_graph/services.rs`) alongside theme `25`'s service checks
(`J25010`, `J25025`, `J25028`–`J25032`, `J25039`). javac ref:
`compiler.err.not.def.public`. Message:
`"Implementation '{0}' isn't public, so the service loader can't create it. Make it public."`

### J04009 PackageNotReadFromUnnamed

A file in the unnamed module at Java 9+ names by import (single-type,
static, or star) or package-qualified reference (type, annotation, class
literal, method reference, or body/initializer/annotation expression
qualifier) a type or package of a JDK platform module or `--module-path`
module that the unnamed module does not read—neither in javac's default
root modules nor in the `requires` closure of those roots and
`--add-modules` (`REQ-5461`, `REQ-9785`). `--limit-modules` bounds the
closure as well as the roots, and never hides `java.base` or a module
`--add-modules` names. The default roots are the system modules of the
compilation's JDK descriptors, as its `--release` or platform selects
them, bounded by `--limit-modules` and excluding
`DO_NOT_RESOLVE_BY_DEFAULT` incubator modules: at Java 11 and later each
that exports a package to all modules, and at Java 9 and 10 `java.se`
together with each module outside `java.*` that exports a package to all
modules, so a `java.*` module `java.se` doesn't require, such as
`java.xml.bind` at `--release 10`, is not read. A file of an unknown
module, as the module membership rule above decides it, is skipped under
the missing-fact rule (`REQ-9784`), and pre-Java-9 targets return early
(`REQ-9714`). Reported at the name. javac ref:
`compiler.err.package.not.visible` (with
`compiler.misc.not.def.access.does.not.read.from.unnamed`). Message:
`"Package '{0}' is not visible: it belongs to module '{1}' on the module path, which the unnamed module doesn't read. Pass '--add-modules {1}' to the compiler."`

### J04010 PackageNotExportedToUnnamed

A file in the unnamed module at Java 9+ names by import or
package-qualified reference a type or package of a read JDK platform
module or `--module-path` module whose descriptor does not export the
package to all modules and no
`--add-exports <module>/<package>=ALL-UNNAMED` opens it; automatic
modules export every package (`REQ-5463`, `REQ-9785`). A class directory
on the module path counts as an exploded module only when it contains
`module-info.class` (`REQ-6928`). A file of an unknown module is skipped
(`REQ-9784`), and pre-Java-9 targets return early (`REQ-9714`). Reported
at the name. javac ref: `compiler.err.package.not.visible` (with
`compiler.misc.not.def.access.not.exported.from.unnamed` or
`compiler.misc.not.def.access.not.exported.to.module.from.unnamed`).
Message:
`"Package '{0}' is not visible: module '{1}' doesn't export it to the unnamed module. Export it from '{1}', or pass '--add-exports {1}/{0}=ALL-UNNAMED' to the compiler."`

### J04011 MemberOfUnreadModule

A method call or field access at Java 9+ through an expression whose
static type belongs to a module the file's module does not read fires at
the member selection (`.` and member name, `REQ-5550`). The owning
module is resolved from the module graph (for source classes), JDK
platform modules, module-path archives, or the unnamed module for
classpath archives when a module path or module source path is active.
Named (and `--patch-module`-patched) modules read their `requires`
closure across project, JDK, and module-path descriptors plus
`--add-reads` targets (`<target>` or `ALL-UNNAMED`); the unnamed module
reads the same modules as `J04009`, and its member accesses are checked
only where the call or field access producing the receiver is declared
by a class of a named module, as `J04002` states. When the module is
read but does not export the package, `J04002` fires at the same
position (`REQ-9994`). A value declared in the code's own module with a
class the module can't see has javac's erroneous type, which is reported
where the declaration names the class, so a member reached through it
reports neither code. Type-name receivers, `this`/`super`, receivers
whose type already received an inaccessible-package diagnostic in the
same file, files of an unknown module, pre-Java-9 targets, and classpath
classes in compilations without a module path are skipped. javac ref:
`compiler.err.not.def.access.class.intf.cant.access.reason` (with
`compiler.misc.not.def.access.does.not.read`, `.does.not.read.unnamed`,
or `.does.not.read.from.unnamed`). Message:
`"This member's class '{0}' is in package '{1}' of {2}, which {3} doesn't read, so its members can't be used here. Read that module, or reach the member through a type this module reads."`

### J04012 SignatureClassNotFound

A file of the unnamed module at Java 9+ calls a method or reads a field,
in any body `J04002` checks, whose declaring class is a class file of
the class path — or a source of the unnamed module that another
compilation compiles, which this one reads as a class file — and the
expression's static type is a class of a JDK or module-path module whose
package the unnamed module can't see: a module it doesn't resolve, or a
package that module exports neither to all modules nor by
`--add-exports <module>/<package>=ALL-UNNAMED` (`REQ-9902`). javac
completes the signature in the unnamed module, finds no class file for
the class, and reports `cant.access` where it reads the result, instead
of an access error at the member. Reported at the `(` of the call's
argument list; for a field read, at the `.` of the member selection that
reads the field's value, where javac first needs the class, or, when
none does, at the field read's own `.`; once per class in a file, as
`REQ-9902` states. A class the file's imports or qualified names already
reported reports nothing more. The expression keeps the class as its
type, and a member reached through it reports neither `J04011` nor
`J04002` (`REQ-5550`, `REQ-9994`), whether the expression is the call
itself or a local the call initializes, whose type javac makes erroneous
with the call's. javac ref: `compiler.err.cant.access` (with
`compiler.misc.class.file.not.found`). Message:
`"Class '{0}' isn't found: a class-path signature names it, and the unnamed module can't see its package '{1}' of module '{2}'. Pass '--add-modules {2}' or '--add-exports {2}/{1}=ALL-UNNAMED' to the compiler, or use the result as a type the unnamed module sees."`,
where `{0}` is the class, `{1}` its package, and `{2}` its module.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                                 | What the fixture shows                                                                                                                                                                                                                                                                                                                                   |
| -------- | ------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J04001` | `private-field-from-another-file`                                         | a private field is read from another file of its package                                                                                                                                                                                                                                                                                                 |
| `J04001` | `protected-override`                                                      | Java calls a Kotlin override that writes no visibility and overrides a `protected` function, beside a `public` overload of another arity                                                                                                                                                                                                                 |
| `J04001` | `protected-override-of-property`                                          | Java calls the getter of a Kotlin override that writes no visibility and overrides a `protected` property                                                                                                                                                                                                                                                |
| `J04001` | `override-beside-private-overload`                                        | near miss: an override of a `public` member beside a `private` member or another overload of its name stays `public`                                                                                                                                                                                                                                     |
| `J04001` | `private-backing-field-of-a-kotlin-property`                              | Java reads a Kotlin property as a field, `box.name`, which names the property's private backing field in kotlinc's class files                                                                                                                                                                                                                           |
| `J04001` | `private-method-from-another-file`                                        | a private method is called from another file of its package                                                                                                                                                                                                                                                                                              |
| `J04001` | `package-private-inherited-method-from-another-package`                   | `new p.B().n()` from package `q`, where `B` inherits the package-private `n()` of `A` in `p`: the method the call can't access is its one candidate, javac's `not.def.public.cant.access`                                                                                                                                                                |
| `J04001` | `protected-inherited-method-from-another-package`                         | `new p.B().n()` from package `q` through no subclass, where `B` inherits the protected `n()` of `A` in `p`, javac's `report.access`                                                                                                                                                                                                                      |
| `J04001` | `inaccessible-beside-another-arity`                                       | in javac's compact form, a private method of another package that applies, beside a public one of another arity, keeps its access error, javac's `cant.apply.symbol` with `report.access`; beside an inapplicable candidate of the call's arity it is `J11002` (REQ-6861)                                                                                |
| `J04001` | `package-private-field-from-another-package`                              | a package-private field is read from another package                                                                                                                                                                                                                                                                                                     |
| `J04001` | `private-member-from-nested-class`                                        | near miss: a nested class reads a private field of its enclosing class                                                                                                                                                                                                                                                                                   |
| `J04001` | `default-constructor-super-call`                                          | a class that declares no constructor extends one whose only constructor is private, at the class's `class` keyword                                                                                                                                                                                                                                       |
| `J04001` | `implicit-super-call`                                                     | a constructor with no explicit constructor invocation extends the same class, at its body's `{`                                                                                                                                                                                                                                                          |
| `J04001` | `inaccessible-method-beside-inherited-one`                                | near miss: `super.getInitParameter(name)` from another package, whose superclass declares a private `getInitParameter(String, String...)` beside the inherited `getInitParameter(String)`, and `initialize(context)` through an interface whose private static `initialize(C, String...)` sits beside the inherited abstract `initialize(C)`             |
| `J04001` | `accessible-overload-applies`                                             | near miss: a `String` argument from another package calls a public `byClassSpec(Object)` beside a private `byClassSpec(String)`, and a public static `of(Object)` beside a package-private `of(String)`, because only accessible methods are candidates (JLS 15.12.2.1)                                                                                  |
| `J04001` | `record-accessor-is-public`                                               | near miss: from another package, the implicit accessors of a record declared in an interface are called and its implicit canonical constructor creates it: an implicit accessor is `public` (JLS 8.10.3), and the constructor has the record's access, which an interface member's implicit `public` gives (JLS 8.10.4, javac's `Enter` and `TypeEnter`) |
| `J04001` | `private-field-hiding-inherited-field`                                    | a superclass's private field hides the field its own superclass declares, and with no other field of the name in scope a simple name reads it and qualifies a call with it (REQ-6842, REQ-6880)                                                                                                                                                          |
| `J04001` | `qualified-field-hidden-by-private-field`                                 | from another package, a field access through a class whose private field hides its superclass's public field of the name (REQ-6842)                                                                                                                                                                                                                      |
| `J04001` | `qualified-field-hidden-through-subclass`                                 | a field access through a subclass that declares no field of the name, whose superclass's private field hides a public field further up (REQ-6842)                                                                                                                                                                                                        |
| `J04001` | `inherited-interface-field-beside-private-field`                          | near miss: a class inherits an interface's field through an interface beside a superclass whose private field of the name hides nothing on that path (REQ-6842)                                                                                                                                                                                          |
| `J04001` | `interface-field-past-hiding-path`                                        | near miss: an interface's field reached first through a superclass whose private field hides it, and later through an interface path where nothing does (REQ-6842)                                                                                                                                                                                       |
| `J04001` | `lombok-super-builder-impl-is-private`                                    | `@SuperBuilder`'s `BaseBuilderImpl` is a private class of `Base`, so another class can't create one (REQ-1492)                                                                                                                                                                                                                                           |
| `J04001` | `enclosing-field-beside-private-superclass-field`                         | near miss: a nested class whose superclass declares a private field reads the enclosing class's field of the name (REQ-6842)                                                                                                                                                                                                                             |
| `J04001` | `private-superclass-field-shadowed-by-interface`                          | near miss: a class reads a field its interface declares, named like a private static field of an indirect superclass                                                                                                                                                                                                                                     |
| `J04001` | `hidden-constructor-applies`                                              | `new`, `super(...)` and a diamond of a class whose constructors are all private, one of which applies to the arguments                                                                                                                                                                                                                                   |
| `J04001` | `kotlin-default-constructor`                                              | `new` of a Kotlin class whose constructor Java cannot access: a `protected` one from another package, or a sealed class's private one                                                                                                                                                                                                                    |
| `J04001` | `kotlin-object-constructor`                                               | `new` of a Kotlin `object`, `data object` or companion object, or of a class whose only constructor is private: the JVM constructor of each is private; near miss: a class with the default constructor, and the `INSTANCE` and companion fields                                                                                                         |
| `J04002` | `package-not-exported`                                                    | an import names a type whose module doesn't export its package                                                                                                                                                                                                                                                                                           |
| `J04002` | `package-exported-to-another-module`                                      | an import names a type whose package is exported only to another module                                                                                                                                                                                                                                                                                  |
| `J04002` | `package-exported-to-this-module`                                         | near miss: the package is exported to the importing module alone                                                                                                                                                                                                                                                                                         |
| `J04002` | `package-exported-to-several-modules`                                     | near miss: the package is exported to a list that names the importing module                                                                                                                                                                                                                                                                             |
| `J04002` | `one-module-in-two-roots`                                                 | near miss: two source roots declare one module, so the import stays inside it                                                                                                                                                                                                                                                                            |
| `J04003` | `owner-module-not-required`                                               | an import names a type of a module the importing module doesn't require                                                                                                                                                                                                                                                                                  |
| `J04003` | `owner-module-required`                                                   | near miss: the importing module requires the owner                                                                                                                                                                                                                                                                                                       |
| `J04003` | `platform-module-not-read`                                                | a named module imports a type of a JDK module it doesn't read                                                                                                                                                                                                                                                                                            |
| `J04002` | `platform-package-not-exported`                                           | a named module imports a type of a JDK package its module doesn't export                                                                                                                                                                                                                                                                                 |
| `J04004` | `private-nested-class`                                                    | a member is reached through a private nested class                                                                                                                                                                                                                                                                                                       |
| `J04004` | `private-nested-interface`                                                | a constant is reached through a private nested interface                                                                                                                                                                                                                                                                                                 |
| `J04004` | `package-private-nested-class-from-another-package`                       | a member is reached through a package-private nested class from another package                                                                                                                                                                                                                                                                          |
| `J04004` | `public-nested-class`                                                     | near miss: the nested class is public                                                                                                                                                                                                                                                                                                                    |
| `J04004` | `annotation-interface-member-types`                                       | near miss: members are reached through the implicitly public member types of an annotation interface                                                                                                                                                                                                                                                     |
| `J04005` | `missing-class-file`                                                      | a member class a class file declares has no class file, reached by a qualified name, an inherited simple name, a creation and a single-type import                                                                                                                                                                                                       |
| `J04005` | `unreadable-class-file`                                                   | a JAR lists a class whose compressed data no reader can decompress                                                                                                                                                                                                                                                                                       |
| `J04005` | `corrupt-header`                                                          | a class file has a wrong magic number, ends after its version, has a truncated constant pool, or holds another class; a corrupt member class is imported                                                                                                                                                                                                 |
| `J04005` | `unreferenced-class-file`                                                 | near miss: a corrupt class file on the class path that no source names                                                                                                                                                                                                                                                                                   |
| `J04005` | `not-a-class-file`                                                        | a field and a local name a class-path class whose file isn't a class file, by its qualified name, or by its simple name from its own package or through an on-demand import                                                                                                                                                                              |
| `J04005` | `shadowed-simple-name`                                                    | near miss: a type parameter or a member type shadows the unreadable class an on-demand import gives                                                                                                                                                                                                                                                      |
| `J04006` | `package-private-type-by-simple-name`                                     | a package-private type of another package is used by its simple name                                                                                                                                                                                                                                                                                     |
| `J04006` | `package-private-type-by-qualified-name`                                  | a creation and a field name a package-private class of another package by its qualified name                                                                                                                                                                                                                                                             |
| `J04006` | `import-of-a-package-private-type`                                        | a single-type import names a package-private class of another package, reported beside its use                                                                                                                                                                                                                                                           |
| `J04006` | `import-through-a-hidden-class`                                           | an import names a member class that is private, or protected or package-private in another package, or a class inside one; a class inside one is then not found where it is used                                                                                                                                                                         |
| `J04006` | `imported-type-out-of-reach`                                              | a field, a local variable and a cast use such an imported class by its simple name; near miss: inside its own top-level class, in its package, or in a subclass that inherits it                                                                                                                                                                         |
| `J04006` | `on-demand-or-static-import-through-a-hidden-class`                       | an import on demand or a static import goes through such a class                                                                                                                                                                                                                                                                                         |
| `J04006` | `private-member-type-of-superclass-not-inherited`                         | near miss: `Entry` in a `Properties` subclass importing `Map.Entry`, where `Hashtable` declares a private `Entry`, and a private member class of a superclass beside a top-level class of its name (JLS 8.5, REQ-9308)                                                                                                                                   |
| `J04006` | `public-or-same-package-type-by-qualified-name`                           | near miss: qualified names of a public class, and of a package-private class from its own package                                                                                                                                                                                                                                                        |
| `J04004` | `array-of-inaccessible-element-class`                                     | `cart.lines.length` where `lines` is an array of a package-private member class of another package                                                                                                                                                                                                                                                       |
| `J04003` | `owner-module-not-required-by-qualified-name`                             | a field's type names a type of a module the module doesn't require, by its qualified name                                                                                                                                                                                                                                                                |
| `J04002` | `package-not-exported-by-qualified-name`                                  | a field's type names a type of a package its module doesn't export, by its qualified name                                                                                                                                                                                                                                                                |
| `J04006` | `package-private-type-in-qualified-chain`                                 | a package-private type of another package is a segment of a qualified name                                                                                                                                                                                                                                                                               |
| `J04006` | `service-out-of-reach`                                                    | a `uses` or `provides` names a class that isn't `public`, or a member class of one, also of the module's own package; near miss: a `public` member class of a `public` class                                                                                                                                                                             |
| `J04006` | `implementation-of-another-module-out-of-reach`                           | a `provides` names a package-private class of a module it requires                                                                                                                                                                                                                                                                                       |
| `J04007` | `auxiliary-class-used-from-another-file`                                  | with `-Xlint:auxiliaryclass`, `Helper` of `Y.java` as a field type, a static qualifier, a creation and `p.Helper` in `U.java`                                                                                                                                                                                                                            |
| `J04007` | `used-in-its-own-file-or-own-file-named`                                  | near miss: a class named for its file used elsewhere, and an auxiliary class used in its own file                                                                                                                                                                                                                                                        |
| `J04007` | `auxiliary-annotation-used-from-another-file`                             | with `-Xlint:auxiliaryclass`, `@Marker` of `Y.java` on a method parameter and a field, `@Valued("x")` on a method, `@p.Marker`, and `@Marker` on a `package-info.java` package declaration                                                                                                                                                               |
| `J04007` | `auxiliary-class-qualifying-a-nested-class`                               | `Helper.Inner` as a field type, in a creation and as `@Helper.Tag`                                                                                                                                                                                                                                                                                       |
| `J04007` | `type-parameter-named-like-an-auxiliary-class`                            | near miss: class, method and record type parameters named `Input` and `Item`, as two auxiliary classes are, used in signatures                                                                                                                                                                                                                           |
| `J04007` | `auxiliary-class-in-a-later-class-header`                                 | a supertype's type arguments, a bound, and a nested class's annotation and supertypes after its outer class named them                                                                                                                                                                                                                                   |
| `J04007` | `auxiliary-class-in-the-first-class-header`                               | the first class's annotation and raw supertypes, which javac warns on only when the auxiliary class's file comes first, left out                                                                                                                                                                                                                         |
| `J04007` | `auxiliary-class-imported-from-another-compilation`                       | with `-Xlint:auxiliaryclass`, `import p.Helper.Inner;` and `import p.Helper.*;` of a `Helper` another build module declares, and the first class's raw supertype from that module                                                                                                                                                                        |
| `J04007` | `auxiliary-class-imported-in-its-compilation`                             | near miss: the same imports of a `Helper` of the same compilation, which javac warns on only when the auxiliary class's file comes first, left out                                                                                                                                                                                                       |
| `J04007` | `annotation-in-its-own-file-or-own-file-named`                            | near miss: an annotation interface named for its file used on a class and a parameter, and an auxiliary one used in its own file                                                                                                                                                                                                                         |
| `J04007` | `auxiliary-class-in-permits-clause`                                       | at release 17 with `-Xlint:auxiliaryclass`, a sealed class's `permits` clause naming an auxiliary class of another file reports `J04007` and counts as an earlier naming for a later class's header                                                                                                                                                      |
| `J04007` | `auxiliary-class-in-permits-clause-below-17`                              | near miss: at release 16 with `-Xlint:auxiliaryclass`, an unread `permits` clause naming an auxiliary class reports no `J04007` and does not count as an earlier naming for a later class's header                                                                                                                                                       |
| `J04008` | `package-private-implementation`                                          | a module provides a service with a package-private class that has a public constructor                                                                                                                                                                                                                                                                   |
| `J04008` | `member-class-implementation`                                             | the implementation is a static member class that isn't `public`                                                                                                                                                                                                                                                                                          |
| `J04008` | `package-private-class-with-provider-method`                              | a package-private implementation declares a `public static provider` method                                                                                                                                                                                                                                                                              |
| `J04008` | `implementation-of-another-module`                                        | near miss: a package-private class of another module is `J04006`                                                                                                                                                                                                                                                                                         |
| `J04009` | `module-path-module-not-added`                                            | an unnamed-module field names a type of a module-path module no `--add-modules` names                                                                                                                                                                                                                                                                    |
| `J04009` | `module-path-module-added`                                                | near miss: `--add-modules` names the module, which exports the package                                                                                                                                                                                                                                                                                   |
| `J04009` | `module-required-by-added-module`                                         | near miss: the module is required by a module-path module `--add-modules` names                                                                                                                                                                                                                                                                          |
| `J04009` | `platform-module-not-read`                                                | with `--limit-modules java.base`, an unnamed-module import, star import, and class literal name `java.sql.Connection`                                                                                                                                                                                                                                    |
| `J04009` | `incubator-module-not-read`                                               | at `source: 27`, an unnamed-module import names `jdk.incubator.vector.IntVector` from an incubator module marked `DO_NOT_RESOLVE_BY_DEFAULT`                                                                                                                                                                                                             |
| `J04009` | `incubator-module-not-read-at-release`                                    | at `release: 21`, an unnamed-module import names `jdk.incubator.vector.IntVector`, whose `ct.sym` descriptor at that release marks the module `DO_NOT_RESOLVE_BY_DEFAULT`                                                                                                                                                                                |
| `J04009` | `incubator-module-resolved-at-release-27`                                 | near miss: at `release: 27`, whose `ct.sym` descriptor of `jdk.incubator.vector` carries no `ModuleResolution` attribute, the unnamed module reads the module the import names                                                                                                                                                                           |
| `J04009` | `platform-module-not-read-at-release`                                     | at `release: 10`, an unnamed-module import names `javax.xml.bind.JAXBContext` of `java.xml.bind`, a `java.*` module `java.se` doesn't require, which that release's descriptors hold and its default roots leave out                                                                                                                                     |
| `J04009` | `platform-module-added-at-release`                                        | near miss: at `release: 10`, `--add-modules java.xml.bind` adds the module the import names                                                                                                                                                                                                                                                              |
| `J04010` | `package-not-exported`                                                    | `--add-modules` names a module-path module that exports nothing, and an unnamed-module field names its type                                                                                                                                                                                                                                              |
| `J04010` | `package-exported-to-another-module`                                      | an unnamed-module import names a type whose package its module exports only to another module                                                                                                                                                                                                                                                            |
| `J04010` | `package-exported-to-all`                                                 | near miss: an import and a qualified name of a type whose package is exported to all modules                                                                                                                                                                                                                                                             |
| `J04010` | `package-exported-by-add-exports`                                         | near miss: `--add-exports api/api=ALL-UNNAMED` exports the package to the unnamed module                                                                                                                                                                                                                                                                 |
| `J04010` | `platform-package-not-exported`                                           | at `source: 27`, unnamed-module single-type, package-star, and static-star imports, a qualified annotation, a class literal, a static method call, a static field read, and a method reference name unexported `java.base` packages                                                                                                                      |
| `J04010` | `platform-package-exported-by-add-exports`                                | near miss: at `source: 27`, `--add-exports java.base/sun.nio.ch=ALL-UNNAMED` exports `sun.nio.ch` to the unnamed module                                                                                                                                                                                                                                  |
| `J04011` | `member-through-class-of-unread-module`                                   | `impl` requires `apib` alone and calls a method and reads a field of the `api1.Api` that `api2.Api.get()` returns, from `apia`                                                                                                                                                                                                                           |
| `J04011` | `member-through-class-of-unread-jdk-module`                               | `impl` calls `close()` on the `java.sql.Connection` a method of `apib` returns, without requiring `java.sql`                                                                                                                                                                                                                                             |
| `J04011` | `member-through-class-of-read-module`                                     | near miss: `apib` requires `apia` transitively, so `impl` reads it                                                                                                                                                                                                                                                                                       |
| `J04011` | `member-of-a-value-with-an-erroneous-type`                                | near miss: a field and a method the module declares have a class of an unread module as their type, and members are reached through them                                                                                                                                                                                                                 |
| `J04011` | `member-of-a-value-beside-an-erroneous-type`                              | a member is reached through a value a read module's method returns, beside a field of the module with the same class as its type                                                                                                                                                                                                                         |
| `J04002` | `member-through-class-of-unexported-package`                              | `impl` calls `run()` on a class of a package `apib` doesn't export, which a method of `apib` returns                                                                                                                                                                                                                                                     |
| `J04002` | `member-through-class-of-package-exported-to-another-module-from-unnamed` | with `--add-modules lib`, the unnamed module calls `m()` on the `hid.internal.H` that module-path module `lib`'s method returns, whose package `hid` exports to `lib` alone                                                                                                                                                                              |
| `J04002` | `member-through-class-of-unexported-package-in-field-initializer`         | an instance and a static field initializer of `impl` call `size()` on a class of a package `apib` doesn't export, which a method of `apib` returns                                                                                                                                                                                                       |
| `J04003` | `star-import-of-package-two-modules-hold`                                 | near miss: modules `a` and `b` both hold `p`; `c`, reading `b` alone, and `d`, reading `a` alone, each star-import `p`                                                                                                                                                                                                                                   |
| `J04003` | `owner-read-by-add-reads`                                                 | near miss: `--add-reads b=a` makes `b`, which doesn't require `a`, read the module its import names                                                                                                                                                                                                                                                      |
| `J04003` | `all-unnamed-unresolved-system-module`                                    | `--add-reads app=ALL-UNNAMED` leaves `java.sql` unresolved when `app` has no dependencies                                                                                                                                                                                                                                                                |
| `J04003` | `all-unnamed-resolved-system-module`                                      | `--add-modules java.sql` lets `app` read `java.sql` through its `ALL-UNNAMED` edge                                                                                                                                                                                                                                                                       |
| `J04003` | `add-reads-of-another-module`                                             | `--add-reads b=c` makes `b` read `c`, not `a`, which owns the type its import names                                                                                                                                                                                                                                                                      |
| `J04003` | `source-compiled-into-patched-module`                                     | at `source: 27`, a source beside one patched into `java.base` compiles into `java.base`, which doesn't read `java.sql`, and names `java.sql.Connection`                                                                                                                                                                                                  |
| `J04010` | `source-compiled-into-patched-module`                                     | near miss: at `source: 27`, a source beside one patched into `java.base` compiles into `java.base` and names its own `sun.nio.ch.DirectBuffer`                                                                                                                                                                                                           |
| `J04010` | `source-compiled-into-patched-module-with-add-exports`                    | near miss: the same, with `--add-exports java.base/sun.nio.ch=ALL-UNNAMED`, which reaches no source of the compilation                                                                                                                                                                                                                                   |
| `J04010` | `type-patched-by-another-compilation`                                     | near miss: at `source: 27`, build module `:lib` patches a public class into `java.base`'s unexported `sun.nio.ch`, and `:app`, compiled apart in the unnamed module with `:lib` on its class path, imports it                                                                                                                                            |
| `J04010` | `package-name-obscured-by-a-variable`                                     | near miss: at `source: 27`, a method reference and a call through `sun.nio.ch.DirectBuffer`, where a parameter named `sun` obscures the package (JLS 6.4.2)                                                                                                                                                                                              |
| `J04010` | `source-below-java-9`                                                     | near miss: at `source: 8`, below the module system's gate, an unnamed-module import of `jdk.internal.misc.Unsafe`                                                                                                                                                                                                                                        |
| `J04010` | `source-at-java-9`                                                        | at `source: 9`, the gate's level, the same import                                                                                                                                                                                                                                                                                                        |
| `J04012` | `unexported-jdk-class-named-by-class-path-signature`                      | at `source: 27`, the unnamed module calls `address()` on the `sun.nio.ch.DirectBuffer` that a class-path method returns, at the call's `(`                                                                                                                                                                                                               |
| `J04012` | `unread-jdk-class-named-by-class-path-signature`                          | at `source: 27`, the unnamed module calls `length()` on the `jdk.incubator.vector.IntVector` that a class-path method returns, at the call's `(`                                                                                                                                                                                                         |
| `J04012` | `class-path-signature-class-visible`                                      | near miss: both build modules pass `--add-exports java.base/sun.nio.ch=ALL-UNNAMED`, so the unnamed module sees the class the class-path signature names                                                                                                                                                                                                 |
| `J04002` | `member-through-class-of-package-a-patch-archive-adds`                    | at `source: 27`, with `--add-exports java.base/sun.nio.ch=ALL-UNNAMED`, the unnamed module calls `m()` and reads `size` on the `newpkg.Extra` that a patch archive's `sun.nio.ch.Added` returns, where the archive adds `newpkg` to `java.base` without exporting it                                                                                     |
| `J04002` | `member-through-class-of-package-a-patch-archive-adds-exported`           | near miss: the options also export `newpkg` to the unnamed module                                                                                                                                                                                                                                                                                        |
| `J04002` | `member-through-a-local-of-a-module-path-signature-from-unnamed`          | with `--add-modules lib`, the unnamed module calls `m()` through a local that module-path module `lib`'s signature initializes with an `hid.internal.H`                                                                                                                                                                                                  |
| `J04002` | `package-a-patch-archive-adds-to-a-module-read`                           | at `source: 27`, module `m` imports a type of `newpkg`, which a patch archive adds to `java.base` without exporting it                                                                                                                                                                                                                                   |
| `J04002` | `package-a-patch-archive-adds-exported-by-add-exports`                    | near miss: `--add-exports java.base/newpkg=m` exports the patched package to `m`                                                                                                                                                                                                                                                                         |
| `J04002` | `qualified-service-of-package-not-exported`                               | module `m`'s `uses` names `sun.nio.ch.DirectBuffer` by its qualified name                                                                                                                                                                                                                                                                                |
| `J04002` | `module-path-owner-read-by-add-reads-exports-not-the-package`             | `--add-reads app=api` makes `app` read module-path module `api`, which exports `api` and not the `secret` package its import names                                                                                                                                                                                                                       |
| `J04003` | `owner-on-module-path-past-a-plain-requires`                              | `app` requires module-path module `mid`, whose plain `requires api` doesn't make `app` read `api`, and imports a type of `api`                                                                                                                                                                                                                           |
| `J04003` | `qualified-service-of-module-not-read`                                    | module `m` reads `java.base` alone, and each of its `uses` and `provides` directives names a `java.sql` type by its qualified name                                                                                                                                                                                                                       |
| `J04003` | `qualified-service-of-module-read`                                        | near miss: `m` requires `java.sql`, so the qualified service names are visible                                                                                                                                                                                                                                                                           |
| `J04003` | `service-named-by-its-import-alone`                                       | a `module-info.java` imports `java.sql.Driver`, which its module doesn't read, and its `uses` names it by its simple name, so only the import reports                                                                                                                                                                                                    |
| `J04002` | `package-exported-only-by-a-test-descriptor`                              | module `b` calls a method on a type of `a.internal`, a main package of `a` that only the descriptor of `a`'s test compilation exports (REQ-2856)                                                                                                                                                                                                         |
| `J04002` | `main-package-from-a-test-source-of-the-module`                           | near miss: a test source of `a`, compiled against `a`'s test descriptor, names a type of a main package neither descriptor exports (REQ-2856)                                                                                                                                                                                                            |
| `J04002` | `package-exported-by-add-exports-to-a-named-module`                       | near miss: `--add-exports mod.a/internal=mod.b` exports the package to the named module that imports it                                                                                                                                                                                                                                                  |
| `J04003` | `owner-module-required-by-own-test-descriptor`                            | near miss: a test source of `a` names a type of module `tool`, which only `a`'s test descriptor requires (REQ-2856)                                                                                                                                                                                                                                      |
| `J04003` | `carried-module-outside-limit-modules`                                    | `--limit-modules` hides the owner, which a required module requires transitively                                                                                                                                                                                                                                                                         |
| `J04003` | `carried-module-within-limit-modules`                                     | near miss: the limit's closure holds the owner that a required module requires transitively                                                                                                                                                                                                                                                              |
| `J04003` | `add-reads-target-requires-the-owner`                                     | the target of an `--add-reads` requires the owner without `transitive`, so the module doesn't read it                                                                                                                                                                                                                                                    |
| `J04003` | `add-reads-target-required-by-another-module`                             | near miss: another compiled module requires the target of an `--add-reads`, which resolves it                                                                                                                                                                                                                                                            |
| `J04009` | `star-import-of-module-path-package-not-read`                             | the unnamed module star-imports `p`, which only unresolved module-path module `lib` holds                                                                                                                                                                                                                                                                |
| `J04009` | `star-import-of-package-the-class-path-holds`                             | near miss: a class-path JAR also holds `p`, so the star import names the unnamed module's own package                                                                                                                                                                                                                                                    |
| `J04009` | `star-import-of-package-the-unnamed-module-declares`                      | near miss: the compilation's own sources declare `p`, so the star import names the unnamed module's own package                                                                                                                                                                                                                                          |
| `J04009` | `module-required-by-added-module-outside-limit-modules`                   | `--limit-modules` hides the owner, which a module `--add-modules` names requires                                                                                                                                                                                                                                                                         |
| `J04009` | `platform-module-within-limit-modules`                                    | near miss: the closure of `--limit-modules` holds the owner                                                                                                                                                                                                                                                                                              |
| `J04009` | `platform-module-outside-limit-modules-of-an-automatic-module`            | `--limit-modules` hides the owner, and the module `--add-modules` names is automatic                                                                                                                                                                                                                                                                     |
| `J04009` | `java-base-not-named-by-limit-modules`                                    | near miss: `--limit-modules` names another module than `java.base`, which is always resolved                                                                                                                                                                                                                                                             |
| `J04010` | `package-a-patch-archive-adds-to-a-module`                                | at `source: 27`, the unnamed module imports, star-imports and names by its qualified name a type of `newpkg`, which a patch archive adds to `java.base` without exporting it                                                                                                                                                                             |
| `J04010` | `package-a-patch-archive-adds-exported-by-add-exports`                    | near miss: `--add-exports java.base/newpkg=ALL-UNNAMED` exports the patched package to the unnamed module                                                                                                                                                                                                                                                |
| `J04010` | `star-import-of-package-the-unnamed-module-declares`                      | near miss: the unnamed module's own sources declare `sun.nio.ch`, so `import sun.nio.ch.*` names its own package                                                                                                                                                                                                                                         |
| `J04012` | `class-path-signature-class-read-through-a-local`                         | at `source: 27`, a local takes the `sun.nio.ch.DirectBuffer` a class-path method returns: `J04012` at the call's `(`, and nothing at the member the local's `address()` reaches                                                                                                                                                                          |
| `J04012` | `class-path-field-signature-class-not-visible`                            | at `source: 27`, the unnamed module calls `address()` on a class-path field whose type is `sun.nio.ch.DirectBuffer`, at the `.` of `.address`                                                                                                                                                                                                            |
| `J04012` | `class-path-field-signature-class-checked-against-its-context`            | at `source: 27`, the unnamed module assigns a class-path field whose type is `sun.nio.ch.DirectBuffer` to an `Object` local, at the field read's own `.`                                                                                                                                                                                                 |
| `J04012` | `class-path-signature-class-reported-once-per-class`                      | at `source: 27`, two class-path methods return `sun.nio.ch.DirectBuffer`; only the first call reports                                                                                                                                                                                                                                                    |

## Failure paths

| Code     | Recovery                                                                                                                                                                                       | `quickfix` code action                                       |
| -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| `J04001` | resolve to the found symbol without poisoning; keep the binding for hover and navigation                                                                                                       | widen visibility, add an accessor, or move the reference     |
| `J04002` | resolve to the symbol and continue treating the type as known                                                                                                                                  | add `exports` to `module-info.java`                          |
| `J04003` | report at the import or qualified reference; remaining resolution continues                                                                                                                    | add `requires` to `module-info.java`                         |
| `J04004` | resolve the member, keep the binding                                                                                                                                                           | widen the enclosing type or route through an accessible type |
| `J04005` | bind the import to `ImportTarget::Type(tid)` (whose `type_decl` degrades to `DeclProviderRef::error`) so downstream uses do not cascade into unresolved-reference errors; never abort indexing | replace or fix the corrupt dependency                        |
| `J04006` | resolve to the found type without poisoning; further member access keeps working                                                                                                               | widen the type or reference it from its package              |
| `J04007` | report and keep the resolved type                                                                                                                                                              | move the class to its own file                               |
| `J04008` | report on the service implementation name; remaining directives still check                                                                                                                    | make the implementation `public`                             |
| `J04009` | report on the type reference; remaining analysis continues                                                                                                                                     | pass `--add-modules`                                         |
| `J04010` | report on the type reference; remaining analysis continues                                                                                                                                     | export the package or pass `--add-exports`                   |
| `J04011` | report on the member selection; member type still resolves                                                                                                                                     | add `requires` or `--add-reads`                              |
| `J04012` | report once per class at the call or field read; the expression keeps its type                                                                                                                 | pass `--add-modules` or `--add-exports ...=ALL-UNNAMED`      |

- **Conservative visibility approximations**: Both source and bytecode
  owners are checked for Java `J04001` and `J04004`, and cross-package
  `protected` access for Java non-constructor members enforces the
  subclass rule (`REQ-6898`). To avoid false positives, `protected`
  constructors (whose creation form decides access per JLS §6.6.2.2) in
  `J04001` and `protected`/`internal` enclosing types in `J04004` are
  treated as visible by `visible_by_origin`.
