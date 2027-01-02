---
artifact: requirements
topic: java-diagnostics-deprecation
revised: 2026-12-19
---

# Java Diagnostics Deprecation requirements

## REQ-5680

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_overrides.rs,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_import_qualifier.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse_after_a_noinspection_comment.java]

When the qualifier of a Java import — the names before the last of a
single-type or static import, or every name of an on-demand import —
selects a deprecated class that javac reads from a class file (the JDK's
or another compilation's) or a source class whose doc comment before its
first token carries the `@deprecated` tag, the analysis MUST report at
that selection the warning J30001 ForRemovalApiUse when the class is
deprecated for removal and J30002 DeprecatedApiUse otherwise, because
javac 25's `TypeEnter.doImport` attributes the qualifier with
`Attr.attribImportQualifier` outside the import suppression
`attribImportType` sets for the imported type alone, and
`Check.checkDeprecated` reports `compiler.warn.has.been.deprecated` or
`compiler.warn.has.been.deprecated.for.removal` there. Another source
class of the same compilation that only `@Deprecated` marks reports
nothing, because javac checks imports while entering the compilation's
classes and knows that annotation only when the class's file precedes
the importing file on its command line (javac 25.0.5 warns for
`import static p.Dep.f;` when `p/Dep.java` precedes the importing file
and not when it follows), an order a project's sources do not fix.

`import static p.Dep.f;`, `import static p.Dep.*;`, and
`import p.Dep.Inner;` report at `.Dep` for a tagged or class-file `Dep`;
`import p.Dep;` reports nothing.

## REQ-5698

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]

When a type position, an expression that names a type, or an import that
selects a class names a class of the Java Development Kit that javac
marks proprietary, the semantic analysis or the type inference MUST
report the warning J30003 InternalProprietaryApiUse at the type's last
name with the `.` that selects it, always on, except that the analysis
MUST NOT report J30003 InternalProprietaryApiUse in a compilation whose
javac options name a `--system` (including a build toolchain's
platform). A class is marked proprietary when a compilation at a source
level below 9 with no `--release` reads it from javac's own runtime
image and the compiler's `ct.properties` marks its package
`proprietary`, and otherwise when it is read from javac's own runtime
image and its package is one the module `jdk.unsupported` exports,
because javac 25's `Check.checkSunAPI` reports
`compiler.warn.sun.proprietary` only for the flag
`ClassFinder.getSupplementaryFlags` sets when `JRTIndex.isInJRT` finds
the class file in javac's own runtime image, and with `--system` naming
another image javac reports no `compiler.warn.sun.proprietary`.

## REQ-5699

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_overrides.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/construction_checks.rs,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_import_qualifier.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedUse_annotation_and_local_override.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse_after_a_noinspection_comment.java]

When a method of a named, local or anonymous class overrides a
deprecated method that javac's `Check.checkOverride` checks, the
implementation its class's superclass chain gives it or an interface
method its class implements directly or no superclass implements, or
when an explicit constructor invocation or an anonymous class creation
invokes a deprecated constructor, the semantic analysis or the type
inference MUST report J30001 ForRemovalApiUse for one deprecated for
removal and J30002 DeprecatedApiUse for an ordinary one the overriding
method doesn't share, at the method's name, the invocation's keyword, or
the creation's `new` and the anonymous class body's `{`, because javac
25's `Check.checkDeprecated` reports
`compiler.warn.has.been.deprecated.for.removal` or
`compiler.warn.has.been.deprecated` there.

## REQ-5722

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_import_qualifier.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse_after_a_noinspection_comment.java,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_overrides.rs]

When a file whose release is below 9 has a single-type import, the
semantic stage MUST report J30002 DeprecatedApiUse, or J30001
ForRemovalApiUse for a class deprecated for removal, at the selection of
each deprecated class the import's whole name selects that javac reads
from a class file, the JDK's or another compilation's, or that is a
source class whose doc comment before its first token carries the
`@deprecated` tag, the imported type included and each class of the
qualifier a second time, in javac's lint category `deprecation` or
`removal`, because javac 25 under `--release 8` attributes the imported
name with `TypeEnter.attribImportType` outside the import suppression it
sets only from release 9 (`DEPRECATION_ON_IMPORT`, JEP 211), so
`Check.checkDeprecated` reports `compiler.warn.has.been.deprecated`
there. An on-demand import reports only its qualifier, as at every
release. Another source class of the same compilation reports nothing
there, because javac checks the imports while it enters the
compilation's classes with completion off
(`TypeEnter.attribImportType`), so it knows a source class's
`@Deprecated`, which `TypeEnter`'s `HeaderPhase` reads, only when the
class's file came earlier on its command line (javac 25.0.5 warns for
`import a.M;` when `a/M.java` precedes the importing file and not when
it follows), an order a project's sources don't fix; the doc comment's
tag javac's parser reads first (`JavacParser.modifiersOpt`,
`Token.deprecatedFlag`), so it warns for that class in either order.

## REQ-5725

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-9904]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_overrides.rs,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_import_qualifier.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse_after_a_noinspection_comment.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_annotation_class_literal_qualifier.java]

