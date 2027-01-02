---
artifact: requirements
topic: kotlin-diagnostics-imports
revised: 2026-12-23
---

# Kotlin Diagnostics Imports requirements

## REQ-5701

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_missing_type.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_reflective_function_imports.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_root_package.kt]

When a Kotlin import target resolves to no declaration on the classpath
or in source, the import map MUST report K03001 UnresolvedImport.

## REQ-5702

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/PackageCannotBeImported_classpath_package.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/PackageCannotBeImported_source_package.kt]

When an explicit Kotlin import binds to a package rather than a
classifier or callable, the import map MUST report K03002
PackageCannotBeImported.

## REQ-5703

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/CannotBeImported_instance_function.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/CannotBeImported_instance_property.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/CannotBeImported_java_static_excludes_instance.kt]

When a Kotlin import names only instance functions or properties whose
parent is a class that is not an object, the import map MUST report
K03003 CannotBeImported.

## REQ-5704

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/CannotAllUnderImportFromSingleton_star_import_from_object.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/CannotAllUnderImportFromSingleton_star_import_from_object_in_jar.kt]

When a Kotlin on-demand star import targets an object declaration, the
import map MUST report K03004 CannotAllUnderImportFromSingleton.

## REQ-5705

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/ConflictingImport_two_jdk_types.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/ConflictingImport_alias_and_nested_class.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/ConflictingImport_continues_after_conflict.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/ConflictingImport_two_source_types.kt]

When two explicit Kotlin imports in one file bind different classes or
typealiases, nested ones included, to the same simple name, the import
map MUST report K03005 ConflictingImport at the later directive.

## REQ-5706

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/OperatorRenamedOnImport_disabled_by_config.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/OperatorRenamedOnImport_file_suppressed.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/OperatorRenamedOnImport_operator_aliased_to_operator.kt]

When a Kotlin import names a function that is an operator and aliases it
to a different operator-convention name, the import map MUST report
K03006 OperatorRenamedOnImport.

## REQ-5707

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/AmbiguousImport_duplicate_source_class.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/AmbiguousImport_duplicate_source_class_with_alias.kt,
  tests/crates/vlie-tests/tests/it/kotlin_source_sets.rs]

When a named Kotlin import resolves to more than one distinct top-level
source type with the same package and simple name, the import map MUST
report K03007 AmbiguousImport once for the directive.
