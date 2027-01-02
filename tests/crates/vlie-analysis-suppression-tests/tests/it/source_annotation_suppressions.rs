// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_analysis_suppression::suppression::{
    Suppression, SuppressionSource, silenced_at, suppressions,
};
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_salsa::TestDb;

const JAVA_STRING_STUB: &str = "package java.lang; public final class String {}";
const JAVA_SUPPRESS_WARNINGS_STUB: &str =
    "package java.lang; public @interface SuppressWarnings { String[] value(); }";
const JAVA_DEPRECATED_STUB: &str = "package java.lang; public @interface Deprecated {}";
const ANDROID_SUPPRESS_LINT_STUB: &str =
    "package android.annotation; public @interface SuppressLint { String[] value(); }";
const KOTLIN_SUPPRESS_STUB: &str =
    "package kotlin\nannotation class Suppress(vararg val names: String)\n";

fn java_suppressions(source: &str) -> Vec<Suppression> {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    suppressions(db.db(), file).to_vec()
}

fn kotlin_suppressions(source: &str) -> Vec<Suppression> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    suppressions(db.db(), file).to_vec()
}

fn names_of(suppression: &Suppression) -> Vec<&str> {
    suppression.names.iter().map(SmolStr::as_str).collect()
}

fn slice_of<'a>(source: &'a str, suppression: &Suppression) -> &'a str {
    let start = usize::from(suppression.scope.start());
    let end = usize::from(suppression.scope.end());
    &source[start..end]
}

fn offset_of(source: &str, needle: &str) -> TextSize {
    let pos = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing needle {needle:?} in:\n{source}"));
    TextSize::from(pos as u32)
}

#[test]
fn a_constant_edited_in_another_file_changes_what_an_annotation_names() {
    let mut java_db = TestDb::new();
    java_db.add_java(JAVA_STRING_STUB);
    let (names_file, _) =
        java_db.add_java("class Names { static final String NAME = \"rawtypes\"; }\n");
    let (use_file, _) =
        java_db.add_java("class Use { @SuppressWarnings(Names.NAME) void m() {} }\n");
    java_db.seal_workspace();

    let before = suppressions(java_db.db(), use_file);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].source, SuppressionSource::Java);
    assert_eq!(names_of(&before[0]), vec!["rawtypes"]);

    java_db.set_file_text(
        names_file,
        "class Names { static final String NAME = \"unchecked\"; }\n",
    );
    let after = suppressions(java_db.db(), use_file);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].source, SuppressionSource::Java);
    assert_eq!(names_of(&after[0]), vec!["unchecked"]);

    let mut kt_db = TestDb::new();
    let (kt_names, _) = kt_db.add_kotlin("object Names { const val NAME = \"rawtypes\" }\n");
    let (kt_use, _) = kt_db.add_kotlin("class Use { @Suppress(Names.NAME) fun m() {} }\n");
    kt_db.seal_workspace();

    let kt_before = suppressions(kt_db.db(), kt_use);
    assert_eq!(kt_before.len(), 1);
    assert_eq!(kt_before[0].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&kt_before[0]), vec!["rawtypes"]);

    kt_db.set_file_text(
        kt_names,
        "object Names { const val NAME = \"unchecked\" }\n",
    );
    let kt_after = suppressions(kt_db.db(), kt_use);
    assert_eq!(kt_after.len(), 1);
    assert_eq!(kt_after[0].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&kt_after[0]), vec!["unchecked"]);
}

