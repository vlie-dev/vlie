// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The quickfix code actions of the theme 54 library-call advice (SPC-1854, SPC-0370):
//! each rewrite the analysis carries produces the text the fix applies, and
//! analyzing the rewritten source reports neither the code nor an error.
//!
//! The fixtures declare the JDK types they use, so the result doesn't depend
//! on the JDK a machine has.

use std::collections::{BTreeMap, BTreeSet};

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_ide_edit::formatting::{FormatOptions, ImportLayout};
use vlie_ide_edit::transaction::apply;
use vlie_salsa::{DiagnosticsConfig, SourceFile};
use vlie_test_mocks::TestDb;
use {
    vlie_ide_code_actions::code_actions::{code_actions, compute_code_action},
    vlie_ide_edit::code_action_api::CodeActionKind,
};

const STUBS: &[(&str, &str)] = &[
    (
        "java/lang/Object.java",
        "package java.lang;\n\npublic class Object {\n    public int hashCode() { return 0; }\n}\n",
    ),
    (
        "java/lang/Override.java",
        "package java.lang;\n\npublic @interface Override {}\n",
    ),
    (
        "java/lang/String.java",
        "package java.lang;\n\npublic final class String {}\n",
    ),
    (
        "java/lang/Integer.java",
        "package java.lang;\n\npublic final class Integer {\n    public static int parseInt(String s) { return 0; }\n    public static int parseInt(String s, int radix) { return 0; }\n    public static int compare(int a, int b) { return 0; }\n    public static String toString(int i) { return null; }\n    public static Integer valueOf(String s) { return null; }\n    public static Integer valueOf(String s, int radix) { return null; }\n    public static Integer valueOf(int i) { return null; }\n    public int intValue() { return 0; }\n    public String toString() { return null; }\n    public int compareTo(Integer other) { return 0; }\n}\n",
    ),
    (
        "java/lang/Long.java",
        "package java.lang;\n\npublic final class Long {\n    public static int hashCode(long value) { return 0; }\n}\n",
    ),
    (
        "java/util/Objects.java",
        "package java.util;\n\npublic final class Objects {\n    public static int hash(Object... values) { return 0; }\n    public static int hashCode(Object value) { return 0; }\n}\n",
    ),
    (
        "java/lang/Deprecated.java",
        "package java.lang;\n\npublic @interface Deprecated {}\n",
    ),
    (
        "other/Unused.java",
        "package other;\n\npublic class Unused {}\n",
    ),
    (
        "com/google/common/base/Objects.java",
        "package com.google.common.base;\n\npublic final class Objects {\n    public static int hashCode(Object... values) { return 0; }\n}\n",
    ),
    (
        "java/util/Date.java",
        "package java.util;\n\npublic class Date {\n    public boolean before(Date when) { return false; }\n    public boolean after(Date when) { return false; }\n    public boolean equals(Object other) { return false; }\n}\n",
    ),
];

/// Analyze `source` as `test/Advice.java` with `kind` turned on, returning the
/// database, the file and every diagnostic of the file.
fn analyze(source: &str, kind: DiagnosticKind) -> (TestDb, SourceFile, Vec<Diagnostic>) {
    let mut db = TestDb::new();
    for &(path, text) in STUBS {
        db.add_file_at(path, text, Language::Java);
    }
    let (file, _) = db.add_file_at("test/Advice.java", source, Language::Java);
    db.seal_workspace();
    let severity_overrides = BTreeMap::from([(kind.code().to_string(), kind.default_severity())]);
    let inner = db.db_mut();
    let config = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        severity_overrides,
        BTreeMap::new(),
        true,
        None,
        None::<Severity>,
    )
    .new(inner);
    inner.set_diagnostics_config(config);
    let found = vlie_analysis::all_diagnostics(db.db(), file).to_vec();
    (db, file, found)
}

/// The text `source` becomes when the one fix of its one `kind` diagnostic is
/// applied, with the title the editor shows.
fn fixed(source: &str, kind: DiagnosticKind) -> (String, String) {
    let (db, file, found) = analyze(source, kind);
    let ours: Vec<Diagnostic> = found.into_iter().filter(|d| d.kind == kind).collect();
    assert_eq!(ours.len(), 1, "{}: {source}", kind.code());
    let actions = code_actions(
        db.db(),
        file,
        None,
        &ours,
        &[],
        &|k| k == CodeActionKind::QuickFix,
        &ImportLayout::default,
    );
    assert_eq!(actions.len(), 1, "{}: one fix", kind.code());
    assert!(actions[0].preferred);
    let tx = compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default())
        .expect("the fix applies to the text it was computed on");
    let [change] = &tx.file_edits[..] else {
        panic!("one file changes");
    };
    (apply(source, &change.edits), actions[0].title.clone())
}

