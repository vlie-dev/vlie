---
artifact: requirements
topic: modules
revised: 2026-12-19
---

# Modules requirements

## REQ-2800

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Building the module graph MUST NOT resolve symbols; it reads only each
`module-info` CST and each file's `package` declaration.

## REQ-2804

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-jpms-tests/tests/it/module_path_resolution.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_graph_readability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_graph_readability.rs]

The readability relation MUST hold from every module to itself and from
every module to `java.base`.

## REQ-2805

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-jpms-tests/tests/it/generated_readability.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_graph_readability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_graph_readability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_path_resolution.rs]

The readability query MUST terminate on a `requires` graph that contains
a cycle.

## REQ-2807

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_observability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_observability.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/25-modules/ImportModuleNotFound_platform_without_jdk_negative.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_platform_module_at_release.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_platform_module_at_release_negative.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_platform_without_jdk_negative.java]

When the compilation has no readable JDK module descriptors, the module
analysis MUST NOT report a `requires` or `import module` naming a module
on the platform-module allowlist as not found. When descriptors are
available, their selected release determines which platform modules
exist.

## REQ-2820

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_graph_readability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_graph_readability.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_membership.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_membership.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_path_resolution.rs]

A file interned at workspace bootstrap and a file created later through
the change pipeline MUST attribute to the same module when they have the
same logical path.

## REQ-2821

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/invalidation.rs]

For source edits, the module graph MUST be recomputed only when a
workspace file is added or removed or a graph-relevant `module-info` or
`package` declaration changes. Build model and platform archive changes
also invalidate the affected graph facts.

## REQ-2856

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-jpms-tests/tests/it/graph_directives.rs,
  tests/crates/vlie-jpms-tests/tests/it/graph_packages.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_descriptors.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_descriptors.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_membership.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_membership.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_observability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_observability.rs,
  tests/crates/vlie-declaration-tests/tests/it/module_import_invalidation.rs,
  tests/diagnostics/java/03-imports-and-packages/UnresolvedImport_type_of_test_descriptor_export.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotVisible_test_source_of_module_negative.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_exported_by_a_test_descriptor.java,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_module_import_of_own_test_descriptor_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_module_import_of_test_descriptor_export.java,
  tests/diagnostics/java/25-modules/CyclicRequires_test_compilation_descriptor_negative.java,
  tests/diagnostics/java/25-modules/CyclicRequires_test_descriptor_negative.java,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotRead_test_descriptor.java,
  tests/diagnostics/java/25-modules/MissingExplicitConstructor_test_descriptor.java,
  tests/diagnostics/java/25-modules/MissingExplicitConstructor_test_descriptor_negative.java,
  tests/diagnostics/java/25-modules/ProvidedServiceNotExportedOrUsed_test_descriptor.java,
  tests/diagnostics/java/25-modules/RequiresDeprecatedModule_test_descriptor_negative.java,
  tests/diagnostics/java/25-modules/RequiresModuleDeprecatedForRemoval_test_descriptor_negative.java]

When several `module-info.java` files declare the same module name, each
source file MUST be checked against the directives of the descriptor it
is compiled against, the one its own compilation holds when that is
known, while other modules MUST read the directives of the module's main
descriptors alone, those of the compilations the project model doesn't
mark as compiling tests. A module that only test compilations declare is
read through their descriptors.

javac compiles a test root that declares its own `module-info.java` as a
separate compilation: it reports `missing-explicit-ctor` for a test
class only when the test descriptor exports its package, and a dependent
compilation, which reads the main output, sees neither the test
descriptor's `requires` nor its `exports`.

## REQ-2858

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The module graph MUST place a source file in the module whose
`module-info.java` the file's compilation holds, wherever the file's
directory lies, because javac compiles every source of one compilation
into the module its descriptor declares.

checkstyle's ANTLR parser, generated into
`target/generated-sources/antlr` and compiled with
`src/main/java/module-info.java`, is in module
`com.puppycrawl.tools.checkstyle`, so a public class extending its
unexported visitor gets javac's `leaks.not.accessible.unexported`; read
by directory, the file was in no module and the 245 warnings went
unreported.
