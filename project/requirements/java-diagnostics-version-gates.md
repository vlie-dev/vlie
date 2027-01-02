---
artifact: requirements
topic: java-diagnostics-version-gates
revised: 2026-12-19
---

# Java Diagnostics Version Gates requirements

## REQ-5250

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs]

When a text block appears and the target Java version is below 15, the
syntax analysis MUST report J27001 TextBlockBelowMinVersion.

## REQ-5251

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs]

When a record declaration appears and the target Java version is below
16, the syntax analysis MUST report J27002 RecordBelowMinVersion.

## REQ-5252

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/diagnostics/java/27-version-gates/SealedClass.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_invalid_permits_clause.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_non_sealed_modifier.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_omitted_subtype.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_permits_on_unsealed_interface.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_permits_without_modifier.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_sealed_modifier.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_unread_permits_entries.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_unread_permits_entries_interface.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_unresolved_permits_entry.java]

When a `permits` clause appears on a class or interface declared
`sealed` or `non-sealed` and the target Java version is below 17, the
syntax analysis MUST report J27003 SealedClassBelowMinVersion.

When a `permits` clause appears on a class or interface, with either
modifier or neither, and the release reads no such clause, the syntax
analysis MUST report J01021 ExpectedLBrace where the clause starts,
because javac 25 reports `compiler.err.expected` there.

## REQ-5253

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs]

When a type or record pattern outside any switch label is the operand of
`instanceof` and the target Java version is below 16, the syntax
analysis MUST report J27004 PatternMatchingInstanceofBelowMinVersion.

## REQ-5254

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs]

When a switch expression appears and the target Java version is below
14, the syntax analysis MUST report J27005
SwitchExpressionBelowMinVersion.

## REQ-5255

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs]

When a type or record pattern appears in a switch label and the target
Java version is below 21, the syntax analysis MUST report J27006
PatternMatchingSwitchBelowMinVersion.

## REQ-5256

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

The parser MUST accept every version-gated Java construct regardless of
the target version, leaving the version check to the syntax analysis.

## REQ-5257

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_features.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_inner_and_underscore.rs,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_prologue_before_this_call_below_release_25.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_expression_resource_below_release_9.java,
  tests/diagnostics/java/27-version-gates/FeatureBelowMinVersion_static_member_of_enum_and_switch_inner_class.java,
  tests/diagnostics/java/27-version-gates/FeatureBelowMinVersion_qualified_string_constant_negative.java,
  tests/diagnostics/java/27-version-gates/FeatureBelowMinVersion.java]

A Java source construct that a feature-table row without a code of its
own gates, used in a module whose release is below the row's release,
MUST report J27014 FeatureBelowMinVersion naming the feature and the
release, because javac 25 rejects each with
`compiler.err.feature.not.supported.in.source` or the key the row's
feature has, such as `compiler.err.local.enum`, and the parser accepts
the construct at every release.

## REQ-5260

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When the target release is below 10, a local variable, `for` variable or
resource declared with the type `var` MUST take the type the simple name
`var` resolves to, so the unresolved type name is reported when it
resolves to none, because javac 25 reads `var` there as an ordinary type
name, so `var x = 1;` is `compiler.err.cant.resolve.location` under
`--release 8` and is accepted when a class named `var` is in scope.

## REQ-5262

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/restricted.rs,
  tests/diagnostics/java/27-version-gates/RestrictedTypeNameBelowRelease_parameterized_qualifier.java]

When the target release is below 10 and a type declaration or type use
is named by the simple name `var`, or when the target release is below
14 and one is named `yield`, the CST validator MUST report the warning
J27015 RestrictedTypeNameBelowRelease (always on) at the name, except
for the type created by a class instance or array creation expression,
the type of a class literal, the type qualifying a method reference, and
a type listed in a `throws` clause, because javac 25 reports
`compiler.warn.restricted.type.not.allowed` everywhere else while
accepting the code (JLS 3.9). For example, `var[] a = new var[1];`
produces one warning at the declaration's type, whereas a type argument
of an excepted type (such as `ArrayList<var>::new`) remains a checked
type use and MUST still report J27015.

## REQ-5263

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/restricted.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs]
- elaborates: [REQ-9720]

When `_` is a declared name or a name reference and the target release
is 8, the CST validator MUST report the warning J27017
UnderscoreIdentifierBelowRelease9 at it, always on, because javac 25
reports `compiler.warn.underscore.as.identifier` there and accepts the
code (JLS 3.9).

## REQ-5264

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/restricted.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs]
- elaborates: [REQ-9720]

When the target release is below 16 and a type declaration or type use
is named by the simple name `record`, or when the target release is
below 17 and one is named `sealed` or `permits`, the CST validator MUST
report the warning J27016 FutureRestrictedTypeName (always on) at the
name, except for the type created by a class instance or array creation
expression, the type of a class literal, the type qualifying a method
reference, and a type listed in a `throws` clause, because javac 25
reports `compiler.warn.restricted.type.not.allowed.preview` everywhere
else while accepting the code (JLS 3.9). For example,
`record[] a = new record[1];` produces one warning at release 13,
whereas a type argument of an excepted type (such as
`ArrayList<record>::new`) remains a checked type use and MUST still
report J27016.

