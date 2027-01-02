---
artifact: requirements
topic: java-diagnostics-modules
revised: 2027-01-02
---

# Java Diagnostics Modules requirements

## REQ-5200

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_requires.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_observability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_observability.rs,
  tests/diagnostics/java/25-modules/ModuleNotFound.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_module_path_outside_limit_modules.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_module_path_within_limit_modules_negative.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_name_two_build_modules_declare_negative.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_name_unrelated_build_modules_declare.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_outside_limit_modules.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_platform_module_at_release.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_platform_module_at_release_negative.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_platform_without_jdk_negative.java,
  tests/diagnostics/java/25-modules/ModuleNotFound_within_limit_modules_negative.java,
  tests/diagnostics/java/25-modules/PlatformModulesOutsideRelease.java,
  tests/diagnostics/java/25-modules/PlatformModulesRecognized_ok.java]

When a `requires` directive names a module absent from the module path
or hidden by `--limit-modules`, the semantic analysis MUST report J25001
ModuleNotFound.

## REQ-5201

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_requires.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_descriptors.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_descriptors.rs,
  tests/diagnostics/java/25-modules/CyclicRequires.java,
  tests/diagnostics/java/25-modules/CyclicRequires_002.java,
  tests/diagnostics/java/25-modules/CyclicRequires_test_compilation_descriptor_negative.java]

When a `requires` directive names a module whose own `requires`,
followed through every module's main descriptors, or its test
descriptors when only tests declare it, lead back to the requiring
module, the semantic analysis MUST report J25002 CyclicRequires at that
directive's module name, once per such directive, because javac 25
reports `compiler.err.cyclic.requires` there and not at a `requires` of
a module off the cycle.

## REQ-5202

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/directive_rules.rs,
  tests/diagnostics/java/25-modules/DuplicateRequires.java,
  tests/diagnostics/java/25-modules/DuplicateRequires_003.java,
  tests/diagnostics/java/25-modules/DuplicateRequires_unknown_module_negative.java]

When a module declaration names the same module, one that exists, in two
`requires` directives, the semantic analysis MUST report J25003
DuplicateRequires.

## REQ-5203

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/directive_rules.rs,
  tests/diagnostics/java/25-modules/ConflictingExports.java,
  tests/diagnostics/java/25-modules/ConflictingExports_003.java]

When a package appears in two `exports` directives of one module, or two
qualified `exports... to` target lists for it overlap or conflict, the
semantic analysis MUST report J25004 ConflictingExports.

## REQ-5204

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/directive_rules.rs,
  tests/diagnostics/java/25-modules/ConflictingOpens.java,
  tests/diagnostics/java/25-modules/ConflictingOpens_003.java]

When a package appears in two `opens` directives of one module, or two
qualified target lists for it overlap or conflict, the semantic analysis
MUST report J25005 ConflictingOpens.

## REQ-5205

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs,
  tests/diagnostics/java/25-modules/DuplicateModuleOnSourcePath.java,
  tests/diagnostics/java/25-modules/DuplicateModuleOnSourcePath_identical_descriptors.java,
  tests/diagnostics/java/25-modules/ModuleNameMismatch.java,
  tests/diagnostics/java/25-modules/ModuleNameMismatch_separate_compilations.java]

The module-graph stage MUST report J25006 ModuleNameMismatch at the
declared name when a `module-info.java` sits in the directory of module
`M` on a module source path and declares a name other than `M` (matching
javac 25's `compiler.err.module.name.mismatch`), and MUST NOT report it
for a descriptor not placed on a module source path, regardless of its
directory name, because javac's single-module mode derives no module
name from a directory.

## REQ-5206

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_requires.rs,
  tests/diagnostics/java/25-modules/PackageClashFromRequires.java,
  tests/diagnostics/java/25-modules/PackageClashFromRequires_visible_add_exports.java,
  tests/diagnostics/java/25-modules/PackageClashFromRequires_visible_jdk.java,
  tests/diagnostics/java/25-modules/PackageClashFromRequires_visible_module_path.java,
  tests/diagnostics/java/25-modules/PackageClashFromRequires_visible_plain_requires_negative.java,
  tests/diagnostics/java/25-modules/PackageClashFromRequires_visible_transitive.java,
  tests/diagnostics/java/33-compilation/PackageClashFromRequiresInUnnamed_automatic.java,
  tests/diagnostics/java/33-compilation/PackageClashFromRequiresInUnnamed_automatic_without_jdk.java]