#[test]
fn java_suppress_warnings_literal_array_named_and_parenthesized_forms() {
    let source = concat!(
        "class Forms {\n",
        "    @SuppressWarnings(\"rawtypes\") void single() {}\n",
        "    @SuppressWarnings({\"unchecked\", \"deprecation\"}) void braced() {}\n",
        "    @SuppressWarnings(value = \"serial\") void namedSingle() {}\n",
        "    @SuppressWarnings(value = {\"cast\", \"static\"}) void namedBraced() {}\n",
        "    @SuppressWarnings((\"rawtypes\")) void parenthesized() {}\n",
        "    @SuppressWarnings({((\"unchecked\")), (\"fallthrough\")}) void nestedParens() {}\n",
        "    @SuppressWarnings({}) void emptyArray() {}\n",
        "    @SuppressWarnings void markerOnly() {}\n",
        "}\n",
    );
    let found = java_suppressions(source);
    let expected: [(&str, &[&str]); 6] = [
        ("void single()", &["rawtypes"]),
        ("void braced()", &["unchecked", "deprecation"]),
        ("void namedSingle()", &["serial"]),
        ("void namedBraced()", &["cast", "static"]),
        ("void parenthesized()", &["rawtypes"]),
        ("void nestedParens()", &["unchecked", "fallthrough"]),
    ];
    assert_eq!(found.len(), expected.len());
    for (suppression, (sig, expected_names)) in found.iter().zip(expected) {
        assert_eq!(suppression.source, SuppressionSource::Java);
        assert_eq!(names_of(suppression), expected_names);
        assert!(slice_of(source, suppression).contains(sig));
    }
    for dropped in ["void emptyArray()", "void markerOnly()"] {
        assert!(!silenced_at(
            &found,
            DiagnosticKind::RawTypeUse,
            offset_of(source, dropped),
            Severity::Warning,
        ));
    }
}

#[test]
fn java_computed_arguments_concatenation_escapes_constants_and_non_constants() {
    let mut db = TestDb::new();
    db.add_java(JAVA_STRING_STUB);
    let source = concat!(
        "class Computed {\n",
        "    static final String PREFIX = \"raw\";\n",
        "    static final String FULL = PREFIX + \"types\";\n",
        "    static final int NUMBER = 42;\n",
        "    static String MUTABLE = \"rawtypes\";\n",
        "    @SuppressWarnings(\"raw\" + \"types\") void concatLiteral() {}\n",
        "    @SuppressWarnings(\"\\u0072awtypes\") void unicodeEscape() {}\n",
        "    @SuppressWarnings(\"\\162awtypes\") void octalEscape() {}\n",
        "    @SuppressWarnings(FULL) void sameClassConstant() {}\n",
        "    @SuppressWarnings(PREFIX + \"types\") void constantConcat() {}\n",
        "    @SuppressWarnings(NUMBER) void nonStringConstant() {}\n",
        "    @SuppressWarnings(MUTABLE) void nonFinalField() {}\n",
        "    @SuppressWarnings(UNRESOLVED_NAME) void unresolvedConstant() {}\n",
        "    @SuppressWarnings({UNRESOLVED_NAME, NUMBER, \"un\" + \"checked\", \"deprecation\"})\n",
        "    void mixedValidAndInvalid() {}\n",
        "}\n",
    );
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = suppressions(db.db(), file);
    let expected: [(&str, &[&str]); 6] = [
        ("void concatLiteral()", &["rawtypes"]),
        ("void unicodeEscape()", &["rawtypes"]),
        ("void octalEscape()", &["rawtypes"]),
        ("void sameClassConstant()", &["rawtypes"]),
        ("void constantConcat()", &["rawtypes"]),
        ("void mixedValidAndInvalid()", &["unchecked", "deprecation"]),
    ];
    assert_eq!(found.len(), expected.len());
    for (suppression, (sig, expected_names)) in found.iter().zip(expected) {
        assert_eq!(suppression.source, SuppressionSource::Java);
        assert_eq!(names_of(suppression), expected_names);
        assert!(slice_of(source, suppression).contains(sig));
    }
    for dropped in [
        "void nonStringConstant()",
        "void nonFinalField()",
        "void unresolvedConstant()",
    ] {
        assert!(!silenced_at(
            &found,
            DiagnosticKind::RawTypeUse,
            offset_of(source, dropped),
            Severity::Warning,
        ));
    }
}