## REQ-5265

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-9720]
- tests: [tests/crates/vlie-hir-tests/tests/it/lower_java_misc_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/spelling_tests.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/restricted.rs,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_legacy_yield.java,
  tests/diagnostics/java/19-control-flow-jumps/YieldCallRelease17.java,
  tests/diagnostics/java/27-version-gates/YieldCallRelease11.java,
  tests/layers/items/java/YieldCallRelease11.java]

When the target release is below 14 and a statement is `yield` followed
by a parenthesized expression, the CST validator MUST report the warning
J27018 FutureYieldStatement at `yield` in place of the error J19005,
always on, because javac 25 reads the statement as an unqualified call
of a method named `yield` there and reports
`compiler.warn.invalid.yield` (JLS 3.9, 14.21). HIR lowering MUST
represent the parenthesized form outside a switch expression as an
unqualified call with one argument at releases below 14. Its invocation
position, argument sites, lambda argument classification, and callee
spelling MUST follow the rules for other unqualified method calls.

## REQ-5267

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/27-version-gates/PreviewApiDisabled.java,
  tests/diagnostics/java/27-version-gates/PreviewApiDisabled_preview_enabled_negative.java]

When code in a module that doesn't enable preview features names a type,
or invokes a constructor or method or reads a field, that its class file
marks a preview API and not a reflective one, the analysis MUST report
the error J27019 PreviewApiDisabled at the name, because javac 25
rejects that use with `compiler.err.is.preview` (JLS 1.5).

## REQ-5327

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When the keyword `assert` stands where a declaration's name belongs, the
parser MUST report J27020 AssertAsIdentifier at it and read it as the
name, at every release Vlie supports, because `assert` is a keyword from
Java 1.4 on and javac 25 reports `compiler.err.assert.as.identifier`
there.

## REQ-5328

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When the keyword `enum` stands where a declaration's name belongs, the
parser MUST report J27021 EnumAsIdentifier at it and read it as the
name, at every release Vlie supports, because `enum` is a keyword from
Java 5 on and javac 25 reports `compiler.err.enum.as.identifier` there.

## REQ-5355

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse_boxed_component_widened.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse_case_pattern.java]

When preview features and the `preview` lint are on at a release that
has primitive types in patterns only as a preview, and a nested pattern
of a record pattern tests a type that differs from the record component
it matches with at least one of the two being primitive and the pair
castable—including when the record component's box type reaches the
primitive pattern type by unboxing and widening (for example, `long` for
an `Integer` component)—the analysis MUST report J27022
PreviewFeatureUse at the nested pattern, matching javac 25's
`Attr.visitRecordPattern` and `Attr.checkCastablePattern`
(`compiler.warn.preview.feature.use.plural`).

## REQ-5356

- class: functional
- status: approved
- revised: 2026-11-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse_boxed_component_widened.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse_case_pattern.java]

When a Java file in a project with preview on, at a release that has
primitive types in patterns only as a preview, switches on a `boolean`,
`long`, `float` or `double`, labels a case with a constant of one of
those types or a pattern of a primitive type, or tests a primitive
operand or a primitive type with `instanceof`, the semantic analysis
MUST report J27022 PreviewFeatureUse at each such place, where javac 25
reports `compiler.warn.preview.feature.use.plural`: at the parenthesized
selector, at the constant or pattern, at the operand and at the
`instanceof` pattern.

## REQ-5357

- class: functional
- status: approved
- revised: 2026-11-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse_boxed_component_widened.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureUse_case_pattern.java]

The analysis MUST NOT report J27022 PreviewFeatureUse unless the project
enables its `preview` lint, because javac 25 turns its `preview`
category off by default when preview is enabled and prints a note in the
warning's place.

## REQ-5401

- class: functional
- status: approved
- revised: 2026-11-30
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/restricted.rs,
  tests/diagnostics/java/01-syntax/ExpectedRParen_try_resource_declarators_var_release_nine.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_below_release_10_negative.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_below_release_10_negative.java]

When Java source below release 14 names the type `yield` in a type use,
the analysis MUST report the warning J27023 RestrictedTypeReference at
the type, beside J27015, because javac 25's resolution warns of the
reference with `compiler.warn.illegal.ref.to.restricted.type`, and a
declaration of a type `yield` has J27015 alone.

## REQ-5417

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/27-version-gates/PreviewApiReflectiveUse.java,
  tests/diagnostics/java/27-version-gates/PreviewApiReflectiveUse_import_only_negative.java,
  tests/diagnostics/java/27-version-gates/PreviewApiReflectiveUse_preview_enabled_negative.java]

When a type, member or constructor outside an import is one its class
file marks `@PreviewFeature(reflective = true)`, the analysis MUST
report the warning J27024 PreviewApiReflectiveUse at its name, in
javac's lint category `preview`, on by default in a module that doesn't
enable preview features and on only when the configuration turns it on
in one that does. javac 25's `Check.checkPreview` reports
`compiler.warn.is.preview.reflective` there through `warnPreviewAPI`,
which import suppression skips, and javac enables the `preview` category
with no `-Xlint` option only while preview is off.