/// A source whose one method body is `body`, in a class of `test`.
fn method(imports: &str, params: &str, body: &str) -> String {
    format!(
        "package test;\n\n{imports}class Advice {{\n    Object run({params}) {{\n        {body}\n    }}\n}}\n"
    )
}

/// Assert that `source`'s `kind` diagnostic has a fix that produces
/// `expected` under `title`, and that `expected` is clean: it reports no
/// `kind` and no error.
fn assert_fix(kind: DiagnosticKind, source: &str, expected: &str, title: &str) {
    let (text, offered) = fixed(source, kind);
    assert_eq!(text, expected, "{}", kind.code());
    assert_eq!(offered, title, "{}", kind.code());
    let (_, _, again) = analyze(&text, kind);
    let leftover: Vec<String> = again
        .iter()
        .filter(|d| d.kind == kind || d.kind.default_severity() == Severity::Error)
        .map(|d| format!("{} {}", d.code(), d.message()))
        .collect();
    assert!(leftover.is_empty(), "{}: {leftover:?}\n{text}", kind.code());
}

#[test]
fn a_string_parse_calls_the_wrappers_parse() {
    assert_fix(
        DiagnosticKind::TemporaryObjectOnStringParse,
        &method("", "String s", "return Integer.valueOf(s).intValue();"),
        &method("", "String s", "return Integer.parseInt(s);"),
        "Call 'Integer.parseInt'",
    );
}

#[test]
fn a_string_parse_keeps_its_radix() {
    assert_fix(
        DiagnosticKind::TemporaryObjectOnStringParse,
        &method("", "String s", "return Integer.valueOf(s, 16).intValue();"),
        &method("", "String s", "return Integer.parseInt(s, 16);"),
        "Call 'Integer.parseInt'",
    );
}

#[test]
fn a_boxed_to_string_calls_the_static_to_string() {
    assert_fix(
        DiagnosticKind::TemporaryObjectOnToString,
        &method("", "int i", "return Integer.valueOf(i).toString();"),
        &method("", "int i", "return Integer.toString(i);"),
        "Call the wrapper's static toString",
    );
}

#[test]
fn a_boxed_compare_to_calls_the_static_compare() {
    assert_fix(
        DiagnosticKind::TemporaryObjectOnToString,
        &method(
            "",
            "int a, int b",
            "return Integer.valueOf(a).compareTo(b);",
        ),
        &method("", "int a, int b", "return Integer.compare(a, b);"),
        "Call the wrapper's static compare",
    );
}

#[test]
fn a_hand_folded_long_calls_long_hash_code() {
    assert_fix(
        DiagnosticKind::ManualPrimitiveHashCode,
        &method("", "long v", "return (int) (v ^ (v >>> 32));"),
        &method("", "long v", "return Long.hashCode(v);"),
        "Call 'Long.hashCode'",
    );
}

#[test]
fn a_hash_of_a_hash_code_drops_the_objects_hash() {
    assert_fix(
        DiagnosticKind::HashOfHashCode,
        &method(
            "import java.util.Objects;\n\n",
            "Object value",
            "return Objects.hash(value.hashCode());",
        ),
        &method(
            "import java.util.Objects;\n\n",
            "Object value",
            "return value.hashCode();",
        ),
        "Remove the redundant 'Objects.hash'",
    );
}

#[test]
fn a_double_date_comparison_negates_the_opposite_comparison() {
    assert_fix(
        DiagnosticKind::DoubleDateComparison,
        &method(
            "import java.util.Date;\n\n",
            "Date d, Date x",
            "return d.before(x) || d.equals(x);",
        ),
        &method(
            "import java.util.Date;\n\n",
            "Date d, Date x",
            "return !d.after(x);",
        ),
        "Call '!after'",
    );
}