When the built module graph shows one package concretely readable from
two distinct modules, the semantic analysis MUST report J25007
PackageClashFromRequires at the declaration's `module` keyword, because
javac 25 reports `compiler.err.package.clash.from.requires` there.
Direct and transitive requires, implicit platform reads, resolved
additional reads, and visible exports of workspace, JDK and module-path
modules contribute to the clash. A missing descriptor cannot prove a
read. Each resolved automatic reader of an unnamed compilation also
reports J25007 for its own visible-package clashes as a compilation
finding, naming the reading module as well as the exporters. The unnamed
reader's separate finding remains J33023 (REQ-6926).

## REQ-5207

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/service_repetitions.rs,
  tests/diagnostics/java/25-modules/DuplicateUses.java,
  tests/diagnostics/java/25-modules/DuplicateUses_no_service_negative.java,
  tests/diagnostics/java/25-modules/DuplicateUses_other_spelling.java]

When two `uses` directives of one module name the same service, the
semantic analysis MUST report J25008 DuplicateUses, because javac 25
reports `compiler.err.duplicate.uses` at the second. The service is the
class the directives name, however each writes it; a name of no class,
of a class the module can't access or of an enum is that error alone at
each place.

## REQ-5208

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/service_repetitions.rs,
  tests/diagnostics/java/25-modules/RepeatedProvidesForService.java,
  tests/diagnostics/java/25-modules/RepeatedProvidesForService_other_spelling.java,
  tests/diagnostics/java/25-modules/RepeatedProvidesForService_unresolved_negative.java]

When two `provides` directives target one service and the earlier one
names a class for it, the semantic analysis MUST report J25009
RepeatedProvidesForService, because javac 25 reports
`compiler.err.repeated.provides.for.service` at the second. One
implementation listed twice in a `with` clause is J25025
DuplicateServiceImplementation (REQ-5424).

## REQ-5209

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/provided_class_files.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/service_providers.rs,
  tests/diagnostics/java/25-modules/InvalidServiceImplementation.java,
  tests/diagnostics/java/25-modules/InvalidServiceImplementation_002.java,
  tests/diagnostics/java/25-modules/InvalidServiceImplementation_not_a_provider_method.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_kotlin_classes.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_unresolved_service.java]

When a `provides... with` implementation that declares no public static
`provider()` method is abstract, an interface or not a subtype of the
service, the semantic analysis MUST report J25010
InvalidServiceImplementation at the implementation's name, because javac
25 reports `compiler.err.service.implementation.is.abstract` or
`compiler.err.service.implementation.must.be.subtype.of.service.interface`
there (JLS 7.7.4).

## REQ-5210

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_imports.rs,
  tests/diagnostics/java/25-modules/ImportModuleNotFound.java,
  tests/diagnostics/java/25-modules/ImportModuleNotFound_002.java,
  tests/diagnostics/java/25-modules/ImportModuleNotFound_003.java,
  tests/diagnostics/java/25-modules/ImportModuleNotFound_platform_without_jdk_negative.java]

When an `import module M;` declaration names a module that is neither a
named module in the module graph nor a known platform module, the
semantic analysis MUST report J25011 ImportModuleNotFound.

## REQ-5211

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_imports.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_observability.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_observability.rs,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotRead.java,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotRead_002.java,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotRead_003.java]

When an `import module M;` declaration in a file attributed to a named
module resolves to a real module that the importing module does not
read, the semantic analysis MUST report J25012 ImportModuleDoesNotRead;
the module analysis MUST NOT report J25012 for an `import module`
declaration in a file of the unnamed module.

## REQ-5212

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_declarations.rs,
  tests/diagnostics/java/25-modules/PackageDeclarationInModuleInfo.java,
  tests/diagnostics/java/25-modules/PackageDeclarationInModuleInfo_negative.java]

When a compilation unit named `module-info.java` contains a `package`
declaration, the semantic analysis MUST report J25013
PackageDeclarationInModuleInfo at the declaration, because javac 25
reports `compiler.err.no.pkg.in.module-info.java` there (JLS 7.7).

## REQ-5213

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs,
  tests/diagnostics/java/25-modules/UnnamedPackageInNamedModule.java]