## REQ-6810

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_features.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_inner_and_underscore.rs,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_after_failed_parse.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_force_preview.java]

When a module compiles with `-XDforcePreview`, the version gates MUST
treat every feature of the feature table that the release has as a
preview feature: with preview off they report J27011
PreviewFeatureDisabled at the first use of each feature in a file, and
with `--enable-preview` they report J27022 PreviewFeatureUse at every
use, because javac 25's `Preview.isPreview` returns `true` for every
feature under the option and `JavacParser.checkSourceLevel` then reports
`compiler.err.preview.feature.disabled` or warns
`compiler.warn.preview.feature.use`.

## REQ-6816

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_after_failed_parse.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_force_preview.java]

When a module compiles with `-XDforcePreview` and a switch's selector is
of a type no switch took before release 21, the semantic stage MUST
report J27011 PreviewFeatureDisabled at the file's first such
parenthesized selector with preview off, and J27022 PreviewFeatureUse at
every such selector with `--enable-preview` and the `preview` lint on,
while the gates of an unconditional pattern and of a type that isn't
reifiable in `instanceof` stay as they are without the option, because
javac 25's `Attr.handleSwitch` checks the selector through
`Preview.checkSourceLevel`, which `Preview.isPreview` answers `true` for
under the option, while `Attr.visitTypeTest` checks the two `instanceof`
features through `Feature.allowedInSource` alone.

## REQ-6822

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/diagnostics/java/27-version-gates/RecordPattern.java]

Below release 21, the first record pattern of a file, in `instanceof` or
in a `case` label, MUST fire J27007 RecordPatternsBelowMinVersion at its
outermost record pattern, because javac 25's `JavacParser.parsePattern`
calls `checkSourceLevel(Feature.RECORD_PATTERNS)` when it reads one,
which reports `compiler.err.feature.not.supported.in.source.plural` once
per file.

## REQ-6823

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_inner_and_underscore.rs,
  tests/diagnostics/java/27-version-gates/UnnamedVariable.java]

From release 9 and below release 22, `_` written as a name or as a
reference MUST fire J27008 UnderscoreAsIdentifier at the `_`, because
javac 25's `JavacParser.ident` reports
`compiler.err.underscore.as.identifier` there once `_` is a keyword and
before unnamed variables let it declare one.

## REQ-6824

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/diagnostics/java/27-version-gates/ModuleImport.java]

Below release 25, the first `import module` declaration of a file MUST
fire J27009 ModuleImportsBelowMinVersion at the declaration, because
javac 25's `JavacParser.importDeclaration` calls
`checkSourceLevel(Feature.MODULE_IMPORTS)` when it reads `module` after
`import`, which reports
`compiler.err.feature.not.supported.in.source.plural` once per file.

## REQ-6825

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/diagnostics/java/27-version-gates/CompactSourceFile.java,
  tests/diagnostics/java/27-version-gates/CompactSourceFile_negative.java]

Below release 25, a compilation unit whose top level declares a method
or a field outside any class, the parser's implicitly declared class,
MUST fire J27010 CompactSourceFileBelowMinVersion at its first such
member, because javac 25's `JavacParser.parseCompilationUnit` calls
`checkSourceLevel(Feature.IMPLICIT_CLASSES)` there, which reports
`compiler.err.feature.not.supported.in.source.plural`.

## REQ-6826

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_inner_and_underscore.rs,
  tests/diagnostics/java/27-version-gates/UnderscoreNotAllowed.java,
  tests/diagnostics/java/27-version-gates/UnderscoreNotAllowed_modified_unnamed_patterns_negative.java,
  tests/diagnostics/java/27-version-gates/UnderscoreNotAllowed_negative.java]

From release 22, `_` used anywhere other than as the name of a local
variable, an exception parameter, a lambda parameter or a pattern
variable, or an unnamed pattern outside a record pattern, MUST fire
J27012 UnderscoreNotAllowed at the `_`, because javac 25's
`JavacParser.ident` and `JavacParser.parsePattern` report
`compiler.err.use.of.underscore.not.allowed` or
`compiler.err.use.of.underscore.not.allowed.non.variable` there.

## REQ-6827

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs,
  tests/diagnostics/java/27-version-gates/PrimitivePatternsUnsupported_void_type_pattern_negative.java,
  tests/diagnostics/java/27-version-gates/PrimitivePatternsUnsupported_after_failed_parse.java]

With preview off, the first use in a file of a primitive type in a
pattern, an `instanceof` or a `switch` over a primitive that isn't an
`int`-compatible switch, MUST fire J27013 PrimitivePatternsUnsupported
at that use, because javac 25's `Attr` calls
`Preview.checkSourceLevel(Feature.PRIMITIVE_PATTERNS)` there, which
reports `compiler.err.preview.feature.disabled.plural` with
`compiler.misc.feature.primitive.patterns` once per file while the
feature is a preview.