#[test]
fn a_manual_hash_combination_calls_objects_hash_and_imports_it() {
    let source = "package test;\n\nclass Advice {\n    int a;\n    int b;\n\n    @Override\n    public int hashCode() {\n        int result = 1;\n        result = 31 * result + a;\n        result = 31 * result + b;\n        return result;\n    }\n}\n";
    let expected = "package test;\n\nimport java.util.Objects;\n\nclass Advice {\n    int a;\n    int b;\n\n    @Override\n    public int hashCode() {\n        return Objects.hash(a, b);\n    }\n}\n";
    assert_fix(
        DiagnosticKind::ManualHashCombination,
        source,
        expected,
        "Call 'Objects.hash' (allocates an array and boxes primitive fields)",
    );
}

#[test]
fn a_manual_hash_combination_does_not_import_objects_twice() {
    let source = "package test;\n\nimport java.util.Objects;\n\nclass Advice {\n    int a;\n    int b;\n\n    @Override\n    public int hashCode() {\n        int result = 1;\n        result = 31 * result + a;\n        result = 31 * result + b;\n        return result;\n    }\n}\n";
    let expected = "package test;\n\nimport java.util.Objects;\n\nclass Advice {\n    int a;\n    int b;\n\n    @Override\n    public int hashCode() {\n        return Objects.hash(a, b);\n    }\n}\n";
    assert_fix(
        DiagnosticKind::ManualHashCombination,
        source,
        expected,
        "Call 'Objects.hash' (allocates an array and boxes primitive fields)",
    );
}

/// REQ-9802, REQ-9932: Fix all removes the unused imports and makes the
/// rewrite. The import that only the rewrite uses stays, and no second one is
/// added, by it or by the rewrite alone.
#[test]
fn fix_all_keeps_the_unused_import_that_the_rewrite_needs() {
    let kind = DiagnosticKind::ManualHashCombination;
    for import in ["import java.util.*;", "import java.util.Objects;"] {
        let head = |imports: &str| format!("package test;\n\n{imports}\n\nclass Advice {{\n");
        let source = format!(
            "{}{FOLD}}}\n",
            head(&format!("import other.Unused;\n{import}"))
        );
        let (text, _) = fixed(&source, kind);
        assert_eq!(text.matches("import java.util").count(), 1, "{text}");

        let (db, file, mut found) = analyze(&source, kind);
        let start = source.find(import).unwrap();
        let start = TextSize::try_from(start).unwrap();
        let line = TextRange::at(start, TextSize::of(import));
        // No report names an on-demand import, so the test removes it by hand.
        if import.ends_with("*;") {
            found.push(Diagnostic::new(DiagnosticKind::UnusedImport, line));
        }
        let unused: Vec<TextRange> = found
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UnusedImport)
            .map(|d| d.range)
            .collect();
        assert_eq!(unused.len(), 2, "{found:?}");
        assert!(unused.contains(&line), "{found:?}");
        let actions = code_actions(
            db.db(),
            file,
            None,
            &[],
            &found,
            &|k| k == CodeActionKind::FixAll,
            &ImportLayout::default,
        );
        let [action] = actions.as_slice() else {
            panic!("one Fix all: {actions:?}");
        };
        let tx =
            compute_code_action(db.db(), file, &action.data, &FormatOptions::default()).unwrap();
        let text = apply(&source, &tx.file_edits[0].edits);
        let call =
            "\n    @Override\n    public int hashCode() {\n        return Objects.hash(a, b);";
        assert!(text.starts_with(&head(import)), "{text}");
        assert!(text.contains(call), "{text}");
        let (_, _, again) = analyze(&text, kind);
        let left: Vec<&Diagnostic> = again
            .iter()
            .filter(|d| d.kind == kind || d.kind.default_severity() == Severity::Error)
            .collect();
        assert!(left.is_empty(), "{left:?}\n{text}");
    }
}

#[test]
fn a_rewrite_is_kept_apart_from_the_keyword_before_it() {
    assert_fix(
        DiagnosticKind::ManualPrimitiveHashCode,
        &method("", "long v", "return(int) (v ^ (v >>> 32));"),
        &method("", "long v", "return Long.hashCode(v);"),
        "Call 'Long.hashCode'",
    );
    assert_fix(
        DiagnosticKind::TemporaryObjectOnStringParse,
        &method("", "String s", "return(Integer.valueOf(s)).intValue();"),
        &method("", "String s", "return Integer.parseInt(s);"),
        "Call 'Integer.parseInt'",
    );
}

