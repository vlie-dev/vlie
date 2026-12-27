---
artifact: requirements
topic: java-diagnostics-imports-packages
revised: 2026-12-19
---

# Java Diagnostics Imports Packages requirements

## REQ-4250

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInImport_003.java,
  tests/diagnostics/java/03-imports-and-packages/UnresolvedImport.java,
  tests/diagnostics/java/03-imports-and-packages/UnresolvedImport_002.java,
  tests/diagnostics/java/03-imports-and-packages/StaticNamedImportExcludesInstance.java]

When a Java single-type or single-static import names a type or member
that neither source nor the classpath and module stub index declares, or
when a Kotlin named import's path matches no type in the index, the
import resolver MUST report J03001 UnresolvedImport in a Java file or
K03001 in a Kotlin file and record the import as unresolved. A Java
single-static import MUST also report J03001 when its resolved owner has
only instance fields or methods of the imported name.

## REQ-4251

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/03-imports-and-packages/PackageDoesNotExist.java,
  tests/diagnostics/java/03-imports-and-packages/PackageDoesNotExist_002.java,
  tests/diagnostics/java/03-imports-and-packages/PackageDoesNotExist_003.java]

When a star import `p.*` names a package in which neither workspace
source nor the classpath declares any type in `p` or a subpackage, the
import-map builder MUST report J03002 PackageDoesNotExist.

## REQ-4252

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/03-imports-and-packages/DuplicateSingleTypeImport.java,
  tests/diagnostics/java/03-imports-and-packages/DuplicateSingleTypeImport_002.java,
  tests/diagnostics/java/03-imports-and-packages/DuplicateSingleTypeImport_003.java]

When two single imports bring in distinct types under the same simple
name and at least one of them is a single-type import, the other being a
single-type import or a single-static import of a member type, the
import-map builder MUST report J03003 DuplicateSingleTypeImport on the
later import.

## REQ-4254

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/diagnostics/java/03-imports-and-packages/ImportRequiresCanonical_class_file_supertype.java,
  tests/diagnostics/java/03-imports-and-packages/ImportRequiresCanonical_on_demand_and_static.java,
  tests/diagnostics/java/03-imports-and-packages/ImportRequiresCanonical_source_supertype.java]

When a single-type import names a nested type through a subtype that
only inherits it instead of through its declaring type, whether the
subtype is read from source or from a class file, the import-map builder
MUST report J03005 ImportRequiresCanonical with the canonical
fully-qualified name, because javac 25 reports
`compiler.err.import.requires.canonical` there (JLS 7.5.1).

## REQ-4255

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/diagnostics/java/03-imports-and-packages/StaticImportNotFromClassOrInterface.java,
  tests/diagnostics/java/03-imports-and-packages/StaticImportNotFromClassOrInterface_002.java,
  tests/diagnostics/java/03-imports-and-packages/StaticImportNotFromClassOrInterface_003.java]

When a static star import's owner does not resolve to a type but names
an existing package, or a single-static import's owner resolves to no
type, the import-map builder MUST report J03006
StaticImportNotFromClassOrInterface, because javac 25 reports
`compiler.err.static.imp.only.classes.and.interfaces` there (JLS 7.5.3).

## REQ-4256

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/diagnostics/java/03-imports-and-packages/ImportClashesWithTypeInFile.java,
  tests/diagnostics/java/03-imports-and-packages/ImportClashesWithTypeInFile_same_type_negative.java]

A single-type import whose simple name is that of a different top-level
type declared in the same file MUST report J03007
ImportClashesWithTypeInFile at the import, because JLS 7.5.1 makes the
pair a compile-time error, and javac 25 rejects it with
`compiler.err.already.defined.this.unit`.

## REQ-6804

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/03-imports-and-packages/ImportRequiresCanonical_class_file_supertype.java,
  tests/diagnostics/java/03-imports-and-packages/ImportRequiresCanonical_on_demand_and_static.java,
  tests/diagnostics/java/03-imports-and-packages/ImportRequiresCanonical_source_supertype.java]

When the owner path of a type-import-on-demand or of a static import
reaches a member type through a type that only inherits it, the import
map MUST report J03005 ImportRequiresCanonical with the owner's
canonical name, because javac 25's `TypeEnter.doImport` calls
`Check.checkCanonical` on that qualifier and reports
`compiler.err.import.requires.canonical`.

## REQ-6805

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInImport_003.java,
  tests/diagnostics/java/03-imports-and-packages/UnresolvedImport.java,
  tests/diagnostics/java/03-imports-and-packages/UnresolvedImport_002.java]

When an import's name reaches a member type only through the supertypes
of a class that the importing file declares, the import map MUST report
J03001 UnresolvedImport and bind nothing, because javac 25 resolves a
file's imports in `TypeEnter.ImportsPhase`, before `HierarchyPhase`
gives any class of the importing file its supertypes, and so reports
`compiler.err.cant.resolve.location` for the member type.