#[test]
fn java_android_suppress_lint_forms_and_resolution() {
    let fallback_source = concat!(
        "class Fallback {\n",
        "    @SuppressLint(\"UnknownNullness\") void bare() {}\n",
        "    @android.annotation.SuppressLint({\"UnknownNullness\", \"NewApi\"}) void qualified() {}\n",
        "    @other.pkg.SuppressLint(\"UnknownNullness\") void wrongPackage() {}\n",
        "}\n",
    );
    let fallback = java_suppressions(fallback_source);
    assert_eq!(fallback.len(), 2);
    assert_eq!(fallback[0].source, SuppressionSource::AndroidLint);
    assert_eq!(names_of(&fallback[0]), vec!["UnknownNullness"]);
    assert!(slice_of(fallback_source, &fallback[0]).contains("void bare()"));
    assert_eq!(fallback[1].source, SuppressionSource::AndroidLint);
    assert_eq!(names_of(&fallback[1]), vec!["UnknownNullness", "NewApi"]);
    assert!(slice_of(fallback_source, &fallback[1]).contains("void qualified()"));

    let mut db = TestDb::new();
    db.add_java(ANDROID_SUPPRESS_LINT_STUB);
    db.add_java("package p; public @interface SuppressLint { String[] value(); }");
    let shadowed_source = concat!(
        "package p;\n",
        "class Shadowed {\n",
        "    @SuppressLint(\"UnknownNullness\") void shadowedBare() {}\n",
        "    @android.annotation.SuppressLint(\"UnknownNullness\") void explicitAndroid() {}\n",
        "}\n",
    );
    let (shadowed_file, _) = db.add_java(shadowed_source);
    let imported_source = concat!(
        "package q;\n",
        "import android.annotation.SuppressLint;\n",
        "class Imported { @SuppressLint(\"UnknownNullness\") void importedBare() {} }\n",
    );
    let (imported_file, _) = db.add_java(imported_source);
    db.seal_workspace();

    let shadowed = suppressions(db.db(), shadowed_file);
    assert_eq!(shadowed.len(), 1);
    assert_eq!(shadowed[0].source, SuppressionSource::AndroidLint);
    assert!(slice_of(shadowed_source, &shadowed[0]).contains("void explicitAndroid()"));

    let imported = suppressions(db.db(), imported_file);
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].source, SuppressionSource::AndroidLint);
    assert_eq!(names_of(&imported[0]), vec!["UnknownNullness"]);
}

