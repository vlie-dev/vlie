// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_analysis::all_diagnostics;
use vlie_analysis_suppression::suppression::suppressions;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::TestDb;

/// An annotation argument that is a constant of another file follows an
/// edit of that constant, in both languages.
#[test]
fn a_constant_edited_in_another_file_changes_what_an_annotation_names() {
    let (mut warm, java) =
        TestDb::single_java("class Use { @SuppressWarnings(Names.NAME) java.util.List raw; }");
    let (kotlin, _) = warm.add_kotlin("@Suppress(Names.NAME)\nval x = 1");
    let names = |value: &str| format!("class Names {{ static final String NAME = \"{value}\"; }}");
    let (constants, _) = warm.add_java(&names("rawtypes"));
    // A constant's type is `String`, which a database without a JDK lacks.
    warm.add_java("package java.lang; public final class String {}");
    warm.seal_workspace();
    let read = |db: &TestDb| {
        [java, kotlin].map(|file| {
            suppressions(db.db(), file)
                .iter()
                .flat_map(|suppression| suppression.names.to_vec())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(read(&warm), [["rawtypes"], ["rawtypes"]]);

    warm.set_file_text(constants, &names("unchecked"));
    assert_eq!(read(&warm), [["unchecked"], ["unchecked"]]);
}

/// An edit that adds a compiler's name for a warning silences it at once,
/// and the suppressions of another file aren't read again.
#[test]
fn kotlin_edit_refreshes_compiler_name_suppression_for_only_that_file() {
    let source = r#"
    @Suppress("UNRELATED")
    fun example() {
        var x = 1
        (x) = 2
    }
    "#;
    let edited = source.replace("UNRELATED", "wrapped_lhs_in_assignment_warning");
    let (mut warm, file) = TestDb::single_kotlin(source);
    let (other, _) = warm.add_kotlin("@file:Suppress(\"K09018\")\nclass Other");
    let other_entries = suppressions(warm.db(), other);
    let wrapped = DiagnosticKind::KWrappedLhsInAssignment;
    assert_eq!(
        all_diagnostics(warm.db(), file)
            .iter()
            .filter(|diagnostic| diagnostic.kind == wrapped)
            .count(),
        1
    );

    warm.set_file_text(file, &edited);
    let diagnostics = all_diagnostics(warm.db(), file);
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.kind != wrapped)
    );
    let (mut fresh, fresh_file) = TestDb::single_kotlin(&edited);
    fresh.add_kotlin("@file:Suppress(\"K09018\")\nclass Other");
    assert_eq!(diagnostics, all_diagnostics(fresh.db(), fresh_file));
    assert_eq!(
        suppressions(warm.db(), file),
        suppressions(fresh.db(), fresh_file)
    );
    assert!(Arc::ptr_eq(&other_entries, &suppressions(warm.db(), other)));
}