The module-graph stage MUST report J25014 UnnamedPackageInNamedModule at
the first type declaration when a compilation unit with no `package`
declaration and at least one type declaration lies in a module's
directory on a module source path, and MUST NOT report it for a file not
placed on a module source path, because javac 25 reports
`compiler.err.unnamed.pkg.not.allowed.named.modules` only in
multi-module mode and compiles such a file beside its module's
descriptor in single-module mode.

## REQ-5214

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_declarations.rs,
  tests/diagnostics/java/25-modules/DuplicateModule.java]

When one compilation unit contains two `module` declarations, the
semantic analysis MUST report J25015 DuplicateModule.

## REQ-5215

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs,
  tests/diagnostics/java/24-initialization-and-construction/SuperCallInObject_object_outside_java_base.java,
  tests/diagnostics/java/25-modules/PackageInOtherModule.java,
  tests/diagnostics/java/25-modules/PackageInOtherModule_002.java,
  tests/diagnostics/java/25-modules/PackageInOtherModule_missing_requires_negative.java,
  tests/diagnostics/java/25-modules/PackageInOtherModule_module_path_automatic.java,
  tests/diagnostics/java/25-modules/PackageInOtherModule_module_path_named.java,
  tests/diagnostics/java/25-modules/PackageInOtherModule_module_path_unnamed.java]

The module-graph stage MUST report J25016 PackageInOtherModule at the
`package` declaration when a source file declares a package that another
module exports to the file's module and the file's module reads that
other module (matching javac 25's
`compiler.err.package.in.other.module`), and MUST NOT report it for a
package declared in two modules when neither reads the other's package
(JLS 7.4.3). For this check, a file patched into module `M` belongs to
`M` and reads what `M` requires, a file of a named module reads what its
own descriptor's `requires` reach, and a file of the unnamed module
reads the system and module-path modules its compilation resolves.
Visible packages include qualified exports to the reader, valid
`--add-exports`, and the packages of readable automatic modules. A
missing descriptor cannot establish a package conflict.

## REQ-5217

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs]

When a component of a module declaration's name ends in a digit, the
semantic analysis MUST report the warning J25017
ModuleNameTerminalDigits at that component, once for each such
component, in javac's lint category `module`, on by default, because
javac 25 reports `compiler.warn.poor.choice.for.module.name` there (JLS
7.7).

## REQ-5219

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs]

When an `opens` directive of a module whose source files are attributed
to it, or whose descriptor sits in its directory on a module source
path, names a package that none of those files declares, the semantic
analysis MUST report the warning J25018 EmptyOrMissingOpenedPackage at
the package name, in javac's lint category `opens`, on by default,
because javac 25 reports `compiler.warn.package.empty.or.not.found`
there (JLS 7.7.2).

## REQ-5221

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/service_access.rs,
  tests/diagnostics/java/25-modules/ProvidedServiceNotExportedOrUsed_nested_package_negative.java,
  tests/diagnostics/java/25-modules/ProvidedServiceNotExportedOrUsed_other_spelling_negative.java]

When a module provides a service whose package is one of the module's
own and the module neither exports that package nor uses the service,
the semantic analysis MUST report the warning J25019
ProvidedServiceNotExportedOrUsed at the `provides` directive, always on,
because javac 25 reports
`compiler.warn.service.provided.but.not.exported.or.used` there (JLS
7.7.4).

## REQ-5222

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/exported_api.rs,
  tests/diagnostics/java/25-modules/ExportedApiType_annotated_type_syntax.java,
  tests/diagnostics/java/25-modules/ExportedApiType_kotlin_types.java]

When a compilation unit of a named module, in a package its own module
descriptor exports unconditionally (with no `to` clause), declares a
type accessible outside its package or a `public` or `protected` member
declared directly by that type, and a type of the same module that is
`private`, package-private, or enclosed by a `private` or
package-private type is named in any of the following exported API
positions—excluding a supertype named directly by an `extends` or
`implements` clause—the module-graph stage MUST report the warning
J25020 ExportedApiTypeNotAccessible at the first type the name denotes,
in javac's lint category `exports` (off by default), matching javac 25's
`compiler.warn.leaks.not.accessible` under `-Xlint:exports`:

- a field type, method return type, method or constructor parameter
  type, `throws` clause type, type-parameter bound, or
  `extends`/`implements` type (other than the direct supertype itself);