When a class type outside an import qualifies the class it names with a
deprecated class, as `Old` in `Old.Inner` in a field, parameter, cast,
creation or annotation class literal, the semantic analysis MUST report
J30001 ForRemovalApiUse or J30002 DeprecatedApiUse for the qualifying
class at its name, or at its `.` when itself qualified, under the same
exemptions as the named class, because javac 25's `Attr.visitSelect`
attributes each class a qualified type name selects with `checkId`,
whose `Check.checkDeprecated` reports
`compiler.warn.has.been.deprecated.for.removal` or
`compiler.warn.has.been.deprecated` there.

## REQ-5726

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-9904]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_import_qualifier.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse_after_a_noinspection_comment.java,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_overrides.rs]

When a named, local or anonymous class implements, directly in its
`implements` clause or as an anonymous class's interface, an interface
whose abstract method is deprecated, and the implementation the class's
superclass chain gives that method comes from a superclass, as
`Object.hashCode()` implements an interface's deprecated `hashCode()`,
the semantic analysis MUST report J30001 ForRemovalApiUse or J30002
DeprecatedApiUse for the interface method at the class's keyword or the
anonymous class body's `{`, an ordinary deprecation only when the
implementation isn't deprecated and no declaration around the class is,
because javac 25's `Check.checkImplementations` runs `checkOverride` on
the pair and its `checkDeprecated` reports
`compiler.warn.has.been.deprecated.for.removal` or
`compiler.warn.has.been.deprecated` at the class; a pair whose methods
share an outermost class reports nothing.

## REQ-6840

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_annotation_element.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_anonymous_class_field_argument_negative.java]

When a doc comment before the first token of a Java source class,
interface, enum, record, annotation interface, constructor, method,
annotation element, field declaration or enum constant carries
`@deprecated` as a block tag, the analysis MUST treat the declaration,
and each declarator of a field declaration, as deprecated, and not for
removal, wherever it reads a declaration's deprecation, as if
`@Deprecated` marked it, and never for a tag in a doc comment after its
first token, such as one after an annotation, in a block or line
comment, inline as `{@deprecated}`, or as a longer word, because javac
25's parser sets `Flags.DEPRECATED` from `Token.deprecatedFlag` in
`modifiersOpt` and `enumeratorDeclaration`, and `Check.checkDeprecated`
and `Lint.augment` read that flag: a use outside the declaration's
outermost class gets J30002, and a use inside the declaration gets none.

## REQ-6844

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_overrides.rs,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_import_qualifier.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse_after_a_noinspection_comment.java]

When an annotation names an element of its annotation interface that is
deprecated, by `name = value` or as the elided `value` of a single
value, the semantic stage MUST report J30001 ForRemovalApiUse for an
element deprecated for removal and J30002 DeprecatedApiUse otherwise, at
the name, or at the value's javac position where `value =` is elided,
unless the annotation interface is declared in the annotation's own
outermost class, and, for J30002, unless a declaration around the
annotation is deprecated, because javac 25's
`Annotate.attributeAnnotationNameValuePair` resolves each element name
and runs `Check.checkDeprecated` on it at that name, which for an elided
`value` it makes at the value's position.

## REQ-9900

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_overrides.rs,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_annotation_class_literal_qualifier.java]

When a type named outside an import, a constructor invoked by a class
instance creation, or a method or field declared in source or in a class
file is marked `@Deprecated(forRemoval = true)`, and the use is outside
the outermost class that declares it, the analysis MUST report the
warning J30001 ForRemovalApiUse at the name, or at the creation for a
constructor, tagged Deprecated, in javac's lint category `removal`, on
by default, because javac 25 reports
`compiler.warn.has.been.deprecated.for.removal` for each of those uses
(JLS 9.6.4.6).

## REQ-9904

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_overrides.rs]

When a type named outside an import, a constructor, a method or a field
is deprecated but not for removal, and the use is neither inside the
outermost class that declares it nor inside a declaration that is itself
deprecated, the analysis MUST report the warning J30002 DeprecatedApiUse
at the name, or at the creation for a constructor, tagged Deprecated, in
javac's lint category `deprecation`, off by default, because javac 25
reports `compiler.warn.has.been.deprecated` there under
`-Xlint:deprecation` (JLS 9.6.4.6).

## REQ-9992

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/RestrictedMethodUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/RestrictedMethodUse_lint_off_negative.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/RestrictedMethodUse_negative.java]

When a method call or a method reference resolves to a method its class
file marks `@jdk.internal.javac.Restricted`, type inference MUST report
the warning J30004 RestrictedMethodUse at the call's member selection or
at the reference, in javac's lint category `restricted`, off by default.
javac 25's `ClassReader.attachAnnotations` sets the `RESTRICTED` flag of
a method annotated so, and `Attr.checkId` calls `Check.checkRestricted`,
which reports `compiler.warn.restricted.method` under
`-Xlint:restricted`.

## REQ-9999

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/NotInProfile.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/NotInProfile_imports.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/NotInProfile_larger_profile.java]

When a Java compilation at language level 8 or lower passes
`-profile compact1`, `compact2` or `compact3`, and a name in an import,
a declaration, a class literal or an expression names a class whose
`ct.sym` profile annotation is higher than that profile, the analysis
MUST report J30005 NotInProfile at the name's selection. javac 25's
`ClassReader.attachAnnotations` sets `NOT_IN_PROFILE` from
`jdk.Profile+Annotation`, and `Attr.checkId` calls `Check.checkProfile`,
which reports `compiler.err.not.in.profile` at each attributed name of a
class with that flag.
