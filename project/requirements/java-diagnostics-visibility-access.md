---
artifact: requirements
topic: java-diagnostics-visibility-access
revised: 2027-01-02
---

# Java Diagnostics Visibility Access requirements

## REQ-4300

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/04-visibility-and-access/InaccessibleMember.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_002.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_003.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_kotlin_object_constructor.java]

When a field access or method call resolves to a source member that is
`private` and declared in a different file, or package-private and
accessed from a different package, the type inference MUST report J04001
InaccessibleMember.

## REQ-4301

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_002.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_003.java]

When a file in a named module explicitly imports, or names by its
qualified name, a source or bytecode type owned by a different named
module that the importing module reads but that does not export the
type's package to it, the semantic analysis MUST report J04002
TypeNotVisibleAcrossModule.

## REQ-4302

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/04-visibility-and-access/PackageNotVisible.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotVisible_003.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotVisible_all_unnamed_unresolved.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotVisible_all_unnamed_resolved_negative.java]

When a file in a named module explicitly imports, or names by its
qualified name, a source or bytecode type owned by a different named
module that the importing module does not read, the semantic analysis
MUST report J04003 PackageNotVisible.

## REQ-4303

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/04-visibility-and-access/InaccessibleEnclosingType.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleEnclosingType_002.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleEnclosingType_003.java]

Type inference MUST report J04004 InaccessibleEnclosingType when a
member is reached through a source nested type that is not visible from
the use site, or when accessing `.length` on an array whose innermost
element class is a source class not visible from the use site.

Because an array type's members belong to the scope of its element class
(JLS 10.7, 6.6.1), both cases correspond to javac 25's
`compiler.err.not.def.access.class.intf.cant.access` diagnostic.

## REQ-4304

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlied-tests/tests/it/toolchain_engine.rs,
  tests/diagnostics/java/04-visibility-and-access,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_corrupt_header.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_corrupt_member_class_import.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_corrupt_unused_negative.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_enclosing_class.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_enclosing_class_body.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_enclosing_class_expression.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_enclosing_class_import.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_enclosing_class_import_on_demand.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_enclosing_class_static_import.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_enclosing_class_static_on_demand.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_missing_member_class.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_missing_member_class_creation.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_missing_member_class_import.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_missing_member_class_inherited.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_not_a_class_file.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_not_a_class_file_local.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_supplied_member_class_negative.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_truncated_constant_pool.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_truncated_header.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_unreadable_jar_entry.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_wrong_class.java]

When a Java file names a class whose class file, in the copy its
compilation reads, fails to load because it is corrupt, truncated, or
unreadable, or a member class that a class file declares and no class
file supplies, the analyzer MUST report J04005 CannotAccessClassFile.
Where such a class qualifies a name in a type reference, an expression
or an import, the analyzer MUST report J04005 for the first such class,
at the `.` that selects it, and nothing else about the name. A Kotlin
single-type import of a classpath class whose class file fails to load
MUST report K06013.

## REQ-4305

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/service_access.rs,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleTypeViaQualifiedChain.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_import_of_a_member_type.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_import_on_demand_and_static.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_service_name.java,
  tests/diagnostics/java/04-visibility-and-access/ServiceImplementationNotPublic_other_module_negative.java]

When a bare or imported type reference, or a non-leading qualifier
segment of a dotted name (such as `Hidden` in `a.Hidden.field`),
resolves to a type whose access modifier forbids use from the use site,
the analyzer MUST report J04006 InaccessibleType in a Java file or
K04004 in a Kotlin file exactly once per reference. When a Java
declaration or expression names a package-private top-level class of
another package by its package-qualified name (`p.C`), the semantic
analysis MUST report J04006 InaccessibleType at the name, because javac
25 reports `compiler.err.not.def.public.cant.access` there (JLS 6.6.1).
It MUST report J04006 at a single-type import of such a class as well,
beside each use of the imported name. An import that goes through a
member class that is private, or protected or package-private in another
package, MUST report J04006 at that class, because javac reads an import
from outside every class (`compiler.err.report.access`, JLS 6.6.1, 7.5).
An on-demand import from a package-private top-level class of another
package MUST report J03002 PackageDoesNotExist instead, as javac reads
the class's name as a package. A module declaration stands in no package
and no class, so a service its `uses` or `provides` names, and an
implementation of another module, MUST report J04006 at the name when
the class or one around it isn't public, because javac 25 reports the
same errors there (JLS 7.7.3, 7.7.4).

## REQ-4306

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

The analyzer MUST NOT report a member or type that resolves but is
inaccessible as an unresolved symbol; it keeps the binding and reports
only the access violation.

## REQ-4307

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]

When a Java file names, in a type position, a creation or a static
qualifier, a top-level class whose name differs from the name of the
other source file that declares it, the semantic analysis MUST report
the warning J04007 AuxiliaryClassUse at the class's name, in javac's
lint category `auxiliaryclass`, off by default, because javac 25 reports
`compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file`
there under `-Xlint:auxiliaryclass` (JLS 7.6).