- a record component's type (or a `@Documented` annotation on it whose
  `@Target` admits a parameter or type use, or that has no `@Target`)
  when the record declares no explicit non-compact canonical
  constructor;
- a type argument, wildcard bound, or array element type nested within
  any of those types;
- a class literal in an annotation element's `default` value; or
- a `@Documented` annotation on the declaration, or inside its signature
  on a type, a type parameter, an array dimension, a wildcard or the
  receiver.

## REQ-5223

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/exported_api.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/exported_api_origins.rs,
  tests/diagnostics/java/25-modules/ExportedApiTypeNotExported_nested_type_arguments.java,
  tests/diagnostics/java/25-modules/ExportedApiType_annotated_type_syntax.java,
  tests/diagnostics/java/25-modules/ExportedApiType_kotlin_types.java,
  tests/diagnostics/java/25-modules/ExportedApiTypeNotExported_kotlin_documented_alias.java]

When a compilation unit of a named module, in a package its own module
descriptor exports unconditionally (with no `to` clause), declares a
type accessible outside its package or a `public` or `protected` member
declared directly by that type, and an accessible type of the same
module in a package that descriptor does not export (`opens` not
counting as an export) is named in any of the following exported API
positions, the module-graph stage MUST report the warning J25021
ExportedApiTypeNotExported at the first type the name denotes, in
javac's lint category `exports` (off by default), matching javac 25's
`compiler.warn.leaks.not.accessible.unexported` under `-Xlint:exports`:

- a field type, method return type, method or constructor parameter
  type, `throws` clause type, type-parameter bound, or
  `extends`/`implements` type (including a supertype named directly by
  an `extends` or `implements` clause);
- a record component's type (or a `@Documented` annotation on it whose
  `@Target` admits a parameter or type use, or that has no `@Target`)
  when the record declares no explicit non-compact canonical
  constructor;
- a type argument, wildcard bound, or array element type nested within
  any of those types;
- a class literal in an annotation element's `default` value; or
- a `@Documented` annotation on the declaration, or inside its signature
  on a type, a type parameter, an array dimension, a wildcard or the
  receiver.

## REQ-5224

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/exported_api.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/exported_api_origins.rs,
  tests/diagnostics/java/25-modules/ExportedApiType_annotated_type_syntax.java]

When a compilation unit of a named module, in a package its own module
descriptor exports unconditionally (with no `to` clause), declares a
type accessible outside its package or a `public` or `protected` member
declared directly by that type, and a type whose module (either the
declaring module or another non-automatic module) exports its package
only with a qualified `to` clause is named in any of the following
exported API positions, the module-graph stage MUST report the warning
J25022 ExportedApiTypeQualifiedExport at the first type the name
denotes, in javac's lint category `exports` (off by default), matching
javac 25's `compiler.warn.leaks.not.accessible.unexported.qualified`
under `-Xlint:exports`:

- a field type, method return type, method or constructor parameter
  type, `throws` clause type, type-parameter bound, or
  `extends`/`implements` type (including a supertype named directly by
  an `extends` or `implements` clause);
- a record component's type (or a `@Documented` annotation on it whose
  `@Target` admits a parameter or type use, or that has no `@Target`)
  when the record declares no explicit non-compact canonical
  constructor;
- a type argument, wildcard bound, or array element type nested within
  any of those types;
- a class literal in an annotation element's `default` value; or
- a `@Documented` annotation on the declaration, or inside its signature
  on a type, a type parameter, an array dimension, a wildcard or the
  receiver.

## REQ-5225

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/exported_api_origins.rs,
  tests/diagnostics/java/25-modules/ExportedApiType_annotated_type_syntax.java]

When a compilation unit of a named module, in a package its own module
descriptor exports unconditionally (with no `to` clause), declares a
type accessible outside its package or a `public` or `protected` member
declared directly by that type, and a type of a module other than the
declaring module and `java.base` is named in any of the exported API
positions listed below, and that module cannot be reached from the
declaring module's descriptor through `requires transitive` edges alone
(counting each `requires transitive` edge of a project, JDK, or explicit
JAR module whether `static` or not, and no edge out of an automatic
module), the module-graph stage MUST report the warning J25023
ExportedApiTypeNotRequiredTransitive at the first type the name denotes,
in javac's lint category `exports` (off by default), matching javac 25's
`compiler.warn.leaks.not.accessible.not.required.transitive` under
`-Xlint:exports`:

- a field type, method return type, method or constructor parameter
  type, `throws` clause type, type-parameter bound, or
  `extends`/`implements` type (including a supertype named directly by
  an `extends` or `implements` clause);
- a record component's type (or a `@Documented` annotation on it whose
  `@Target` admits a parameter or type use, or that has no `@Target`)
  when the record declares no explicit non-compact canonical
  constructor;
- a type argument, wildcard bound, or array element type nested within
  any of those types;
- a class literal in an annotation element's `default` value; or
- a `@Documented` annotation on the declaration, or inside its signature
  on a type, a type parameter, an array dimension, a wildcard or the
  receiver.

## REQ-5423

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/directive_rules.rs]

When an `exports... to` or `opens... to` directive names one module
twice, the semantic analysis MUST report J25024 DuplicateQualifiedTarget
at the repetition, because javac 25 reports
`compiler.err.conflicting.exports.to.module` or
`compiler.err.conflicting.opens.to.module` there (JLS 7.7.2).

## REQ-5424

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/service_repetitions.rs,
  tests/diagnostics/java/25-modules/DuplicateServiceImplementation_second_directive.java,
  tests/diagnostics/java/25-modules/DuplicateServiceImplementation_with_a_fault_negative.java]

When a `provides... with` directive names one implementation twice, or
one that an earlier directive of the same service names, and the class
breaks no other rule, the semantic analysis MUST report J25025
DuplicateServiceImplementation at the repetition, because javac 25
reports `compiler.err.duplicate.provides` there (JLS 7.7.4).

## REQ-5425

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/directive_rules.rs]

When an `open` module declares an `opens` directive, the semantic
analysis MUST report J25026 OpensInOpenModule at the directive, because
javac 25 reports `compiler.err.no.opens.unless.strong` there (JLS
7.7.2).

## REQ-5426

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/directive_rules.rs,
  tests/diagnostics/java/25-modules/ModifierOnRequiresJavaBase_java_9_negative.java,
  tests/diagnostics/java/25-modules/ModifierOnRequiresJavaBase_repeated_negative.java]

When the first `requires java.base` directive of a module carries
`static` at Java 10 or later, the semantic analysis MUST report J25027
ModifierOnRequiresJavaBase at the directive, because javac 25 reports
`compiler.err.mod.not.allowed.here` there; `transitive` on it is allowed
from Java 24 and below that is J27014's (JLS 7.7.1).

## REQ-5427

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/service_providers.rs]

When a `uses` directive names an enum, the semantic analysis MUST report
J25028 ServiceIsEnum at the service name, because javac 25 reports
`compiler.err.service.definition.is.enum` there (JLS 7.7.3).

## REQ-5428

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/provided_class_files.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/service_providers.rs,
  tests/diagnostics/java/25-modules/ServiceImplementation_class_file.java]

When a `provides... with` implementation resolves to a type the module
can access that no source file of the module declares, such as a JDK
class, the semantic analysis MUST report J25029
ServiceImplementationNotInModule at the directive, because javac 25
reports `compiler.err.service.implementation.not.in.right.module` there
(JLS 7.7.4).

## REQ-5429

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/provided_class_files.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/service_providers.rs,
  tests/diagnostics/java/25-modules/ServiceImplementation_class_file.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_default_constructors.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_kotlin_classes.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_unresolved_service.java]

When a public, concrete, top-level or static `provides... with`
implementation, a source class or a class file, has no constructor
without parameters and no public static `provider()` method, the
semantic analysis MUST report J25030
ServiceImplementationWithoutNoArgsConstructor at the implementation's
name, because javac 25 reports
`compiler.err.service.implementation.doesnt.have.a.no.args.constructor`
there (JLS 7.7.4).

## REQ-5430

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/provided_class_files.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/service_providers.rs,
  tests/diagnostics/java/25-modules/ServiceImplementation_class_file.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_default_constructors.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_kotlin_classes.java]

When a public, concrete, top-level or static `provides... with`
implementation, a source class or a class file, has a constructor
without parameters that isn't public, as an enum's own is, and no public
static `provider()` method, the semantic analysis MUST report J25031
ServiceImplementationConstructorNotPublic at the implementation's name,
because javac 25 reports
`compiler.err.service.implementation.no.args.constructor.not.public`
there (JLS 7.7.4).