#[test]
fn java_annotation_identity_shadowing_and_unresolved_fallback() {
    let unresolved_source = concat!(
        "class Unresolved {\n",
        "    @SuppressWarnings(\"rawtypes\") void bare() {}\n",
        "    @java.lang.SuppressWarnings(\"unchecked\") void qualifiedJavaLang() {}\n",
        "    @other.pkg.SuppressWarnings(\"rawtypes\") void wrongPackage() {}\n",
        "    @Unrelated(\"rawtypes\") void unrelatedName() {}\n",
        "}\n",
    );
    let unresolved = java_suppressions(unresolved_source);
    assert_eq!(unresolved.len(), 2);
    assert_eq!(names_of(&unresolved[0]), vec!["rawtypes"]);
    assert!(slice_of(unresolved_source, &unresolved[0]).contains("void bare()"));
    assert_eq!(names_of(&unresolved[1]), vec!["unchecked"]);
    assert!(slice_of(unresolved_source, &unresolved[1]).contains("void qualifiedJavaLang()"));

    let mut db = TestDb::new();
    db.add_java(JAVA_SUPPRESS_WARNINGS_STUB);
    db.add_java("package local; public @interface SuppressWarnings { String[] value(); }");
    db.add_java("package fake; public class SuppressWarnings {}");

    let local_source = concat!(
        "package local;\n",
        "class LocalShadow {\n",
        "    @SuppressWarnings(\"rawtypes\") void shadowedBySamePackage() {}\n",
        "    @java.lang.SuppressWarnings(\"unchecked\") void explicitJavaLang() {}\n",
        "}\n",
    );
    let (local_file, _) = db.add_java(local_source);

    let import_source = concat!(
        "package consumer;\n",
        "import fake.SuppressWarnings;\n",
        "class ImportShadow {\n",
        "    @SuppressWarnings(\"rawtypes\") void shadowedByImport() {}\n",
        "    @java.lang.SuppressWarnings(\"serial\") void explicitJavaLang() {}\n",
        "}\n",
    );
    let (import_file, _) = db.add_java(import_source);
    db.seal_workspace();

    let local_found = suppressions(db.db(), local_file);
    assert_eq!(local_found.len(), 1);
    assert_eq!(local_found[0].source, SuppressionSource::Java);
    assert_eq!(names_of(&local_found[0]), vec!["unchecked"]);
    assert!(slice_of(local_source, &local_found[0]).contains("void explicitJavaLang()"));

    let import_found = suppressions(db.db(), import_file);
    assert_eq!(import_found.len(), 1);
    assert_eq!(import_found[0].source, SuppressionSource::Java);
    assert_eq!(names_of(&import_found[0]), vec!["serial"]);
    assert!(slice_of(import_source, &import_found[0]).contains("void explicitJavaLang()"));
}

#[test]
fn java_declaration_targets_and_non_declaration_positions() {
    let source = concat!(
        "@SuppressWarnings(\"c1\") class Top<@SuppressWarnings(\"tp\") T> {\n",
        "    @SuppressWarnings(\"f1\") int field;\n",
        "    @SuppressWarnings(\"ctor\") Top(@SuppressWarnings(\"p1\") int param) {\n",
        "        @SuppressWarnings(\"l1\") int local = param;\n",
        "    }\n",
        "    @SuppressWarnings(\"m1\") void plain() {}\n",
        "    <U> @SuppressWarnings(\"m2\") void afterTypeParams() {}\n",
        "}\n",
        "@SuppressWarnings(\"i1\") interface Iface {}\n",
        "@SuppressWarnings(\"e1\") enum Kind { @SuppressWarnings(\"ec1\") ONE }\n",
        "@SuppressWarnings(\"r1\") record Point(@SuppressWarnings(\"rc1\") int x) {}\n",
        "@SuppressWarnings(\"a1\") @interface Tag {}\n",
    );
    let found = java_suppressions(source);
    let expected = [
        ("c1", "class Top"),
        ("tp", "T"),
        ("f1", "int field;"),
        ("ctor", "Top("),
        ("p1", "int param"),
        ("l1", "int local = param;"),
        ("m1", "void plain()"),
        ("m2", "void afterTypeParams()"),
        ("i1", "interface Iface"),
        ("e1", "enum Kind"),
        ("ec1", "ONE"),
        ("r1", "record Point"),
        ("rc1", "int x"),
        ("a1", "@interface Tag"),
    ];
    assert_eq!(found.len(), expected.len());
    for (suppression, (expected_name, snippet)) in found.iter().zip(expected) {
        assert_eq!(suppression.source, SuppressionSource::Java);
        assert_eq!(names_of(suppression), vec![expected_name]);
        let scope = slice_of(source, suppression);
        assert!(
            scope.contains(snippet),
            "expected scope for {expected_name} to contain {snippet:?}, got {scope:?}",
        );
    }

    assert!(java_suppressions("@SuppressWarnings(\"rawtypes\")").is_empty());
    assert!(
        java_suppressions("class C { @Outer(@SuppressWarnings(\"rawtypes\")) void m() {} }")
            .is_empty()
    );
}