## REQ-5433

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/service_access.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/service_providers.rs,
  tests/diagnostics/java/04-visibility-and-access/ServiceImplementationNotPublic_member_class.java,
  tests/diagnostics/java/04-visibility-and-access/ServiceImplementationNotPublic_other_module_negative.java,
  tests/diagnostics/java/04-visibility-and-access/ServiceImplementationNotPublic_provider_method.java]

When a `provides... with` implementation of the providing module isn't
public, whether or not it declares a public static `provider()` method,
the module graph MUST report J04008 ServiceImplementationNotPublic at
the implementation's name, because javac 25 reports
`compiler.err.not.def.public` there (JLS 7.7.4).

## REQ-5461

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/crates/vlie-jpms-tests/tests/it/module_resolution.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_visibility.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_visibility.rs,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_added_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_required_by_added_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_002.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_incubator.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_incubator_release_21.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_incubator_release_27_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_release_10.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_release_10_added_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_star_import_of_module_path_package.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_star_import_of_package_class_path_holds_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_star_import_of_package_own_sources_hold_negative.java]

When a file of the unnamed module names, by an import or a qualified
type name, a type of a module on its compilation's module path, or of a
system module of the JDK descriptors its compilation's release or
platform selects, that the unnamed module doesn't read, because neither
javac's default root modules, nor a module `--add-modules` names, nor
their closure over `requires` holds it, the module analysis MUST report
J04009 PackageNotReadFromUnnamed at the name. javac 25 resolves the
unnamed module's modules from those roots (`Modules.setupAllModules`),
and `Resolve.inaccessiblePackageReason` reports
`compiler.err.package.not.visible` with the fragment
`not.def.access.does.not.read.from.unnamed` for a package of a module
its `readModules` lack.

## REQ-5463

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_add_exports_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_exported_to_another_module.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_002.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_negative_001.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_package_a_patch_archive_adds.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_package_a_patch_archive_adds_add_exports_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_star_import_of_package_own_sources_hold_negative.java]

When a file of the unnamed module names, by an import or a qualified
type name, a type of a JDK or module-path module that the unnamed module
reads but that exports the type's package neither to all modules nor,
through `--add-exports`, to `ALL-UNNAMED`, the module analysis MUST
report J04010 PackageNotExportedToUnnamed at the name. javac 25's
`Resolve.inaccessiblePackageReason` reports
`compiler.err.package.not.visible` there, with the fragment
`not.def.access.not.exported.to.module.from.unnamed` when the module
exports the package to some named module and
`not.def.access.not.exported.from.unnamed` when it exports it to none.

## REQ-5550

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/member_access.rs,
  tests/crates/vlie-analysis-modules-tests/tests/it/module_visibility.rs,
  tests/crates/vlie-jpms-tests/tests/it/module_visibility.rs,
  tests/diagnostics/java/04-visibility-and-access/MemberOfUnreadModule.java,
  tests/diagnostics/java/04-visibility-and-access/MemberOfUnreadModule_jdk_module.java,
  tests/diagnostics/java/04-visibility-and-access/MemberOfUnreadModule_read_negative.java,
  tests/diagnostics/java/04-visibility-and-access/MemberOfUnreadModule_value_declared_here_negative.java,
  tests/diagnostics/java/04-visibility-and-access/MemberOfUnreadModule_value_of_a_read_module.java,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_unread_jdk_class_named_by_class_path_signature.java]

When a method call or field access, in a method, constructor, or
initializer body, a field initializer, or an annotation value, goes
through an expression, not a type name, whose static type is a class of
a module the code's module doesn't read, the module analysis MUST report
J04011 MemberOfUnreadModule at the member selection: a named module that
doesn't read the class's named module through its `requires`, a named
module reading a class of the unnamed module without
`--add-reads...=ALL-UNNAMED`, or the unnamed module reading a module
outside the modules javac resolves for it. javac 25's
`Resolve.AccessError.getDiagnostic` reports
`compiler.err.not.def.access.class.intf.cant.access.reason` there with
the fragment `inaccessiblePackageReason` gives,
`not.def.access.does.not.read`, `.does.not.read.unnamed` or
`.does.not.read.from.unnamed`. In the unnamed module this holds only
where a class of a named module declares the call or field access that
produces the expression: javac reads a class-path class's signature in
the unnamed module, never finds a class there that the unnamed module
can't see, and reports `compiler.err.cant.access` at the call instead,
so J04011 MUST NOT be reported there and J04012 SignatureClassNotFound
is reported in its place (REQ-9902). A value declared in the code's own
module with a class the module can't see has javac's erroneous type,
reported where the declaration names the class, so a member reached
through it MUST NOT report J04011 or J04002.

## REQ-6033

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse.java,
  tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse_annotation.java,
  tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse_annotation_negative.java]

The semantic analysis MUST report J04007 AuxiliaryClassUse at each
auxiliary class selected by a qualified name, including its qualifier
classes, and MUST NOT report it for a simple name declared by a type
parameter in scope, because javac 25 attributes every class along a
qualified selection and resolves a shadowed simple name to the type
variable (JLS 6.4.1). For example, `Helper.Inner` reports `Helper`,
whereas `interface S<Input> { Input next(); }` reports nothing for
`Input`.

