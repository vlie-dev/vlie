---
id: SPC-1540
artifact: spec
status: live
revised: 2026-12-31
states:
  [REQ-5701, REQ-5702, REQ-5703, REQ-5704, REQ-5705, REQ-5706, REQ-5707]
---

# Kotlin import and package diagnostics (theme 03)

## Status

| Field                         | Value                                                                        |
| ----------------------------- | ---------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **7** (`6 Error`, `1 Warning`, `0 Information`, `0 Hint`): `K03001`–`K03007` |
| Emitting crate                | `vlie-name-resolution` (`import_map.rs`)                                     |

All 7 descriptors are declared in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs` with
`Counterpart::Kotlinc`: `K03001`–`K03005` and `K03007` use
`LevelRule::Fixed(Severity::Error)`, and `K03006` uses
`LevelRule::Fixed(Severity::Warning)` (`REQ-9200`). Gold fixtures live
under `tests/diagnostics/kotlin/03-imports-and-packages/`.

## Scope

Theme `03` (`imports-and-packages`) covers errors in a Kotlin file's
`import` directives: unresolved targets, importing a bare package,
importing a callable from a non-`object` class, on-demand imports from
an `object`, conflicting explicit imports under one simple name,
operator renames on import, and ambiguous source imports. The
whole-catalog contract lives in `SPC-1500`.

## Boundary

- Every code is a model by-product of building `file_import_map`
  (`crates/frontend/vlie-declaration-resolution/src/import_map.rs`),
  recorded in `FileImportMap.diagnostics` and surfaced by
  `resolution_diagnostics`: `K03001`–`K03003`, `K03005`, and `K03007`
  are emitted in `resolve_kotlin_named_import`, `K03006` is checked per
  named Kotlin import by `operator_renamed_on_import` when
  `vlie_salsa::check_enabled` enables it (`REQ-3915`), and `K03004` is
  emitted in the `ImportItem::Star` arm of `file_import_map`. Resolving
  every directive once catches unused bad imports and avoids repeating
  one error at each use. When an import produces a diagnostic, the map
  reads the directive's current range by index from `import_spans`
  (`SPC-0710`). Moving that directive updates the diagnostic even when
  `item_tree` backdates. A body edit that leaves the imports and their
  locations unchanged preserves the map.
- Other Kotlin diagnostics emitted during `file_import_map` belong to
  their subject themes: imports of inaccessible top-level declarations,
  members of objects and Java static members, imports through an
  inaccessible class, and star imports of one report `K04002` (theme
  `04`), and corrupt or missing-dependency classpath imports report
  `K06013` and `K06014` (theme `06`).
- `K03007` is specific to Kotlin and has no Java counterpart because
  Java's cross-file `J05001` (`DuplicateClass`) flags duplicate
  top-level declarations (and Java reports on-demand or inherited type
  ambiguity at the use site as `J06003`). In Kotlin, `K05002`
  (`SPC-1560`) flags colliding top-level classifiers at their
  declarations across files of a package, while `K03007` additionally
  reports ambiguity at any named import directive that resolves to two
  or more source `TypeId`s under the same package and name.

## Behaviour

`K03001`–`K03005` and `K03007` have `Error` severity in `kind.rs`;
`K03006` has `Warning` severity (configurable, gated by
`vlie_salsa::check_enabled`). All seven are emitted by
`vlie-name-resolution` during `file_import_map`.

### K03001 UnresolvedImport

- **Trigger**: In `resolve_kotlin_named_import`, a named import matches
  no workspace source type, no classpath type, no member of a resolved
  owner type, no top-level source or classpath package facade member,
  and no existing package (`REQ-5701`). A name of one segment is looked
  up in the root package the same way, functions, properties and
  typealiases included.
- Imports of `kotlin.reflect.KFunctionN` and
  `kotlin.reflect.KSuspendFunctionN` resolve to classpath types when the
  compilation sees the synthesized built-ins for that arity (`SPC-0530`,
  `SPC-0740`).
- **Message**:
  `"Unresolved import '{0}': the target is not on the classpath or in the project. Check the spelling, add the dependency, or remove the import."`
- **Compiler ref**: `kotlinc` `UNRESOLVED_IMPORT`.

### K03002 PackageCannotBeImported

- **Trigger**: In `resolve_kotlin_named_import`, a named import matches
  no type or member, and `package_exists_for` confirms that the full
  dotted path names an existing package (`REQ-5702`).
- **Message**:
  `"Packages cannot be imported. Import a specific member with '.Name', or use an on-demand import with '.*'."`
- **Compiler ref**: `kotlinc` `PACKAGE_CANNOT_BE_IMPORTED`.

### K03003 CannotBeImported

- **Trigger**: A named import finds functions or properties of a class
  that is neither an `object` nor a `companion object`, and finds no
  importable static member, enum entry, nested type, or type alias of
  that name (`REQ-5703`). When the name matches both static and instance
  members of a Java class, the import binds only the static members.
- **Message**:
  `"Cannot import '{0}'. Functions and properties can only be imported from packages or objects. Import from a companion object or the enclosing object instead."`
- **Compiler ref**: `kotlinc` `CANNOT_BE_IMPORTED`.

### K03004 CannotAllUnderImportFromSingleton

- **Trigger**: In `file_import_map`, a Kotlin `ImportItem::Star`
  resolves to an `object` or companion object, nested ones and a
  typealias of one included, or to an enum entry (`REQ-5704`).
- **Message**:
  `"Cannot import on demand from object '{0}'. Import its members individually."`
- **Compiler ref**: `kotlinc` `CANNOT_ALL_UNDER_IMPORT_FROM_SINGLETON`.

### K03005 ConflictingImport

- **Trigger**: In `resolve_kotlin_named_import`, a resolved class or
  typealias, a nested one included, binds to a simple-name key (`alias`
  or final segment) whose slot in `explicit` already holds a different
  class or typealias (`names_another_classifier`, `REQ-5705`). Emitted
  at the later directive. A use of the name is not reported again as
  `K06008`.
- **Message**:
  `"Conflicting import: the name '{0}' is imported more than once. Alias one import with 'as', e.g. 'import java.sql.Date as SqlDate'."`
- **Compiler ref**: `kotlinc` `CONFLICTING_IMPORT`.

### K03006 OperatorRenamedOnImport

- **Trigger**: In `file_import_map` (`operator_renamed_on_import`, gated
  on `vlie_salsa::check_enabled`), an `import ... as ...` directive has
  a final path segment and an alias that are both recognized
  operator-convention names (`is_operator_name`) and differ from each
  other, and the import binds a function that is an operator
  (`REQ-5706`).
- **Level**: `Warning` (`REQ-9200`, configurable; counts its own check
  executions when enabled, `REQ-3915`).
- **Message**:
  `"An operator function cannot be renamed to a different operator on import. Remove the 'as' alias, or use a non-operator name."`
- **Compiler ref**: `kotlinc` `OPERATOR_RENAMED_ON_IMPORT`.

### K03007 AmbiguousImport

- **Trigger**: In `resolve_kotlin_named_import`,
  `ScopedTypeIndex::lookup` returns two or more source `TypeId`s for the
  same `(package, name)` pair (`REQ-5707`). A shared source file's class
  has one `TypeId` in every source set that refines its own
  (`SPC-0600`), so the trigger is two declaring files. `K05002`
  (`SPC-1560`) reports the duplicate top-level classifiers at their
  declarations, and `K03007` reports the resulting ambiguity at the
  named import directive.
- **Message**:
  `"Ambiguous import: '{0}' matches more than one declaration under this package and name. Rename one declaration, or remove the duplicate."`
- **Compiler ref**: `kotlinc` `CLASSIFIER_REDECLARATION`.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-3435`, `REQ-9433`). A near miss is a condition `kotlinc` accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                       | Kind         | What the fixture shows                                                                                         |
| -------- | ----------------------------------------------- | ------------ | -------------------------------------------------------------------------------------------------------------- |
| `K03001` | `missing-type`                                  | `fires`      | a named import targets a nonexistent type                                                                      |
| `K03001` | `root-package`                                  | `fires`      | of the names a file imports from the root package, only the one it doesn't declare is reported                 |
| `K03001` | `missing-declaration`                           | `fires`      | a common source set imports a missing declaration from a package declared only in another source set           |
| `K03001` | `hidden-platform-declaration`                   | `fires`      | a common source set imports a declaration that exists only in a sibling platform source set                    |
| `K03001` | `platform-only-function`                        | `fires`      | a common source set imports an extension declared only in a refining platform source set                       |
| `K03001` | `function-of-a-module-without-an-edge`          | `fires`      | a module imports a function declared in a module it does not depend on                                         |
| `K03001` | `inherited-interface-static-or-nested`          | `fires`      | named imports of a Java interface static method, inherited nested class, or static through a Kotlin subclass   |
| `K03001` | `valid-type-import`                             | `near-miss`  | a named import resolves a source class in another package                                                      |
| `K03001` | `reflective-function-imports`                   | `near-miss`  | imports of synthesized `kotlin.reflect.KFunctionN` and `KSuspendFunctionN` resolve                             |
| `K03001` | `dependency-module-import`                      | `near-miss`  | a module imports a class and extension from a module it depends on                                             |
| `K03001` | `actual-class-import`                           | `near-miss`  | a refining platform source set imports an `expect`/`actual` class                                              |
| `K03001` | `extension-of-another-file`                     | `near-miss`  | a named import resolves a top-level extension function declared in another file                                |
| `K03001` | `star-extension-of-another-file`                | `near-miss`  | a star import brings in a top-level extension function from another file                                       |
| `K03001` | `inherited-overloads-from-class-file`           | `near-miss`  | a named import brings in inherited overloaded Java static methods from a class file                            |
| `K03001` | `package-private-inherited-static-same-package` | `near-miss`  | a named import resolves a package-private inherited Java static from the same package                          |
| `K03001` | `inaccessible-statics-from-java-source`         | `near-miss`  | inaccessible Java static members resolve (reporting `K04002`, not `K03001`)                                    |
| `K03001` | `mixed-visibility-statics-from-class-file`      | `near-miss`  | mixed-visibility Java static members from a class file resolve (reporting `K04002` where hidden, not `K03001`) |
| `K03001` | -                                               | `unknown`    | an unresolved target is the diagnostic itself; no secondary symbol lookup can be missing                       |
| `K03001` | -                                               | `gate`       | unconditional across Kotlin language versions                                                                  |
| `K03001` | `missing-member-in-class-file`                  | `binary`     | a named import targets a nonexistent member of a class-file Java class                                         |
| `K03001` | `continues-after-unresolved`                    | `recovery`   | the unresolved import is reported once and subsequent valid imports and declarations still analyze             |
| `K03002` | `source-package`                                | `fires`      | a named import targets a bare source package                                                                   |
| `K03002` | `star-import-package`                           | `near-miss`  | an on-demand `.*` import targets an existing package                                                           |
| `K03002` | `unknown-package`                               | `unknown`    | a named import of a nonexistent package reports `K03001` and stays silent for `K03002`                         |
| `K03002` | -                                               | `gate`       | unconditional across Kotlin language versions                                                                  |
| `K03002` | `classpath-package`                             | `binary`     | a named import targets a bare JDK/classpath package (`java.util`)                                              |
| `K03002` | `continues-after-package-import`                | `recovery`   | the bare-package import is reported once and subsequent valid imports and declarations still analyze           |
| `K03002` | `alias-only-package`                            | `fires`      | A package that declares only type aliases is imported by name.                                                 |
| `K03003` | `instance-function`                             | `fires`      | a named import targets an instance function of a non-`object` class                                            |
| `K03003` | `instance-property`                             | `fires`      | a named import targets an instance property of a non-`object` class                                            |
| `K03003` | `class-member-beside-valid-imports`             | `fires`      | an instance-member import is flagged beside valid companion, nested, object, and enum imports                  |
| `K03003` | `object-member`                                 | `near-miss`  | a named import targets a member of an `object`                                                                 |
| `K03003` | `java-static-excludes-instance`                 | `near-miss`  | a named import of a Java class name with both static and instance overloads binds only the static member       |
| `K03003` | `unknown-owner-class`                           | `unknown`    | a named import from an unresolved owner class reports `K03001` and stays silent for `K03003`                   |
| `K03003` | -                                               | `gate`       | unconditional across Kotlin language versions                                                                  |
| `K03003` | `instance-member-in-class-file`                 | `binary`     | a named import targets an instance method inherited from a class-file Java class                               |
| `K03003` | `continues-after-cannot-import`                 | `recovery`   | the illegal import is reported once and subsequent valid imports and declarations still analyze                |
| `K03004` | `star-import-from-object`                       | `fires`      | an on-demand `.*` import targets a source `object`                                                             |
| `K03004` | `named-import-from-object`                      | `near-miss`  | a named import targets an individual member of an `object`                                                     |
| `K03004` | `unknown-star-target`                           | `unknown`    | an on-demand import from an unresolved target stays silent for `K03004`                                        |
| `K03004` | -                                               | `gate`       | unconditional across Kotlin language versions                                                                  |
| `K03004` | `star-import-from-object-in-jar`                | `binary`     | an on-demand `.*` import targets a Kotlin `object` loaded from a classpath JAR                                 |
| `K03004` | `continues-after-singleton-star`                | `recovery`   | the singleton star import is reported once and subsequent named imports and uses still analyze                 |
| `K03005` | `two-source-types`                              | `fires`      | two named imports bind distinct source types to the same simple name                                           |
| `K03005` | `alias-and-nested-class`                        | `fires`      | two typealiases, a class and a typealias, or two nested classes are imported under one name                    |
| `K03005` | `aliased-import`                                | `near-miss`  | one of two same-named imports is aliased with `as`                                                             |
| `K03005` | `unresolved-same-name`                          | `unknown`    | two unresolved imports with the same simple name report `K03001` and stay silent for `K03005`                  |
| `K03005` | -                                               | `gate`       | unconditional across Kotlin language versions                                                                  |
| `K03005` | `two-jdk-types`                                 | `binary`     | two named imports bind distinct JDK types (`java.util.Date` and `java.sql.Date`) to the same simple name       |
| `K03005` | `continues-after-conflict`                      | `recovery`   | the conflict is reported once and ambiguous type uses report K06008 without being resolved                     |
| `K03006` | `operator-aliased-to-operator`                  | `fires`      | a named import renames one operator-convention name (`plus`) to another (`minus`)                              |
| `K03006` | `operator-aliased-to-non-operator`              | `near-miss`  | a named import renames an operator-convention name (`plus`) to a non-operator alias (`add`)                    |
| `K03006` | -                                               | `unknown`    | an import that binds no function stays silent                                                                  |
| `K03006` | -                                               | `gate`       | unconditional across Kotlin language versions                                                                  |
| `K03006` | -                                               | `binary`     | an operator function of a class file counts like one of source                                                 |
| `K03006` | `disabled-by-config`                            | `configured` | disabling `K03006` in configuration silences the warning                                                       |
| `K03006` | `file-suppressed`                               | `suppressed` | `@file:Suppress("OPERATOR_RENAMED_ON_IMPORT")` silences the warning                                            |
| `K03006` | `other-code-suppression-fires`                  | `suppressed` | `@file:Suppress("UNUSED_VARIABLE")` leaves `K03006` enabled on the equivalent import                           |
| `K03007` | `duplicate-source-class`                        | `fires`      | a named import matches two source classes with the same package and name                                       |
| `K03007` | `duplicate-source-class-with-alias`             | `fires`      | an aliased named import matches two source classes with the same package and name                              |
| `K03007` | `distinct-packages`                             | `near-miss`  | two source classes with the same simple name live in distinct packages                                         |
| `K03007` | `unresolved-name`                               | `unknown`    | an unresolved named import reports `K03001` and stays silent for `K03007`                                      |
| `K03007` | -                                               | `gate`       | unconditional across Kotlin language versions                                                                  |
| `K03007` | -                                               | `binary`     | checks duplicate source declarations in `ScopedTypeIndex`; classpath entries are unique per FQN                |
| `K03007` | `continues-after-ambiguous`                     | `recovery`   | the ambiguous import is reported once and subsequent declarations still analyze against the first match        |

## Failure paths

- `K03001`, `K03002`, `K03003`: no entry is added to `explicit`, so
  downstream uses degrade to use-site unresolved references (theme `06`)
  rather than emitting a second import error.
- `K03004`: the star import is skipped and not added to `on_demand`.
- `K03005`: the later `ImportTarget::Type` is appended after the first
  binding in `explicit[key]`, preserving the first binding at index 0.
- `K03006`: emission does not abort resolution; the directive proceeds
  to resolve and bind under its alias `key`.
- `K03007`: the import binds to the first matching `TypeId` in
  `ScopedTypeIndex` order (an index-order choice rather than
  user-written order) and reports once per ambiguous directive;
  downstream types in the file reflect that arbitrary first match until
  the duplicate declaration is removed.
