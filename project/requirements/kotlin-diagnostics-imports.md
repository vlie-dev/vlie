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
  [tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_002.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_003.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/ReflectiveFunctionImports.kt]

When a Kotlin import target resolves to no declaration on the classpath
or in source, the import map MUST report K03001 UnresolvedImport.

## REQ-5702

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/PackageCannotBeImported.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/PackageCannotBeImported_002.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/PackageCannotBeImported_003.kt]

When an explicit Kotlin import binds to a package rather than a
classifier or callable, the import map MUST report K03002
PackageCannotBeImported.

## REQ-5703

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/CannotBeImported.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/CannotBeImported_002.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/CannotBeImported_003.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/NamedImportExcludesInstance.kt]

When a Kotlin import names only instance functions or properties whose
parent is a class that is not an object, the import map MUST report
K03003 CannotBeImported.

## REQ-5704

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/CannotAllUnderImportFromSingleton.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/CannotAllUnderImportFromSingleton_002.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/CannotAllUnderImportFromSingleton_003.kt]

When a Kotlin on-demand star import targets an object declaration, the
import map MUST report K03004 CannotAllUnderImportFromSingleton.

## REQ-5705

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/ConflictingImport.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/ConflictingImport_002.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/ConflictingImport_003.kt]

When two explicit Kotlin imports in one file bind distinct targets to
the same simple name, the import map MUST report K03005
ConflictingImport at the later directive.

## REQ-5706

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/OperatorRenamedOnImport.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/OperatorRenamedOnImport_002.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/OperatorRenamedOnImport_003.kt]

When a Kotlin import aliases an operator-convention name to a different
operator-convention name, the import map MUST report K03006
OperatorRenamedOnImport.

## REQ-5707

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/03-imports-and-packages/AmbiguousImport.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/AmbiguousImport_002.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/AmbiguousImport_003.kt,
  tests/it/kotlin_source_sets.rs]

When a named Kotlin import resolves to more than one distinct top-level
source type with the same package and simple name, the import map MUST
report K03007 AmbiguousImport once for the directive.