#[test]
fn java_deprecated_annotation_and_javadoc_tag_on_deprecatable_declarations() {
    let source = concat!(
        "@Deprecated class OldClass {\n",
        "    @Deprecated int oldField;\n",
        "    @Deprecated OldClass(@Deprecated int param) { @Deprecated int local = param; }\n",
        "    @Deprecated void oldMethod() {}\n",
        "    @Deprecated <T> void genericDeprecated() {}\n",
        "    /** @deprecated use newer */ void docDeprecated() {}\n",
        "    /** @deprecated both markers */ @Deprecated void bothDeprecated() {}\n",
        "    /// @deprecated line comment is not a traditional DOC_COMMENT\n",
        "    void markdownCommentNotDeprecated() {}\n",
        "}\n",
        "@Deprecated interface OldIface {}\n",
        "@Deprecated enum OldEnum {\n",
        "    @Deprecated OLD_CONST,\n",
        "    /** @deprecated old doc const */ DOC_CONST\n",
        "}\n",
        "@Deprecated record OldRecord(int x) {}\n",
        "@Deprecated @interface OldAnno {}\n",
    );
    let found = java_suppressions(source);
    let expected_decls = [
        "class OldClass",
        "int oldField;",
        "OldClass(",
        "void oldMethod()",
        "void genericDeprecated()",
        "void docDeprecated()",
        "void bothDeprecated()",
        "interface OldIface",
        "enum OldEnum",
        "OLD_CONST",
        "DOC_CONST",
        "record OldRecord",
        "@interface OldAnno",
    ];
    assert_eq!(found.len(), expected_decls.len());
    for (suppression, needle) in found.iter().zip(expected_decls) {
        assert_eq!(suppression.source, SuppressionSource::Java);
        assert_eq!(names_of(suppression), vec!["deprecation"]);
        let scope = slice_of(source, suppression);
        assert!(
            scope.contains(needle),
            "expected deprecation scope to contain {needle:?}, got {scope:?}",
        );
    }

    // Parameters and local variables are not deprecatable Java declarations.
    let non_deprecatable = concat!(
        "class NotDeprecatable {\n",
        "    void m(@Deprecated int param) { @Deprecated int local = param; }\n",
        "}\n",
    );
    assert!(java_suppressions(non_deprecatable).is_empty());

    // A shadowed `@Deprecated` in another package must not emit `"deprecation"`.
    let mut db = TestDb::new();
    db.add_java(JAVA_DEPRECATED_STUB);
    db.add_java("package p; public @interface Deprecated {}");
    let shadowed_source = concat!(
        "package p;\n",
        "@Deprecated class ShadowedDeprecated {}\n",
        "@java.lang.Deprecated class RealDeprecated {}\n",
    );
    let (file, _) = db.add_java(shadowed_source);
    db.seal_workspace();

    let shadowed = suppressions(db.db(), file);
    assert_eq!(shadowed.len(), 1);
    assert_eq!(names_of(&shadowed[0]), vec!["deprecation"]);
    assert!(slice_of(shadowed_source, &shadowed[0]).contains("class RealDeprecated"));
}