## REQ-5431

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/provided_class_files.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/service_providers.rs,
  tests/diagnostics/java/25-modules/ServiceImplementation_class_file.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_kotlin_classes.java]

When a concrete `provides... with` implementation, a source class or a
class file, is an inner class and declares no public static `provider()`
method, the semantic analysis MUST report J25032
ServiceImplementationIsInner at the implementation's name, because javac
25 reports `compiler.err.service.implementation.is.inner` there (JLS
7.7.4).

## REQ-5432

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_declarations.rs,
  tests/diagnostics/java/25-modules/ModifierOnModuleDeclaration_other_file.java,
  tests/diagnostics/java/25-modules/ModuleDeclarationOutsideModuleInfo.java,
  tests/layers/cst/java/ModuleInfoMisplaced.java,
  tests/layers/cst/java/unit_misplaced_module_declaration.java,
  tests/layers/cst/java/unit_module_dispatch_by_name.java]

When a compilation unit whose file isn't named `module-info.java` holds
a module declaration, the semantic analysis MUST report J25033
ModuleDeclarationOutsideModuleInfo at its `module` keyword, and not
J25013 for a `package` declaration before it, because javac 25 reports
only `compiler.err.module.decl.sb.in.module-info.java` there (JLS 7.7).

## REQ-6771

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs]

When an `exports... to` or `opens... to` directive names a target module
that neither the compilation, the JDK nor a classpath JAR holds, the
module-graph stage MUST report the warning J25034
QualifiedTargetModuleNotFound at that target's name, in javac's lint
category `module`, on by default, because javac 25 reports
`compiler.warn.module.not.found` there (JLS 7.7.2).

## REQ-6772

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs]

When an `exports` directive names a package that no compilation unit of
the module declares, the module-graph stage MUST report J25035
EmptyOrMissingExportedPackage at the package name, because javac 25
reports `compiler.err.package.empty.or.not.found` there (JLS 7.7.2). The
module's packages count only when source files are attributed to it or
its descriptor sits in its directory on a module source path, which
holds every source of the module.

## REQ-6773

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs,
  tests/diagnostics/java/25-modules/DuplicateModuleOnSourcePath.java,
  tests/diagnostics/java/25-modules/ModuleNameMismatch_separate_compilations.java]

When two `module-info.java` files placed in directories of one
compilation's module source path declare one module name, the
module-graph stage MUST report J25036 DuplicateModuleOnSourcePath at the
`module` keyword of the one whose path sorts later, because javac 25
reports `compiler.err.duplicate.module` there and reads the directories
in that order (JLS 7.7).

## REQ-6774

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs]

When a `module-info.java` placed in a module's directory on a module
source path lies below that directory instead of in it, the module-graph
stage MUST report J25037 ModuleInfoNotAtModuleRoot at its `module`
keyword, and not J25006, because javac 25 reports only
`compiler.err.module.not.found.on.module.source.path` there.

## REQ-6775

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs]

When one compilation that no module source path places holds two module
declarations, the module-graph stage MUST report J25038 TooManyModules
at the `module` keyword of the one whose path sorts later, because javac
25 compiles one module in its single-module mode and reports
`compiler.err.too.many.modules` there. A declaration whose compilation
the project model doesn't name MUST NOT be reported, because nothing
then says the two share a compilation.

## REQ-6776

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/provided_class_files.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/service_providers.rs,
  tests/diagnostics/java/25-modules/ProviderMethodReturnNotService_kotlin_jvm_result.java,
  tests/diagnostics/java/25-modules/ProviderMethodReturnNotService_other_types.java,
  tests/diagnostics/java/25-modules/ProviderMethodReturnNotService_transitive_and_nested.java,
  tests/diagnostics/java/25-modules/ServiceImplementation_class_file.java]

When a `provides S with Impl` names a class, in source or a class file,
whose public static `provider()` method without parameters returns
`void`, a primitive type or a resolved type that isn't `S` or a subtype
of it, the module-graph stage MUST report J25039
ProviderMethodReturnNotService at the implementation's name, because
javac 25 reports
`compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface`
there (JLS 7.7.4).

## REQ-6777

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs,
  tests/diagnostics/java/25-modules/RequiresDeprecatedModule.java,
  tests/diagnostics/java/25-modules/RequiresDeprecatedModule_module_path_jar.java,
  tests/diagnostics/java/25-modules/RequiresDeprecatedModule_negative.java,
  tests/diagnostics/java/25-modules/RequiresDeprecatedModule_test_descriptor_negative.java]
