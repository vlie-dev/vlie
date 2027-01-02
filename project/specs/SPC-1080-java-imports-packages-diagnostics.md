---
id: SPC-1080
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-4250,
    REQ-4251,
    REQ-4252,
    REQ-4254,
    REQ-4255,
    REQ-4256,
    REQ-6804,
    REQ-6805,
  ]
---

# Java import and package diagnostics (theme 03)

## Status

| Field                         | Value                                                                                                                 |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **6** descriptors (**6** `Error`, **0** `Warning`): `J03001`–`J03003`, `J03005`–`J03007`                              |
| Unassigned sequence holes     | `J03004` (`javac` accepts two single-static imports of one name and reports ambiguity at the use site under `J06003`) |
| Emitting crates               | `vlie-name-resolution` (`import_map.rs`)                                                                              |

All 6 descriptors in theme `03` have `Counterpart::Javac` mappings in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`, requirements in
force, and gold fixtures under
`tests/diagnostics/java/03-imports-and-packages/`.

## Scope

Theme `03` covers Java import-list and package-reference errors: imports
naming a nonexistent type, member, or package, duplicate single imports
colliding on a simple name, imports clashing with a top-level type
declared in the same file, non-canonical import spellings, and static
imports targeting a non-type. It defines 6 implemented codes
(`J03001`–`J03003`, `J03005`–`J03007`); `J03004` is permanently
unassigned. The whole-catalog contract lives in `SPC-1000`.

## Boundary

- **Import-map model by-products**: Every code is emitted while
  `build_file_import_map`
  (`crates/frontend/vlie-declaration-resolution/src/import_map.rs`)
  builds `FileImportMap` for the `file_import_map` Salsa query, and
  surfaced through `resolution_diagnostics`. Import diagnostics are
  emitted during `build_file_import_map` rather than in a separate
  post-map analysis so imports are never resolved twice (`REQ-2905`),
  and recording failures into `FileImportMap::diagnostics` allows the
  remaining imports and all body resolution to continue. Every import
  check queries both workspace source and the classpath/module stub
  index so library imports do not produce false `J03001`/`J03002`
  errors, which also means import diagnostic accuracy depends on a
  complete project model.
- Final diagnostics suppress `J03001`, `J03002`, and `J03006` when the
  classpath has yet to load or the compilation view is marked
  classpath-incomplete. The latter covers catch-all files,
  convention-detected Maven or Gradle sources in workspaces with no
  loadable synced model, and synced compilation views whose model is
  incomplete, while complete sibling compilation views of the same file
  retain full diagnostics (`SPC-0150`).
- **Duplicate source-type imports**: A Java single-type import matching
  multiple duplicate source types emits no theme `03` diagnostic and
  binds to the first match in index order, because `J05001`
  (`DuplicateClass`, theme `05`) already flags the cross-file duplicate
  at the declarations and reporting at the import would cascade.
- `build_file_import_map` pairs each `ImportItem` with its index in
  `ItemTree::imports`. It reads `import_spans` through `LazyImportSpans`
  only to report a diagnostic (`SPC-0710`). A valid import map can use a
  persisted tree without parsing the file.
- **Java-only package/static checks**: `J03002` and `J03006` apply to
  Java only; a Kotlin `p.*` import can bring in top-level functions and
  properties, so an empty type set does not prove a Kotlin package
  absent.
- **Related themes**: An indexed but unreadable class file reports
  `J04005` (theme `04`) or `J06009` (theme `06`), not `J03001`.
  Ambiguous references caused by two single-static imports report
  `J06003` (theme `06`). Unused imports report `J50001` (theme `50`).
- **Severities**: All 6 codes have default severity `Error`.

## Behaviour

### J03001 UnresolvedImport

`resolve_import_path` finds no entry for the target type or static
member in the workspace or classpath stub index, so the path resolves to
`ImportTarget::Unresolved` (`REQ-4250`). A single-static import also
reports `J03001` when the resolved owner declares or inherits only
instance fields or methods of the specified name. For an on-demand
import (`import Owner.Missing.*;`) whose shorter prefix names a type,
the missing member type also reports `J03001` rather than `J03002`.
javac ref: `compiler.err.cant.resolve.location`,
`compiler.err.cant.resolve.location[variable]`,
`compiler.err.doesnt.exist`. Message:
`"Cannot resolve import '{0}'. Check the name and spelling, add the dependency that provides it, or remove the import."`,
where `{0}` is the dotted import path.

A static import finds only the members that every class of the importing
package can use (JLS §7.5.3, §7.5.4, javac's `Check.importAccessible`):
never a private one, and a package-private or protected one only from
the same package, whatever a class in the file inherits. A single-static
import that finds no other member of the name reports `J03001`, and a
use of a name that no static import binds is unresolved.

### J03002 PackageDoesNotExist

While registering an on-demand (`p.*`) import,
`vlie_def::package_exists` finds no type declared in `p` or any
subpackage in workspace source or on the classpath, and `p` does not
resolve to an owner type (`REQ-4251`). An on-demand import from a
top-level class the file can't use reports it too, because javac reads
the name of such a class as a package. javac ref:
`compiler.err.doesnt.exist`. Message:
`"Package '{0}' does not exist. Add the dependency that provides it, or correct the package name."`,
where `{0}` is the package name.

### J03003 DuplicateSingleTypeImport

`build_file_import_map` keys explicit single-type imports by simple
name; a second, distinct canonical target under an occupied key fires
(`REQ-4252`). A single-static import bringing in a member type under a
name a single-type import already binds clashes the same way, and so
does a single-type import after such a static import; both report at the
later import, while two single-static imports of one name never clash
(whether fields, methods, or member types) because each use resolves
among them (JLS §7.5.3, §6.4.1). Where the import also clashes with a
type of the file (`J03007`), javac reports this fault alone. javac ref:
`compiler.err.already.defined.single.import`,
`compiler.err.already.defined.static.single.import`. Message:
`"The simple name '{0}' is already imported from another type. Remove one import, or fully qualify one of the uses."`,
where `{0}` is the simple name.

### J03005 ImportRequiresCanonical

When the plain `package.Type` split fails, `imported_class` splits the
path into package, shortest top-level type prefix, and nested segments
through `resolve_nested_type_in`, which walks the enclosing type and its
transitive supertypes. A member type that the named subclass can't
inherit is inaccessible (`J04006`), and one that two supertypes declare
is ambiguous (`J06003`). A segment reached through a subtype that
inherits rather than declares it yields `NestedLookup::Inherited`, whose
declaring supertype roots the canonical name (`REQ-4254`). It fires
whenever the type found is not declared directly in the qualifying
type—for both source and classpath types, so
`import java.util.HashMap.Entry;` reports `java.util.Map.Entry`. javac
ref: `compiler.err.import.requires.canonical`. Message:
`"Imports must use the canonical name. Import this type by its canonical fully-qualified name, '{0}'."`,
where `{0}` is the canonical FQN.

Type-import-on-demand and static-import owner paths check canonicality
the same way (`Check.checkCanonical`), so
`import java.util.HashMap.Entry.*;` and
`import static java.util.HashMap.Entry.comparingByKey;` fire too, while
`import static java.util.HashMap.*;` (whose owner is canonical) does not
(`REQ-6804`).

Because javac resolves a file's imports in `TypeEnter.ImportsPhase`
before `HierarchyPhase` resolves supertypes of classes declared in that
file, a member type reachable only through supertypes of a class in the
same importing file is not found and reports `J03001`
(`compiler.err.cant.resolve.location`), binding nothing (`REQ-6805`); an
on-demand import whose owner fails that way while a shorter prefix names
a type likewise reports `J03001` rather than `J03002`. Across different
source files, Vlie treats every other file as completed first, matching
a javac invocation that lists the supertype's file first.

### J03006 StaticImportNotFromClassOrInterface

For `import static p.*`, `resolve_type_path` does not resolve the owner
to a type while `vlie_def::package_exists` reports it is a package
(`REQ-4255`). A star import whose path is neither a type nor a package
reports `J03001` instead. A single-static import whose owner resolves to
a non-type (such as `import static java.lang.System.out.println;`, whose
owner is a field) reports `J03006` at the import in place of `J03001`,
and one whose owner goes through a class the file can't use reports it
beside `J04006`, which names that class. An import that isn't static is
no such import, and neither is one whose name recovery couldn't read
(`import static p.;`), which binds nothing and reports its syntax error
alone. A syntax error elsewhere in the file, one in an import before it
included, changes nothing. javac ref:
`compiler.err.static.imp.only.classes.and.interfaces`,
`compiler.err.cant.resolve.location`,
`compiler.err.cant.resolve.location[variable]`,
`compiler.err.cant.resolve`, `compiler.err.cant.resolve[variable]`,
`compiler.err.doesnt.exist`. Message:
`"Static imports may only reference classes and interfaces, and '{0}' names neither. Use a regular import, or static-import from a type."`,
where `{0}` is the owner.

### J03007 ImportClashesWithTypeInFile

A single-type import, or a single-static import of a member type, whose
simple name matches a top-level type declared in the same file, and that
names a different type, fires at the import (`REQ-4256`, JLS §7.5.1).
javac ref: `compiler.err.already.defined.this.unit`. Message:
`"This file declares its own type '{0}', so a different '{0}' cannot be imported. Remove the import, or rename one of the types."`,
where `{0}` is the simple name.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                | What the fixture shows                                                                                                                                                                                                                                   |
| -------- | -------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J03001` | `missing-type-in-jdk-package`                            | a single-type import names a type its JDK package lacks                                                                                                                                                                                                  |
| `J03001` | `missing-type-in-source-package`                         | a single-type import names a type its source package lacks                                                                                                                                                                                               |
| `J03001` | `missing-package`                                        | a single-type import names a package that doesn't exist                                                                                                                                                                                                  |
| `J03001` | `instance-only-member`                                   | a single-static import names a method declared only as an instance member                                                                                                                                                                                |
| `J03001` | `inaccessible-static-member`                             | a single-static import names a package-private or protected static member of a class in another package; a use of the name is unresolved, except where the class inherits the member                                                                     |
| `J03001` | `static-member-of-the-same-package`                      | near miss: single-static imports and one on demand bring in package-private and protected static members of a class in the same package                                                                                                                  |
| `J03002` | `missing-package`                                        | an on-demand import names a package that doesn't exist                                                                                                                                                                                                   |
| `J03002` | `existing-jdk-package`                                   | near miss: an on-demand import names a JDK package                                                                                                                                                                                                       |
| `J03002` | `existing-source-package`                                | near miss: an on-demand import names a source package                                                                                                                                                                                                    |
| `J03002` | `package-private-class-as-a-package`                     | `import a.Top.*;` with `Top` package-private in package `a`, whose name javac reads as a package                                                                                                                                                         |
| `J03003` | `two-source-types`                                       | two single-type imports bind one simple name to two source types                                                                                                                                                                                         |
| `J03003` | `two-jdk-types`                                          | two single-type imports bind one simple name to two JDK types                                                                                                                                                                                            |
| `J03003` | `same-type-imported-twice`                               | near miss: two single-type imports name the same type                                                                                                                                                                                                    |
| `J03003` | `static-import-of-a-type-a-single-type-import-binds`     | a single-static import of a member type reuses a name a single-type import binds                                                                                                                                                                         |
| `J03003` | `single-type-import-of-a-type-a-static-import-binds`     | a single-type import reuses a name a single-static import of a member type binds                                                                                                                                                                         |
| `J03003` | `two-single-static-imports-of-one-field-name`            | near miss: two single-static imports name fields of one name                                                                                                                                                                                             |
| `J03003` | `two-single-static-imports-of-one-method-name`           | near miss: two single-static imports name methods of one name                                                                                                                                                                                            |
| `J03003` | `two-single-static-imports-of-one-member-type-name`      | near miss: two single-static imports name member types of one name                                                                                                                                                                                       |
| `J03006` | `static-on-demand-from-jdk-package`                      | a static on-demand import names a JDK package                                                                                                                                                                                                            |
| `J03006` | `static-on-demand-from-source-package`                   | a static on-demand import names a source package                                                                                                                                                                                                         |
| `J03006` | `single-static-import-from-type`                         | near miss: a single-static import names a member of a JDK type                                                                                                                                                                                           |
| `J03006` | `single-static-import-from-a-member`                     | `import static java.lang.System.out.println;`, whose owner is a field                                                                                                                                                                                    |
| `J03006` | `single-static-import-from-a-hidden-class`               | `import static a.Top.count;` with `Top` package-private in package `a`, reported beside `J04006`                                                                                                                                                         |
| `J03005` | `member-type-inherited-from-class-file-supertype`        | `import java.util.HashMap.Entry;`, which `Map` declares                                                                                                                                                                                                  |
| `J03005` | `member-type-inherited-from-source-supertype`            | a member type imported through a subclass declared in another source file                                                                                                                                                                                |
| `J03005` | `on-demand-import-through-inheriting-type`               | `import java.util.HashMap.Entry.*;`                                                                                                                                                                                                                      |
| `J03005` | `static-import-owner-through-inheriting-type`            | `import static java.util.HashMap.Entry.comparingByKey;`                                                                                                                                                                                                  |
| `J03001` | `member-type-inherited-through-a-class-of-the-same-file` | a member type imported through a class the importing file declares, which only inherits it                                                                                                                                                               |
| `J03001` | `on-demand-import-through-a-class-of-the-same-file`      | an on-demand import whose owner is such a member type                                                                                                                                                                                                    |
| `J03001` | `mutual-static-imports-of-overloads`                     | near miss: two files import each other's overloaded static methods by single-static imports; each import resolves, because the import list compares the overloads' parameters by their written names and so reads no other file's import list (REQ-7933) |
| `J03001` | `type-only-a-test-compilation-exports`                   | module `b` imports a type of `a.testkit`, which only the test compilation of module `a` holds and only its descriptor exports (REQ-2856)                                                                                                                 |
| `J03007` | `import-of-a-type-the-file-declares`                     | `import java.util.List;` in a file declaring `class List`                                                                                                                                                                                                |
| `J03007` | `import-names-another-package-type-than-none-in-file`    | near miss: `import java.util.Map;` in a file declaring no `Map`                                                                                                                                                                                          |

## Failure paths

| Code     | Recovery                                                                                                                                     | `quickfix` code action                       |
| -------- | -------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| `J03001` | the import is recorded as `ImportTarget::Unresolved`; its simple name resolves to `ResolvedName::Error` on use                               | auto-import, add dependency, fix name        |
| `J03002` | the on-demand entry stays as a poison scope; names sought through it resolve to `ResolvedName::Error`                                        | add the dependency or correct the name       |
| `J03003` | the first import binds the simple name; the later one is marked duplicate while keeping its `ImportTarget` for navigation; both FQNs resolve | remove one import or qualify one use         |
| `J03005` | the import binds to the canonical type so uses resolve                                                                                       | rewrite to the canonical name                |
| `J03006` | the static import is dropped (no static on-demand scope)                                                                                     | regular import, or static-import from a type |
| `J03007` | the file's own top-level type declaration wins unqualified lookup; the clashing import keeps its `ImportTarget` for navigation               | remove the import or rename the type         |

Every import diagnostic covers the offending import declaration. Moving
that declaration updates the diagnostic range even when `ItemTree` stays
equal. `J03004` is permanently unassigned.
