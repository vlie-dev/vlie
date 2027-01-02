// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rename to names that a Java release reserves in some places (JLS 3.9).

use std::collections::BTreeMap;

use vlie_core::{JavaVersion, TargetVersions};
use vlie_salsa::LanguageVersions;
use vlie_test_mocks::TestDb;

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_rename::rename::*;

/// The files `sources` after the rename of the first `old` of the first one to
/// `new`. Each source is given with its language and its Java release.
fn renamed(
    sources: &[(&str, Language, u8)],
    old: &str,
    new: &str,
) -> Result<Vec<String>, RenameError> {
    let mut db = TestDb::new();
    let mut versions = BTreeMap::new();
    let mut files = Vec::new();
    for &(text, language, release) in sources {
        let (file, id) = db.add_file_lang(text, language);
        let java = JavaVersion(release);
        versions.insert(
            id,
            TargetVersions {
                java,
                ..Default::default()
            },
        );
        files.push(file);
    }
    db.seal_workspace();
    let versions = LanguageVersions::new(db.db(), versions, TargetVersions::default());
    db.db_mut().set_language_versions(versions);
    let db = db.db();
    let offset = TextSize::try_from(sources[0].0.find(old).unwrap()).unwrap();
    let transaction = rename(db, files[0], offset, new)?;
    Ok(files
        .iter()
        .map(|file| {
            let mut text = file.content(db).to_string();
            let edits = transaction
                .file_edits
                .iter()
                .find(|f| f.file == file.file_id(db));
            let mut edits: Vec<_> = edits.iter().flat_map(|f| &f.edits).collect();
            edits.sort_by_key(|e| std::cmp::Reverse(e.range.start()));
            for edit in edits {
                text.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
            }
            text
        })
        .collect())
}

/// Whether the rename is refused because a use can't call the method by its
/// name alone.
fn refused(sources: &[(&str, Language, u8)]) -> bool {
    match renamed(sources, "old", "yield") {
        Ok(_) => false,
        Err(RenameError::NotRenamable { reason }) => {
            assert_eq!(
                reason,
                "to `yield`, which no unqualified Java call can name"
            );
            true
        }
        Err(other) => panic!("{sources:?}: {other:?}"),
    }
}

/// REQ-1455, JLS 3.9, 14.21: from Java 14 on `yield` names no method that is
/// called without a qualifier, wherever the call stands.
#[test]
fn an_unqualified_java_call_refuses_the_name_yield() {
    for text in [
        "class A { void old() {} void g() { old(); } }",
        "class A { int old() { return 1; } int g() { return 1 + old(); } }",
        "class A { static void old() {} static void g() { old(); } }",
        "class A { void old() {} class B { void g() { old(); } } }",
        "class A { void old() {} void g() { new A() { void h() { old(); } }; } }",
        "class A { int old(int x) { return x; } int g() { return this.old(old(1)); } }",
        "class A { int old() { return 1; } int x = old(); }",
        "class A { void old() {} Runnable r = () -> old(); }",
        "class A { void old() {} } class B extends A { void old() {} void g() { old(); } }",
    ] {
        for release in [14, 17, 25] {
            assert!(
                refused(&[(text, Language::Java, release)]),
                "{release}: {text}"
            );
        }
        for release in [8, 11] {
            let found = renamed(&[(text, Language::Java, release)], "old", "yield").unwrap();
            assert_eq!(found, [text.replace("old", "yield")], "{release}");
        }
    }
}

/// REQ-1455: a call with a qualifier, a method reference and a declaration
/// take the name `yield` at each release, and so does a method no Java file
/// calls by its name alone.
#[test]
fn a_qualified_java_call_takes_the_name_yield() {
    let java = Language::Java;
    let text = "class A { void old() {} static void s(A a) { a.old(); new A().old(); } \
                void g() { this.old(); A.this.old(); Runnable r = this::old; } } \
                class B extends A { void old() { super.old(); } }";
    for release in [8, 14, 25] {
        let found = renamed(&[(text, java, release)], "old", "yield").unwrap();
        assert_eq!(found, [text.replace("old", "yield")], "{release}");
    }
    let generic = "class A { <T> void old() {} void g() { this.<A>old(); } }";
    let found = renamed(&[(generic, java, 17)], "old", "yield").unwrap();
    assert_eq!(found, [generic.replace("old", "yield")]);
    let kotlin = "class K : A() { fun g() { old(); this.old() } }";
    let above = "public class A { public void old() {} }";
    let sources = [(above, java, 17), (kotlin, Language::Kotlin, 17)];
    let expected = [above, kotlin].map(|text| text.replace("old", "yield"));
    assert_eq!(renamed(&sources, "old", "yield").unwrap(), expected);
}

/// REQ-1455: the release of the file that holds the call decides, not that of
/// the file that declares the method.
#[test]
fn the_release_of_the_calling_file_decides_about_yield() {
    let java = Language::Java;
    let above = "package p; public class A { public static void old() {} }";
    let below = "package q; import static p.A.old; class B { void g() { old(); } }";
    let kotlin = "package p\nopen class A { companion object { @JvmStatic fun old() {} } }";
    for (declaring, language) in [(above, java), (kotlin, Language::Kotlin)] {
        assert!(refused(&[(declaring, language, 8), (below, java, 17)]));
        let sources = [(declaring, language, 17), (below, java, 8)];
        let expected = [declaring, below].map(|text| text.replace("old", "yield"));
        assert_eq!(renamed(&sources, "old", "yield").unwrap(), expected);
    }
    // The import itself names no call.
    let import = "package q; import static p.A.old; class B { Object o = p.A.class; }";
    let sources = [(above, java, 17), (import, java, 17)];
    assert!(renamed(&sources, "old", "yield").is_ok());
}

/// JLS 3.9: the other restricted names stay free for methods, variables and
/// parameters, with or without a qualifier, and `yield` for all but methods.
#[test]
fn a_restricted_name_stays_free_where_it_names_no_type() {
    let text = "class A { void old() {} void g() { old(); } }";
    let field = "class A { int old; void g(A a) { old = 1; old++; a.old += old; int x = old; } }";
    let array = "class A { int[] old; void g() { old[0] = 1; } }";
    let local = "class A { int g() { int old = 1; old++; return old; } }";
    let parameter = "interface F { int f(int a); } class A { F f = (old) -> old; F g = old -> 1; }";
    for name in ["var", "record", "sealed", "permits", "when"] {
        for text in [text, field, array, local, parameter] {
            let found = renamed(&[(text, Language::Java, 17)], "old", name).unwrap();
            assert_eq!(
                found[0].matches(name).count(),
                text.matches(name).count() + {
                    if text == parameter {
                        2
                    } else {
                        text.matches("old").count()
                    }
                }
            );
        }
    }
    for text in [field, array, local, parameter] {
        assert!(
            renamed(&[(text, Language::Java, 17)], "old", "yield").is_ok(),
            "{text}"
        );
    }
}

/// JLS 3.9: `record` and its like name no type at a release that restricts
/// them.
#[test]
fn a_java_class_takes_no_restricted_type_name() {
    let text = "class old { old next; }";
    for (name, since) in [
        ("var", 10),
        ("yield", 14),
        ("record", 16),
        ("sealed", 17),
        ("permits", 17),
    ] {
        let invalid = |result| matches!(result, Err(RenameError::InvalidName(n)) if n == name);
        assert!(
            invalid(renamed(&[(text, Language::Java, since)], "old", name)),
            "{name}"
        );
        let before = renamed(&[(text, Language::Java, since - 1)], "old", name);
        assert!(!invalid(before), "{name}");
    }
}