- elaborates: [REQ-7200]

When a `requires` names a source module, by its main descriptors
(`REQ-2856`), a JDK module, or an explicit module of a class-path or
module-path archive whose module declaration or `module-info` class is
annotated `@Deprecated` without `forRemoval = true`, the module-graph
stage MUST report the warning J25040 RequiresDeprecatedModule at the
required name, in javac's lint category `deprecation`, off by default,
because javac 25 reports `compiler.warn.has.been.deprecated.module`
under `-Xlint:deprecation` for both source declarations and compiled
`module-info` classes (via `ClassReader.attachAnnotations` and
`Check.checkDeprecated`).

## REQ-6778

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs,
  tests/diagnostics/java/25-modules/RequiresDeprecatedModule_module_path_jar.java,
  tests/diagnostics/java/25-modules/RequiresModuleDeprecatedForRemoval.java,
  tests/diagnostics/java/25-modules/RequiresModuleDeprecatedForRemoval_jdk_module.java,
  tests/diagnostics/java/25-modules/RequiresModuleDeprecatedForRemoval_suppressed_negative.java,
  tests/diagnostics/java/25-modules/RequiresModuleDeprecatedForRemoval_test_descriptor_negative.java]
- elaborates: [REQ-7200]

When a `requires` directive names a module—whether a source module, by
its main descriptors (`REQ-2856`), a JDK module, or an explicit module
of a class-path or module-path archive—whose `module-info` declaration
or class file is annotated `@Deprecated(forRemoval = true)`, the
module-graph stage MUST report the warning J25041
RequiresModuleDeprecatedForRemoval at the required name, in javac's lint
category `removal`, on by default, because javac 25 marks such module
symbols as deprecated for removal (including JDK modules such as
`jdk.jsobject` and `jdk.jstatd` at release 25) and reports
`compiler.warn.has.been.deprecated.for.removal.module` there.

## REQ-6779

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs]

When a `requires` without `transitive` names an automatic module, a
classpath JAR with no `module-info.class` and no module of the
compilation or the JDK, the module-graph stage MUST report the warning
J25042 RequiresAutomaticModule at the required name, in javac's lint
category `requires-automatic`, off by default, because javac 25 reports
`compiler.warn.requires.automatic` there.

## REQ-6780

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/descriptor_warnings.rs]

When a `requires transitive` names an automatic module, the module-graph
stage MUST report the warning J25043 RequiresTransitiveAutomaticModule
at the required name, in javac's lint category
`requires-transitive-automatic`, on by default, and not J25042, because
javac 25 reports only `compiler.warn.requires.transitive.automatic`
there.

## REQ-6785

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs,
  tests/diagnostics/java/25-modules/ModuleInfoWithoutModule.java,
  tests/diagnostics/java/25-modules/ModuleInfoWithoutModule_declares_a_type.java,
  tests/diagnostics/java/25-modules/ModuleInfoWithoutModule_declares_a_type_negative.java,
  tests/diagnostics/java/25-modules/ModuleInfoWithoutModule_package_only.java,
  tests/diagnostics/java/25-modules/ModuleInfoWithoutModule_single_module_negative.java]

When a `module-info.java` that the project model places in a module's
directory on a module source path declares no module, the module
analysis MUST report J25044 ModuleInfoWithoutModule at its first
top-level declaration, or at its end when it holds none. javac 25 enters
each compilation unit of a module source path as its directory's module
and reports `compiler.err.expected.module` at that position for a
`module-info.java` without a module declaration in its multi-module mode
alone (`Modules.enterModule`), and accepts the file when it compiles a
single module.

## REQ-6787

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_imports.rs,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotReadUnnamed.java,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotReadUnnamed_added_negative.java,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotReadUnnamed_incubator_negative.java,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotReadUnnamed_module_path_without_jdk.java]

When a file of the unnamed module declares `import module M;` and `M` is
a JDK module or a module on its compilation's module path that the
unnamed module doesn't read, because neither javac's default root
modules within `--limit-modules`, nor a module `--add-modules` names,
nor their closure over `requires` holds it, the module analysis MUST
report J25045 ImportModuleDoesNotReadUnnamed at the import. javac 25's
`TypeEnter.doModuleImport` reports
`compiler.err.import.module.does.not.read.unnamed` there when the
unnamed module's `readModules`, which `Modules.setupAllModules` computes
from those roots, lack `M`.