#[test]
fn kotlin_suppress_argument_forms_arrays_spreads_and_computed_values() {
    let source = concat!(
        "const val PREFIX = \"UNUSED\"\n",
        "const val RUNTIME_KEY = \"DEPRECATION\"\n",
        "val nonConst = \"SHOULD_NOT_RESOLVE\"\n",
        "object Holder { const val HELD = \"CAST\" }\n",
        "@Suppress(\"UNUSED\") fun single() {}\n",
        "@Suppress(\"UNUSED\", \"DEPRECATION\") fun varargMultiple() {}\n",
        "@Suppress([\"A\", \"B\"]) fun collectionLiteral() {}\n",
        "@Suppress(arrayOf(\"C\", \"D\")) fun arrayOfCall() {}\n",
        "@Suppress(kotlin.arrayOf(\"E\", \"F\")) fun qualifiedArrayOf() {}\n",
        "@Suppress(arrayOf<String>(\"G\", \"H\")) fun typedArrayOf() {}\n",
        "@Suppress(kotlin.arrayOf<String>(\"I\")) fun qualifiedTypedArrayOf() {}\n",
        "@Suppress(*arrayOf(\"J\", \"K\"), *[\"L\"]) fun spreadForms() {}\n",
        "@Suppress(((\"M\")), (*arrayOf((\"N\")))) fun nestedParens() {}\n",
        "@Suppress(\"\\u0055NUSED\", \"${PREFIX}_VAR\", PREFIX + \"_PARAM\", Holder.HELD, RUNTIME_KEY)\n",
        "fun computedTemplatesAndConsts() {}\n",
        "@Suppress(nonConst) fun nonConstDropped() {}\n",
        "@Suppress(otherFn(\"X\")) fun nonArrayOfCallDropped() {}\n",
        "@Suppress() fun emptyArgs() {}\n",
        "@Suppress([]) fun emptyCollection() {}\n",
        "@Suppress(arrayOf()) fun emptyArrayOf() {}\n",
    );
    let found = kotlin_suppressions(source);
    let expected: [(&str, &[&str]); 10] = [
        ("fun single()", &["UNUSED"]),
        ("fun varargMultiple()", &["UNUSED", "DEPRECATION"]),
        ("fun collectionLiteral()", &["A", "B"]),
        ("fun arrayOfCall()", &["C", "D"]),
        ("fun qualifiedArrayOf()", &["E", "F"]),
        ("fun typedArrayOf()", &["G", "H"]),
        ("fun qualifiedTypedArrayOf()", &["I"]),
        ("fun spreadForms()", &["J", "K", "L"]),
        ("fun nestedParens()", &["M", "N"]),
        (
            "fun computedTemplatesAndConsts()",
            &[
                "UNUSED",
                "UNUSED_VAR",
                "UNUSED_PARAM",
                "CAST",
                "DEPRECATION",
            ],
        ),
    ];
    assert_eq!(found.len(), expected.len());
    for (suppression, (sig, expected_names)) in found.iter().zip(expected) {
        assert_eq!(suppression.source, SuppressionSource::Kotlin);
        assert_eq!(names_of(suppression), expected_names);
        assert!(slice_of(source, suppression).contains(sig));
    }
    for dropped in [
        "fun nonConstDropped()",
        "fun nonArrayOfCallDropped()",
        "fun emptyArgs()",
        "fun emptyCollection()",
        "fun emptyArrayOf()",
    ] {
        assert!(!silenced_at(
            &found,
            DiagnosticKind::KUnusedVariable,
            offset_of(source, dropped),
            Severity::Warning,
        ));
    }
}

#[test]
fn kotlin_android_suppress_lint_and_multi_entry_brackets() {
    let source = concat!(
        "@file:[Suppress(\"FILE_A\") Suppress(\"FILE_B\")]\n",
        "@SuppressLint(\"UnknownNullness\") fun bareLint() {}\n",
        "@android.annotation.SuppressLint(\"UnknownNullness\", \"NewApi\") fun qualifiedLint() {}\n",
        "@other.pkg.SuppressLint(\"UnknownNullness\") fun wrongPkgLint() {}\n",
        "@[Suppress(\"UNUSED\") SuppressLint(\"UnknownNullness\")] fun multiEntry() {}\n",
    );
    let found = kotlin_suppressions(source);
    assert_eq!(found.len(), 6);

    assert_eq!(found[0].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&found[0]), vec!["FILE_A"]);
    assert_eq!(slice_of(source, &found[0]), source);

    assert_eq!(found[1].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&found[1]), vec!["FILE_B"]);
    assert_eq!(slice_of(source, &found[1]), source);

    assert_eq!(found[2].source, SuppressionSource::AndroidLint);
    assert_eq!(names_of(&found[2]), vec!["UnknownNullness"]);
    assert!(slice_of(source, &found[2]).contains("fun bareLint()"));

    assert_eq!(found[3].source, SuppressionSource::AndroidLint);
    assert_eq!(names_of(&found[3]), vec!["UnknownNullness", "NewApi"]);
    assert!(slice_of(source, &found[3]).contains("fun qualifiedLint()"));

    assert_eq!(found[4].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&found[4]), vec!["UNUSED"]);
    assert_eq!(found[5].source, SuppressionSource::AndroidLint);
    assert_eq!(names_of(&found[5]), vec!["UnknownNullness"]);
    assert_eq!(found[4].scope, found[5].scope);
    assert!(slice_of(source, &found[4]).contains("fun multiEntry()"));
}

