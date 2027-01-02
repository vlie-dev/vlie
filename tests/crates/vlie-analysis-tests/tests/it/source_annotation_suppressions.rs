// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_suppression::suppression::suppressions;
use vlie_test_mocks::TestDb;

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