## REQ-6034

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse.java,
  tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse_annotation.java,
  tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse_annotation_negative.java]

For an annotation on a non-local Java class declaration or a class named
raw in its `extends` or `implements` clause, the semantic analysis MUST
report J04007 AuxiliaryClassUse unconditionally when another compilation
(or another build module where files have no compilation) declares the
auxiliary class, and, when the same compilation declares it, only when a
class declared earlier in the same file that does not name the class
itself names the auxiliary class in its header or member signatures,
because javac 25 checks those header names in `TypeEnter.HierarchyPhase`
before marking same-compilation classes auxiliary in
`TypeEnter.HeaderPhase` (making same-compilation warnings depend on file
order) while marking cross-compilation class files auxiliary immediately
in `ClassReader` from their `SourceFile` attribute. For example,
`@Marker class U extends Base` reports neither same-compilation
auxiliary name when no earlier class in the same file names them.

## REQ-6035

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse.java,
  tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse_annotation.java,
  tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse_annotation_negative.java]

For each auxiliary class selected by a Java import statement's name, the
semantic analysis MUST report J04007 AuxiliaryClassUse only when another
compilation (or another build module where files have no compilation)
declares the auxiliary class, because javac 25 checks imports in
`TypeEnter.ImportsPhase` before any same-compilation class header is
marked auxiliary and reads cross-compilation classes from class files
whose `SourceFile` attribute `ClassReader` marks auxiliary immediately.
For example, a test compilation's
`import io.vavr.collection.RedBlackTreeModule.Node;` reports
`RedBlackTreeModule` when the main compilation declares it, whereas the
same import inside the main compilation reports nothing.

## REQ-6928

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-5463]
- tests: [crates/frontend/vlie-binary-archives/src/automatic_module.rs,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_add_exports_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_exported_to_another_module.java]

A class directory on a compilation's module path MUST be read as an
explicit module, with the name and the directives of its
`module-info.class`, when it holds one, and as no module when it
doesn't, never as an automatic module named after the directory, because
javac 25's `Locations.ModulePathLocationHandler.inferModuleName` takes a
directory as a module only through its `module-info.class` and reads an
exploded module's descriptor for its name, so a package the exploded
module keeps stays invisible to the unnamed module and J04010 reports a
use of it.

## REQ-9994

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/member_access.rs,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_unexported_jdk_class_named_by_class_path_signature.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_002.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_003.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_member_in_field_initializer.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_external_signature_creation_and_reference.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_member_through_a_local_of_module_path_class_from_unnamed.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_member_through_module_path_class_from_unnamed.java]

When a method call or field access, in a method, constructor, or
initializer body, a field initializer, or an annotation value, goes
through an expression, not a type name, whose static type is a class of
a module the code's module reads but whose package that module doesn't
export to it, the module analysis MUST report J04002
TypeNotVisibleAcrossModule at the member selection. javac 25's
`Resolve.AccessError.getDiagnostic` reports
`compiler.err.not.def.access.class.intf.cant.access.reason` there with
the fragment `not.def.access.not.exported` or
`not.def.access.not.exported.to.module`, or their `.from.unnamed` forms.
In the unnamed module this holds only where a class of a named module
declares the call or field access that produces the expression: javac
reads a class-path class's signature in the unnamed module, never finds
a class there that the unnamed module can't see, and reports
`compiler.err.cant.access` at the call instead, so J04002 MUST NOT be
reported there and J04012 SignatureClassNotFound is reported in its
place (REQ-9902).

## REQ-9902

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-modules-tests/tests/it/member_access.rs,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_class_named_by_two_signatures_reported_once.java,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_class_path_signature_class_exported_negative.java,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_class_path_signature_through_a_local.java,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_field_read_checked_against_its_context.java,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_field_read_of_class_path_signature.java,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_unexported_jdk_class_named_by_class_path_signature.java,
  tests/diagnostics/java/04-visibility-and-access/SignatureClassNotFound_unread_jdk_class_named_by_class_path_signature.java]

When code of the unnamed module at Java 9 or later calls a method or
reads a field that a class file of the class path declares, or a source
of the unnamed module another compilation compiles, and the expression's
static type is a class of a JDK or module-path module whose package the
unnamed module can't see, because it doesn't resolve the module or the
module exports the package neither to all modules nor through
`--add-exports ...=ALL-UNNAMED`, the module analysis MUST report J04012
SignatureClassNotFound at the `(` of the call's argument list, or, for a
field read, at the `.` of the member selection that reads the field's
value, else at the field read's own `.`, once per class in a file. javac
25 completes that signature in the unnamed module, where `ClassFinder`
finds no class file for the class, and reports
`compiler.err.cant.access` with `compiler.misc.class.file.not.found`
there. The expression, and a local it initializes, then has javac's
erroneous type, so a member reached through either MUST NOT report
J04011 or J04002.