#[test]
fn kotlin_import_alias_typealias_and_shadowing_resolution() {
    let mut db = TestDb::new();
    db.add_kotlin(KOTLIN_SUPPRESS_STUB);
    db.add_kotlin("package other\nannotation class Fake(vararg val names: String)\n");
    db.add_kotlin("package shadowed\nannotation class Suppress(vararg val names: String)\n");

    let import_source = concat!(
        "package demo\n",
        "import kotlin.Suppress as Mute\n",
        "@Mute(\"UNUSED\") fun viaImportAlias() {}\n",
    );
    let (import_file, _) = db.add_kotlin(import_source);

    let typealias_source = concat!(
        "package demo2\n",
        "typealias Hide = kotlin.Suppress\n",
        "typealias FakeAlias = other.Fake\n",
        "@Hide(\"UNUSED_VARIABLE\") fun viaTypeAlias() {}\n",
        "@FakeAlias(\"UNUSED_VARIABLE\") fun viaUnrelatedAlias() {}\n",
    );
    let (typealias_file, _) = db.add_kotlin(typealias_source);

    let non_class_source = concat!(
        "package demo3\n",
        "typealias Suppress = () -> Unit\n",
        "@Suppress(\"UNUSED_VARIABLE\") fun nonClassAliasDoesNotFallBack() {}\n",
    );
    let (non_class_file, _) = db.add_kotlin(non_class_source);

    let shadowed_source = concat!(
        "package shadowed\n",
        "@Suppress(\"UNUSED_VARIABLE\") fun shadowedBare() {}\n",
        "@kotlin.Suppress(\"UNUSED_VARIABLE\") fun explicitKotlin() {}\n",
    );
    let (shadowed_file, _) = db.add_kotlin(shadowed_source);
    db.seal_workspace();

    let import_found = suppressions(db.db(), import_file);
    assert_eq!(import_found.len(), 1);
    assert_eq!(import_found[0].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&import_found[0]), vec!["UNUSED"]);

    let alias_found = suppressions(db.db(), typealias_file);
    assert_eq!(alias_found.len(), 1);
    assert_eq!(alias_found[0].source, SuppressionSource::Kotlin);
    assert_eq!(names_of(&alias_found[0]), vec!["UNUSED_VARIABLE"]);
    assert!(slice_of(typealias_source, &alias_found[0]).contains("fun viaTypeAlias()"));

    let non_class_found = suppressions(db.db(), non_class_file);
    assert!(
        non_class_found.is_empty(),
        "typealias to non-class must not fall back to text matching: {non_class_found:?}",
    );

    let shadowed_found = suppressions(db.db(), shadowed_file);
    assert_eq!(shadowed_found.len(), 1);
    assert_eq!(shadowed_found[0].source, SuppressionSource::Kotlin);
    assert!(slice_of(shadowed_source, &shadowed_found[0]).contains("fun explicitKotlin()"));
}

