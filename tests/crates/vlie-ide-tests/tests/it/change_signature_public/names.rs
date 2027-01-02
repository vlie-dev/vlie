// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names that each file's release takes, and the methods that get them.

use std::collections::BTreeMap;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::{FileId, JavaVersion, Language, TargetVersions};
use vlie_salsa::{ClasspathInput, LanguageVersions, SourceFile};
use vlie_test_mocks::TestDb;

use super::{assert_changes, assert_refuses};
use vlie_formatter::FormatOptions;
use vlie_ide_change_signature::refactor_signature::change_signature_with_answers;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_ide_symbol_queries::symbol::SymbolId;

/// Gives `f()` of the first of `files`, each with its Java release, the name
/// `yield` and the other `answers`.
fn change_to_yield(
    files: &[(&str, &str, u8)],
    answers: &[(&str, &str)],
) -> Result<Vec<String>, TransactionError> {
    let mut db = TestDb::new();
    let mut versions = BTreeMap::new();
    let mut sources = Vec::new();
    for &(path, text, release) in files {
        let (file, id) = db.add_file_at(path, text, Language::Java);
        let java = JavaVersion(release);
        versions.insert(
            id,
            TargetVersions {
                java,
                ..Default::default()
            },
        );
        sources.push((file, id));
    }
    db.seal_workspace();
    let image = vlie_binary_archives::jdk_jar_entry().expect("a JDK");
    let classpath = ClasspathInput::new(db.db(), vec![image.clone()].into());
    db.db_mut().set_classpath(classpath);
    let versions = LanguageVersions::new(db.db(), versions, TargetVersions::default());
    db.db_mut().set_language_versions(versions);

    let db = db.db();
    let at = TextSize::try_from(files[0].1.find("f()").unwrap()).unwrap();
    let symbol = symbol_at(db, sources[0].0, at).unwrap();
    let target = SymbolId::of(db, &symbol).unwrap();
    let answers: BTreeMap<_, _> = answers
        .iter()
        .chain(&[("name", "yield")])
        .map(|&(key, text)| (key.into(), SmolStr::new(text)))
        .collect();
    let format = FormatOptions::default();
    let tx = change_signature_with_answers(db, sources[0].0, &target, &answers, &format)?;
    let text = |&(file, id): &(SourceFile, FileId)| {
        let edits = tx.file_edits.iter().find(|edits| edits.file == id);
        edits.map_or_else(
            || file.content(db).to_string(),
            |edits| apply(file.content(db), &edits.edits),
        )
    };
    Ok(sources.iter().map(text).collect())
}

#[test]
fn a_call_takes_the_name_that_its_release_allows() {
    const DECLARED: &str = "public class B { public void f() {} }";
    const UNQUALIFIED: &str = "class C extends B { void g() { f(); } }";
    const QUALIFIED: &str = "class C extends B { void g() { this.f(); super.f(); } }";
    // The release of the file with the call decides, not the declaration's.
    let texts = change_to_yield(&[("B.java", DECLARED, 17), ("C.java", UNQUALIFIED, 8)], &[]);
    assert!(texts.unwrap()[1].contains("{ yield(); }"));
    let error = change_to_yield(&[("B.java", DECLARED, 8), ("C.java", UNQUALIFIED, 17)], &[]);
    let error = error.unwrap_err().to_string();
    assert!(
        error.contains("the call at C.java:1 can't name `yield`"),
        "{error}"
    );
    let texts = change_to_yield(&[("B.java", DECLARED, 17), ("C.java", QUALIFIED, 17)], &[]);
    assert!(texts.unwrap()[1].contains("{ this.yield(); super.yield(); }"));
}

#[test]
fn a_kept_overload_calls_a_name_that_its_release_allows() {
    let answers = [
        ("parameters", "int i = 1"),
        ("keep_delegating_overload", "true"),
    ];
    let files = |release| [("B.java", "class B { void f() {} }", release)];
    let texts = change_to_yield(&files(8), &answers).unwrap();
    assert!(texts[0].contains("void f() { yield(1); }"), "{}", texts[0]);
    let error = change_to_yield(&files(17), &answers)
        .unwrap_err()
        .to_string();
    assert!(error.contains("can't name `yield`"), "{error}");
}

#[test]
fn a_method_that_may_belong_to_the_family_is_refused() {
    let reason = "may override another one";
    let answers = &[("name", "g")];
    for source in [
        "class B<T> { void f(T t) {} }
class C extends B<Missing> { void f(String s) {} }",
        "class B<T extends Missing> { void f(T t) {} }
class C extends B { void f(String s) {} }",
        // The subclass can make one method of the two that it inherits.
        "class B<T> { public void f(T t) {} }
interface I { void f(String s); }
class C extends B<Missing> implements I {}",
    ] {
        assert_refuses("B.java", source, "f(", answers, reason);
    }
}

#[test]
fn a_family_of_known_types_changes_together() {
    let source = "class B<T> { void f(T t, java.util.List<? extends T> l) {} }
class C extends B<String> { @Override void f(String t, java.util.List<? extends String> l) {} }
interface I<U> { void f(U u, java.util.List<? extends U> l); }
class D<V> extends B<V> { public void f(V t, java.util.List<? extends V> l) {} }
class E extends D<Integer> implements I<Integer> {}
class F { void f(Missing m) {} }";
    let expected = &[
        "void g(T t",
        "void g(String t",
        "void g(U u",
        "void g(V t",
        "void f(Missing m)",
    ];
    assert_changes("B.java", source, "f(T", &[("name", "g")], expected);
    // An unknown type that both write is one type, and not `String`.
    let source = "class B { void f(Missing m) {} }
class C extends B {
    void f(Missing m) {}
    void f(String s) {}
}";
    let expected = &[
        "{ void g(Missing m)",
        "    void g(Missing m)",
        "void f(String s)",
    ];
    assert_changes("B.java", source, "f(Missing", &[("name", "g")], expected);
}
