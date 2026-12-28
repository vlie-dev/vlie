---
id: SPC-1540
artifact: spec
status: live
revised: 2026-12-23
states:
  [REQ-5701, REQ-5702, REQ-5703, REQ-5704, REQ-5705, REQ-5706, REQ-5707]
---

# Kotlin import and package diagnostics (theme 03)

## Status

| Field                         | Value                                                                        |
| ----------------------------- | ---------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **7** (`6 Error`, `1 Warning`, `0 Information`, `0 Hint`): `K03001`–`K03007` |
| Emitting crate                | `vlie-resolve` (`crates/vlie-resolve/src/import_map.rs`)                     |

All 7 descriptors are declared in
`crates/vlie-common/src/diagnostics/kind.rs` with
`Counterpart::Kotlinc`: `K03001`–`K03005` and `K03007` use
`LevelRule::Fixed(Severity::Error)`, and `K03006` uses
`LevelRule::Fixed(Severity::Warning)` (`REQ-9200`). Every code has 3–4
gold fixtures under `tests/diagnostics/kotlin/03-imports-and-packages/`.

## Scope

Theme `03` (`imports-and-packages`) covers errors in a Kotlin file's
`import` directives: unresolved targets, importing a bare package,
importing a callable from a non-`object` class, on-demand imports from
an `object`, conflicting explicit imports under one simple name,
operator renames on import, and ambiguous source imports. The
whole-catalog contract lives in `SPC-1500`.

## Boundary

- Every code is a model by-product of building `file_import_map`
  (`crates/vlie-resolve/src/import_map.rs`), recorded in
  `FileImportMap.diagnostics` and surfaced by `resolution_diagnostics`:
  `K03001`–`K03003`, `K03005`, and `K03007` are emitted in
  `resolve_kotlin_named_import`, `K03006` is checked per named Kotlin
  import by `operator_renamed_on_import` when
  `vlie_salsa::check_enabled` enables it (`REQ-3915`), and `K03004` is
  emitted in the `ImportItem::Star` arm of `file_import_map`. Resolving
  every directive once catches unused bad imports and avoids repeating
  one error at each use. When an import produces a diagnostic, the map
  reads the directive's current range by index from `import_spans`
  (`SPC-0710`). Moving that directive updates the diagnostic even when
  `item_tree` backdates. A body edit that leaves the imports and their
  locations unchanged preserves the map.
- Other Kotlin diagnostics emitted during `file_import_map` belong to
  their subject themes: imports of inaccessible top-level declarations
  and Java static members report `K04002` (theme `04`), and corrupt or
  missing-dependency classpath imports report `K06013` and `K06014`
  (theme `06`).
- `K03007` is specific to Kotlin and has no Java counterpart because
  Java's cross-file `J05001` (`DuplicateClass`) already flags duplicate
  top-level declarations (so an import-site diagnostic would cascade on
  the same root cause) and Java reports on-demand or inherited type
  ambiguity at the use site (`J06003`). If Kotlin's `K05002`
  (`KotlinClassifierRedeclarationCheck`) is extended to check across
  files and syntax trees, cross-file duplicates are flagged at their
  declarations and `K03007` becomes a cascade of `K05002` to reconsider
  or retire.

## Behaviour

`K03001`–`K03005` and `K03007` have `Error` severity in `kind.rs`;
`K03006` has `Warning` severity (configurable, gated by
`vlie_salsa::check_enabled`). All seven are emitted by `vlie-resolve`
during `file_import_map`.

### K03001 UnresolvedImport

- **Trigger**: In `resolve_kotlin_named_import`, a named import matches
  no workspace source type, no classpath type, no member of a resolved
  owner type, no top-level source or classpath package facade member,
  and no existing package (`REQ-5701`).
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
  resolves through `resolve_type_path` to a type whose `DeclKind` is
  `Object` or `CompanionObject` (`is_object_decl`) (`REQ-5704`).
- **Message**:
  `"Cannot import on demand from object '{0}'. Import its members individually."`
- **Compiler ref**: `kotlinc` `CANNOT_ALL_UNDER_IMPORT_FROM_SINGLETON`.

### K03005 ConflictingImport

- **Trigger**: In `resolve_kotlin_named_import`, a resolved
  `ImportTarget::Type(type_id)` binds to a simple-name key (`alias` or
  final segment) whose slot in `explicit` already holds a distinct
  `ImportTarget::Type` (`REQ-5705`). Emitted at the later directive.
- **Message**:
  `"Conflicting import: the name '{0}' is imported more than once. Alias one import with 'as', e.g. 'import java.sql.Date as SqlDate'."`
- **Compiler ref**: `kotlinc` `CONFLICTING_IMPORT`.

### K03006 OperatorRenamedOnImport

- **Trigger**: In `file_import_map` (`operator_renamed_on_import`, gated
  on `vlie_salsa::check_enabled`), an `import ... as ...` directive has
  a final path segment and an alias that are both recognized
  operator-convention names (`is_operator_name`) and differ from each
  other (`REQ-5706`). This check is name-based and runs independently of
  target resolution.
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
  (`SPC-0600`), so the trigger is two declaring files. Because `K05002`
  checks only a single syntax tree, this is the only place cross-file
  duplicate Kotlin top-level classifiers are flagged.
- **Message**:
  `"Ambiguous import: '{0}' matches more than one declaration under this package and name. Rename one declaration, or remove the duplicate."`
- **Compiler ref**: `kotlinc` `CLASSIFIER_REDECLARATION`.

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