## REQ-6793

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_importer_outside_module_directory.java,
  tests/diagnostics/java/25-modules/NotInModuleOnModuleSourcePath.java,
  tests/diagnostics/java/25-modules/NotInModuleOnModuleSourcePath_single_module_negative.java]

When a Java source file that declares no module and holds at least one
declaration compiles with javac options that name a
`--module-source-path`, and no placement and no module descriptor owns
the file, the module analysis MUST report J25046
NotInModuleOnModuleSourcePath at the file's first token. javac 25's
`Modules.setCompilationUnitModules` reports
`compiler.err.not.in.module.on.module.source.path` there in its
multi-module mode, for a compilation unit no module source path location
holds and whose package belongs to no unnamed-module class.

## REQ-6795

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/exported_api_origins.rs,
  tests/diagnostics/java/25-modules/ExportedApiTypeNotExported.java,
  tests/diagnostics/java/25-modules/ExportedApiTypeNotExported_002.java,
  tests/diagnostics/java/25-modules/ExportedApiTypeNotExported_003.java]

When the exported API of a named module names a class of the class path,
in a compilation whose javac options name a module path or place the
file on a module source path, the module analysis MUST report the
warning J25021 ExportedApiTypeNotExported at the name, naming the
unnamed module, in javac's lint category `exports`. javac 25's
`Check.checkLeaksNotAccessible` calls `checkVisible`, which finds no
`exports` of the class's package in the unnamed module and reports
`compiler.warn.leaks.not.accessible.unexported`.

## REQ-6796

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a build module's javac arguments pass
`--patch-module <module>=<dir>(:<dir>)*` and the project model states no
module placement for it, the analysis MUST place each Java file of that
build module under one of the directories in `<module>`, as javac's
`Modules.setCompilationUnitModules` places a compilation unit its patch
location holds.

## REQ-6836

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/module_layouts.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_placement.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_source_paths.rs,
  tests/crates/vlie-workspace-tests/tests/it/source_paths.rs,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath.java,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath_class_output_dir_negative.java,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath_compiled_descriptor.java,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath_descriptor_below_root_negative.java,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath_mixed_scope_negative.java,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath_outside_class_output_dir.java,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath_own_source_path.java,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath_root_output_dir_negative.java,
  tests/diagnostics/java/25-modules/FileNotOnSourcePath_sibling_source_path_negative.java]

When a compilation that no module source path places is given a source
path and compiles a named module, because it compiles a
`module-info.java` or an entry of its source path holds one at its root,
the module analysis MUST report J25047 FileNotOnSourcePath at the first
token of each compiled file, the descriptor included, that lies under no
entry of the source path, that no placement patches into a module, and
that lies outside the compilation's class output directory (`-d`). javac
25's `Modules.setCompilationUnitModules` calls `checkSourceLocation` for
each compilation unit in that case and reports
`compiler.err.file.sb.on.source.or.patch.path.for.module` for one the
source path, the patch location and the class output don't contain; an
empty source path given as `-sourcepath ""` counts as given. An empty
`-d` operand identifies the build working directory and exempts files
under that directory as `-d .` does. The source path is the
compilation's own: a sibling compilation of the same build module that
is given another source path, an empty one or none MUST get its verdict
from that one.

## REQ-6838

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-5222]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/exported_api.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/25-modules/ExportedApiTypeNotAccessible_generic_record_overload.java]

When an exported record in a package exported without a `to` clause by a
named module declares no explicit non-compact canonical constructor (a
constructor whose parameters' erased types match the record's
components), the module-graph stage MUST check each record component's
type — including any nested type argument, wildcard bound, or array
element type within it — and each of its `@Documented` annotations whose
`@Target` (as stated in the annotation's source or class file) admits a
parameter or a type use or is absent for exported-API accessibility
leaks, and MUST check no record component otherwise, because javac 25's
`Check.checkLeaksNotAccessible` scans a record's header only as the
parameters of the canonical constructor `TypeEnter` generates (implicit
or compact), which keep only component annotations applicable to a
parameter, and scans no generated accessor or field. A constructor of
the components' arity whose parameter types do not all resolve counts as
the canonical constructor, so an unresolved name never adds a report.