#[test]
fn a_wrapper_the_file_redeclares_is_spelled_in_full() {
    let source = "package test;\n\nclass Advice {\n    static class Integer {}\n\n    int run(String s) {\n        return java.lang.Integer.valueOf(s).intValue();\n    }\n}\n";
    let expected = source.replace(
        "java.lang.Integer.valueOf(s).intValue()",
        "java.lang.Integer.parseInt(s)",
    );
    assert_fix(
        DiagnosticKind::TemporaryObjectOnStringParse,
        source,
        &expected,
        "Call 'Integer.parseInt'",
    );
}

const FOLD: &str = "    int a;\n    int b;\n\n    @Override\n    public int hashCode() {\n        int result = 1;\n        result = 31 * result + a;\n        result = 31 * result + b;\n        return result;\n    }\n";

#[test]
fn objects_is_spelled_in_full_where_another_type_binds_the_name() {
    let call = "    int a;\n    int b;\n\n    @Override\n    public int hashCode() {\n        return java.util.Objects.hash(a, b);\n    }\n";
    let title = "Call 'Objects.hash' (allocates an array and boxes primitive fields)";
    for (head, tail) in [
        (
            "import com.google.common.base.Objects;\n\nclass Advice {\n",
            "}\n",
        ),
        ("class Advice {\n", "}\nclass Objects {}\n"),
        ("class Advice {\n    static class Objects {}\n\n", "}\n"),
    ] {
        assert_fix(
            DiagnosticKind::ManualHashCombination,
            &format!("package test;\n\n{head}{FOLD}{tail}"),
            &format!("package test;\n\n{head}{call}{tail}"),
            title,
        );
    }
}

#[test]
fn a_declaration_keeps_its_modifiers_in_the_rewrite() {
    let title = "Call 'Objects.hash' (allocates an array and boxes primitive fields)";
    for declaration in ["final int result = 1;", "var result = 1;"] {
        let source = format!(
            "package test;\n\nclass Advice {{\n{}",
            FOLD.replace("int result = 1;", declaration)
        );
        let (text, offered) = fixed(
            &format!("{source}}}\n"),
            DiagnosticKind::ManualHashCombination,
        );
        assert_eq!(offered, title);
        assert!(text.contains("return Objects.hash(a, b);"), "{text}");
        assert!(!text.contains("result"), "{declaration}: {text}");
    }
}

#[test]
fn a_not_before_fix_negates_the_opposite_comparison() {
    assert_fix(
        DiagnosticKind::DoubleDateComparison,
        &method(
            "import java.util.Date;\n\n",
            "Date d, Date x",
            "return d.equals(x) || d.after(x);",
        ),
        &method(
            "import java.util.Date;\n\n",
            "Date d, Date x",
            "return !d.before(x);",
        ),
        "Call '!before'",
    );
}

/// The diagnostics of `kind` in `source`, each with whether it carries a fix.
fn reported(source: &str, kind: DiagnosticKind) -> Vec<bool> {
    let (_, _, found) = analyze(source, kind);
    found
        .iter()
        .filter(|d| d.kind == kind)
        .map(|d| d.replacement().is_some())
        .collect()
}

#[test]
fn a_comment_inside_the_rewritten_range_leaves_the_report_without_a_fix() {
    assert_eq!(
        reported(
            &method(
                "",
                "String s",
                "return Integer.valueOf(s) /* keep */ .intValue();"
            ),
            DiagnosticKind::TemporaryObjectOnStringParse,
        ),
        [false]
    );
    let commented = FOLD.replace(
        "        result = 31 * result + b;",
        "        // the second\n        result = 31 * result + b;",
    );
    assert_eq!(
        reported(
            &format!("package test;\n\nclass Advice {{\n{commented}}}\n"),
            DiagnosticKind::ManualHashCombination,
        ),
        [false]
    );
}

#[test]
fn an_annotated_declaration_leaves_the_report_without_a_fix() {
    let annotated = FOLD.replace("int result = 1;", "@Deprecated int result = 1;");
    assert_eq!(
        reported(
            &format!("package test;\n\nclass Advice {{\n{annotated}}}\n"),
            DiagnosticKind::ManualHashCombination,
        ),
        [false]
    );
}

#[test]
fn a_date_subclass_that_overrides_the_complement_is_not_reported() {
    let source = "package test;\n\nimport java.util.Date;\n\nclass Advice {\n    static class Dt extends Date {\n        @Override\n        public boolean after(Date other) { return true; }\n    }\n\n    boolean run(Dt a, Date b) {\n        return a.before(b) || a.equals(b);\n    }\n}\n";
    assert_eq!(
        reported(source, DiagnosticKind::DoubleDateComparison),
        Vec::<bool>::new()
    );
}