#[test]
fn kotlin_use_site_targets_and_annotated_expressions() {
    let source = concat!(
        "@file:Suppress(\"FILE_WIDE\")\n",
        "class Primary(\n",
        "    @param:Suppress(\"PARAM_VAL\") val propParam: Int,\n",
        "    @param:Suppress(\"PARAM_PLAIN\") plainParam: Int,\n",
        ") {\n",
        "    fun regular(\n",
        "        @param:Suppress(\"IGNORED_FUN_PARAM\") ignoredParam: Int,\n",
        "        @Suppress(\"DIRECT_FUN_PARAM\") directParam: Int,\n",
        "    ) {}\n",
        "    @get:Suppress(\"GETTER_ONLY\") val withGetter: Int\n",
        "        get() = 1\n",
        "    @get:Suppress(\"NO_EXPLICIT_GETTER\") val withoutGetter: Int = 2\n",
        "    @set:Suppress(\"SETTER_ONLY\")\n",
        "    @setparam:Suppress(\"SETPARAM_ONLY\")\n",
        "    var withSetter: Int = 3\n",
        "        set(newVal) { field = newVal }\n",
        "    @set:Suppress(\"NO_EXPLICIT_SETTER\") var withoutSetter: Int = 4\n",
        "    @property:Suppress(\"PROP_WHOLE\") val propertyTarget: Int = 5\n",
        "    @field:Suppress(\"UNSUPPORTED_FIELD\") val fieldTarget: Int = 6\n",
        "    @receiver:Suppress(\"UNSUPPORTED_RECEIVER\") fun String.receiverTarget() {}\n",
        "    fun castExpr(x: Any): String = @Suppress(\"UNCHECKED_CAST\") (x as String)\n",
        "}\n",
    );
    let found = kotlin_suppressions(source);
    let by_name = |wanted: &str| -> Option<&Suppression> {
        found
            .iter()
            .find(|s| s.names.iter().any(|n| n.as_str() == wanted))
    };

    assert_eq!(
        slice_of(source, by_name("FILE_WIDE").expect("file")),
        source
    );

    let param_val = by_name("PARAM_VAL").expect("primary val param");
    assert!(slice_of(source, param_val).contains("propParam: Int"));
    assert!(!slice_of(source, param_val).contains("plainParam"));

    let param_plain = by_name("PARAM_PLAIN").expect("primary plain param");
    assert!(slice_of(source, param_plain).contains("plainParam: Int"));
    assert!(by_name("IGNORED_FUN_PARAM").is_none());

    let direct_param = by_name("DIRECT_FUN_PARAM").expect("direct fun param");
    assert!(slice_of(source, direct_param).contains("directParam: Int"));

    let getter = by_name("GETTER_ONLY").expect("getter target");
    assert_eq!(slice_of(source, getter).trim(), "get() = 1");
    assert!(by_name("NO_EXPLICIT_GETTER").is_none());

    let setter = by_name("SETTER_ONLY").expect("setter target");
    assert!(
        slice_of(source, setter)
            .trim_start()
            .starts_with("set(newVal)")
    );
    assert!(!slice_of(source, setter).contains("var withSetter"));
    assert!(by_name("NO_EXPLICIT_SETTER").is_none());

    let setparam = by_name("SETPARAM_ONLY").expect("setparam target");
    assert_eq!(slice_of(source, setparam).trim(), "newVal");

    let prop_whole = by_name("PROP_WHOLE").expect("property target");
    assert!(slice_of(source, prop_whole).contains("val propertyTarget: Int = 5"));

    assert!(by_name("UNSUPPORTED_FIELD").is_none());
    assert!(by_name("UNSUPPORTED_RECEIVER").is_none());

    let expr_sup = by_name("UNCHECKED_CAST").expect("annotated expression");
    assert_eq!(
        slice_of(source, expr_sup).trim(),
        r#"@Suppress("UNCHECKED_CAST") (x as String)"#,
    );
    assert!(!slice_of(source, expr_sup).contains("fun castExpr"));
}
