// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::TestDb;

use std::sync::Arc;
use vlie_core::Language;
use vlie_ide_invalidation::dependents::*;

#[path = "core_dependents/spellings.rs"]
mod spellings;
#[path = "core_dependents/widening.rs"]
mod widening;

/// A workspace of `files` after `changes`, each a path with its before
/// and after text, and the paths and the reason the search answers.
fn search(
    changes: &[(&str, Option<&str>, Option<&str>)],
    files: &[(&str, &str)],
) -> (Vec<String>, Option<WholeWorkspaceReason>) {
    let mut db = TestDb::new();
    let after = changes
        .iter()
        .filter_map(|&(path, _, after)| Some((path, after?)));
    for (path, text) in after.chain(files.iter().copied()) {
        let extension = path.rsplit_once('.').unwrap().1;
        db.add_file_at(path, text, Language::from_extension(extension));
    }
    db.seal_workspace();
    let changes: Vec<ChangedFile> = changes
        .iter()
        .map(|&(path, before, after)| ChangedFile {
            path: path.into(),
            before: before.map(Arc::from),
            after: after.map(Arc::from),
        })
        .collect();
    let found = dependent_files(db.db(), &changes);
    let paths = found
        .files
        .iter()
        .map(|&id| db.db().lookup_file(id).unwrap().path(db.db()).to_string())
        .collect();
    (paths, found.whole_workspace_reason)
}

fn edit(path: &str, before: &str, after: &str, files: &[(&str, &str)]) -> Vec<String> {
    let (paths, reason) = search(&[(path, Some(before), Some(after))], files);
    assert_eq!(reason, None, "{before} -> {after}");
    paths
}

const OTHER: (&str, &str) = ("p/Other.java", "package p; class Other { int unrelated; }");

/// REQ-0734: a caller depends on the signature it calls, and nothing on a
/// block body.
#[test]
fn a_caller_depends_on_a_signature_and_not_on_a_body() {
    let files = [
        ("p/B.java", "package p; class B { void g(A a) { a.f(); } }"),
        ("p/C.kt", "package p\nfun h(b: B) = b.a().f()"),
        OTHER,
    ];
    let before = "package p; class A { int f() { return 1; } }";
    let signature = "package p; class A { long f() { return 1; } }";
    let body = "package p; import q.B; class A { int f() { return new B().hashCode(); } }";
    assert_eq!(
        edit("p/A.java", before, signature, &files),
        ["p/B.java", "p/C.kt"]
    );
    assert!(edit("p/A.java", before, body, &files).is_empty());
}

/// REQ-0734: every declaration of an added file appears and of a deleted
/// file disappears.
#[test]
fn an_added_or_deleted_file_changes_all_it_declares() {
    let files = [("q/B.java", "package q; class B { p.A a; }"), OTHER];
    let text = Some("package p; class A {}");
    for (before, after) in [(text, None), (None, text)] {
        let (paths, reason) = search(&[("p/A.java", before, after)], &files);
        assert_eq!(paths, ["q/B.java"], "{before:?} -> {after:?}");
        assert_eq!(reason, None);
    }
    // A file moved to another name moves its facade.
    let kotlin = Some("package p\nfun f() {}");
    let moved = [("p/Old.kt", kotlin, None), ("p/New.kt", None, kotlin)];
    let java = [("p/B.java", "import static p.OldKt.*; class B {}"), OTHER];
    assert_eq!(search(&moved, &java).0, ["p/B.java"]);
}

/// REQ-0734: a changed file is no dependent of another one.
#[test]
fn a_changed_file_is_no_dependent() {
    let a = ("p/A.java", Some("class A {}"), Some("class A { int x; }"));
    let b = (
        "p/B.java",
        Some("class B { A a; }"),
        Some("class B { A b; }"),
    );
    let user = ("p/C.java", "class C extends A {}");
    assert_eq!(search(&[a, b], &[user, OTHER]).0, ["p/C.java"]);
}

/// REQ-0734: the after text of a change need not be the one the database
/// holds, as for text that is only proposed.
#[test]
fn a_proposed_text_is_compared_and_not_the_held_one() {
    let mut db = TestDb::new();
    let held = "class A { int f() { return 1; } }";
    db.add_file_at("A.java", held, Language::Java);
    let (_, user) = db.add_file_at(
        "B.java",
        "class B { int g() { return h().f(); } }",
        Language::Java,
    );
    db.seal_workspace();
    let proposed = |after: &str| ChangedFile {
        path: "A.java".into(),
        before: Some(held.into()),
        after: Some(after.into()),
    };
    let found = dependent_files(db.db(), &[proposed("class A { long f() { return 1; } }")]);
    assert_eq!(found.files, [user]);
    let found = dependent_files(db.db(), &[proposed("class A { int f() { return 2; } }")]);
    assert_eq!(found, Dependents::default());
}

/// REQ-0734: a changed declaration that syntax reaches without a word the
/// index holds asks for the whole workspace, and a change to its body or
/// to its neighbor doesn't.
#[test]
fn a_declaration_reached_by_syntax_takes_the_whole_workspace() {
    let used = |by| {
        move |path: &str, name: &str| WholeWorkspaceReason::ImplicitUse {
            path: path.into(),
            name: name.into(),
            by,
        }
    };
    let operator = used(ImplicitUse::KotlinOperator);
    let for_each = used(ImplicitUse::EnhancedFor);
    let resource = used(ImplicitUse::TryWithResources);
    let implicit = |path: &str| WholeWorkspaceReason::ImplicitFile { path: path.into() };
    let cases = [
        (
            "a.kt",
            "operator fun A.plus(o: A) = 1",
            "operator fun A.plus(o: A) = 2L",
            Some(operator("a.kt", "plus")),
        ),
        (
            "a.kt",
            "class A { fun get(i: Int): Int { return 1 } }",
            "class A { operator fun get(i: Int): Int { return 1 } }",
            Some(operator("a.kt", "get")),
        ),
        (
            "a.kt",
            "class A { operator fun not(): Int { return 1 }\n fun f() = 1 }",
            "class A { operator fun not(): Int { return 2 }\n fun f() = 2 }",
            None,
        ),
        (
            "A.java",
            "class A { Iterator<B> iterator() { return b; } }",
            "class A { Iterator<C> iterator() { return b; } }",
            Some(for_each("A.java", "iterator")),
        ),
        (
            "A.java",
            "class A { void close() {} }",
            "class A { void close() throws E {} }",
            Some(resource("A.java", "close")),
        ),
        (
            "a.kt",
            "class A : AutoCloseable { override fun close() {} }",
            "class A : AutoCloseable { }",
            Some(resource("a.kt", "close")),
        ),
        (
            "A.java",
            "class A { static void close() {} void close(int x) {} }",
            "class A { static int close() {} void close(long x) {} }",
            None,
        ),
        (
            "p/package-info.java",
            "package p;",
            "@NullMarked package p;",
            Some(implicit("p/package-info.java")),
        ),
        (
            "module-info.java",
            "module m { exports p; }",
            "module m { }",
            Some(implicit("module-info.java")),
        ),
        (
            "java/lang/A.java",
            "package java.lang; class A { int x; }",
            "package java.lang; class A { long x; }",
            Some(implicit("java/lang/A.java")),
        ),
    ];
    for (path, before, after, reason) in cases {
        let found = search(&[(path, Some(before), Some(after))], &[OTHER]).1;
        assert_eq!(found, reason, "{before} -> {after}");
    }
}

/// REQ-0734: a type that appears, disappears, or changes its supertypes
/// adds the direct subtypes of each sealed supertype on either side of
/// the change, so an exhaustive `when` over that sealed type is found
/// even when it spells neither the sealed type nor the changed subtype.
#[test]
fn a_sealed_subtype_change_reaches_an_exhaustive_when() {
    let files = [
        ("p/S.kt", "package p\nsealed interface S"),
        ("p/A.kt", "package p\nclass A : S"),
        ("p/B.kt", "package p\nclass B : S"),
        (
            "p/Provider.kt",
            "package p\ninterface Provider { fun s(): S }",
        ),
        (
            "p/Use.kt",
            "package p\nfun f(p: Provider) = when (p.s()) { is A -> 1; is B -> 2 }",
        ),
        OTHER,
    ];
    let c = Some("package p\nclass C : S");
    // Added subtype in another file.
    let (paths, reason) = search(&[("p/C.kt", None, c)], &files);
    assert_eq!(reason, None);
    assert_eq!(paths, ["p/A.kt", "p/B.kt", "p/Use.kt"]);
    // Deleted subtype in another file.
    let (paths, reason) = search(&[("p/C.kt", c, None)], &files);
    assert_eq!(reason, None);
    assert_eq!(paths, ["p/A.kt", "p/B.kt", "p/Use.kt"]);
    // Supertype added or dropped.
    assert_eq!(
        edit(
            "p/C.kt",
            "package p\nclass C",
            "package p\nclass C : S",
            &files
        ),
        ["p/A.kt", "p/B.kt", "p/Use.kt"]
    );
    assert_eq!(
        edit(
            "p/C.kt",
            "package p\nclass C : S",
            "package p\nclass C",
            &files
        ),
        ["p/A.kt", "p/B.kt", "p/Use.kt"]
    );
    // A member-only edit on a sealed subtype does not add its siblings.
    assert!(
        edit(
            "p/C.kt",
            "package p\nclass C : S { fun m() = 1 }",
            "package p\nclass C : S { fun m() = 2L }",
            &files,
        )
        .is_empty()
    );
}

/// REQ-0734: a type whose header changes reaches users of workspace
/// members whose declared type spells it, while a member-only edit on
/// that type does not.
#[test]
fn a_type_header_change_reaches_users_of_members_typed_with_it() {
    let files = [
        ("p/X.java", "package p; interface X {}"),
        (
            "p/Table.java",
            "package p; class Table { Rows rows() { return null; } }",
        ),
        (
            "p/User.java",
            "package p; class User { void f(Table t) { X x = t.rows(); } }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Rows.java",
            "package p; class Rows implements X {}",
            "package p; class Rows {}",
            &files,
        ),
        ["p/Table.java", "p/User.java"]
    );
    assert_eq!(
        edit(
            "p/Rows.java",
            "package p; class Rows implements X { int a; }",
            "package p; class Rows implements X { long a; }",
            &files,
        ),
        ["p/Table.java"]
    );
}

/// REQ-0734: a held after text reuses the bounded Salsa memo for both
/// declaration and header hashes without re-hashing on repeated calls.
#[test]
fn held_after_text_reuses_memoized_declaration_and_header_hashes() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let before = "package p; class Rows implements X {}";
    let after = "package p; class Rows {}";
    db.add_file_at("p/Rows.java", after, Language::Java);
    db.add_file_at(
        "p/Table.java",
        "package p; class Table { Rows rows() { return null; } }",
        Language::Java,
    );
    let (_, user) = db.add_file_at(
        "p/User.java",
        "package p; class User { void f(Table t) { X x = t.rows(); } }",
        Language::Java,
    );
    db.seal_workspace();
    let change = ChangedFile {
        path: "p/Rows.java".into(),
        before: Some(before.into()),
        after: Some(after.into()),
    };
    let first = dependent_files(db.db(), std::slice::from_ref(&change));
    assert!(first.files.contains(&user));
    *logs.lock() = Some(Vec::new());
    let second = dependent_files(db.db(), std::slice::from_ref(&change));
    assert_eq!(second, first);
    let queries = logs.lock().take().unwrap().join("\n");
    assert!(
        !queries.contains("declaration_hashes("),
        "held after text should reuse cached hashes: {queries}"
    );
}

#[test]
fn empty_identical_and_non_jvm_changes_have_no_dependents() {
    let files = [("p/B.java", "class B extends A {}"), OTHER];
    let identical = "class A {}";
    for change in [
        Vec::new(),
        vec![("p/A.java", Some(identical), Some(identical))],
        vec![("p/A.java", None, None)],
        vec![("p/A.scala", Some("class A"), Some("class A extends B"))],
    ] {
        assert_eq!(search(&change, &files), (Vec::new(), None));
    }
}

#[test]
fn workspace_widening_reasons_explain_the_specific_implicit_route() {
    for (by, phrase, name) in [
        (ImplicitUse::KotlinOperator, "a Kotlin operator", "plus"),
        (
            ImplicitUse::EnhancedFor,
            "a Java enhanced for statement",
            "iterator",
        ),
        (
            ImplicitUse::TryWithResources,
            "a Java try-with-resources statement",
            "close",
        ),
    ] {
        let reason = WholeWorkspaceReason::ImplicitUse {
            path: "p/A.kt".into(),
            name: name.into(),
            by,
        };
        assert_eq!(
            reason.to_string(),
            format!("{phrase} can call `{name}`, which changed in p/A.kt")
        );
    }
    let file = WholeWorkspaceReason::ImplicitFile {
        path: "module-info.java".into(),
    };
    assert_eq!(
        file.to_string(),
        "other files depend on module-info.java without naming it"
    );
    let unknown = WholeWorkspaceReason::UnknownKotlinModule {
        path: "p/Old.kt".into(),
    };
    assert_eq!(
        unknown.to_string(),
        "the Kotlin module name of removed file p/Old.kt is unknown"
    );
}

#[test]
fn reordered_top_level_declarations_and_equal_multisets_have_no_dependents() {
    let users = [
        (
            "Java.java",
            "class Java { void f() { ApiKt.alpha(); ApiKt.beta(); } }",
        ),
        ("Kotlin.kt", "fun f() = alpha() + beta()"),
    ];
    let before = "fun alpha() = 1\nfun beta() = 2";
    let after = "fun beta() = 2\nfun alpha() = 1";
    assert!(edit("Api.kt", before, after, &users).is_empty());
    // Even in erroneous recovery input, removing an equal declaration
    // must not be hidden by another declaration with the same hash.
    let old = "fun alpha() = 1\nfun alpha() = 1\nfun beta() = 2";
    assert_eq!(
        edit("Api.kt", old, before, &users),
        ["Java.java", "Kotlin.kt"]
    );
}

#[test]
fn a_batch_unions_changed_names_excludes_edited_files_and_preserves_workspace_order() {
    let changes = [
        (
            "p/One.java",
            Some("package p; class One { int one() { return 1; } }"),
            Some("package p; class One { long one() { return 1; } Two two; }"),
        ),
        (
            "p/Two.kt",
            Some("package p\nclass Two { fun two() = 0 }"),
            Some("package p\nclass Two { fun two() = 0L; val one: One? = null }"),
        ),
    ];
    let files = [
        ("p/Second.kt", "package p\nfun read(x: Two) = x.two()"),
        OTHER,
        ("p/Both.java", "package p; class Both { One a; Two b; }"),
        (
            "p/First.java",
            "package p; class First { long read(One x) { return x.one(); } }",
        ),
    ];
    let expected = vec!["p/Second.kt", "p/Both.java", "p/First.java"];
    let (actual, reason) = search(&changes, &files);
    assert_eq!(actual, expected);
    assert_eq!(reason, None);
    let reversed = [changes[1], changes[0]];
    assert_eq!(
        search(&reversed, &files),
        (expected.into_iter().map(str::to_owned).collect(), None)
    );
}

#[test]
fn whole_workspace_reason_keeps_the_first_implicit_change_in_batch_order() {
    let changes = [
        (
            "A.java",
            Some("class A { void close() {} }"),
            Some("class A { void close() throws E {} }"),
        ),
        (
            "B.kt",
            Some("operator fun B.plus(x: B) = 0"),
            Some("operator fun B.plus(x: B) = 0L"),
        ),
    ];
    let first = search(&changes, &[OTHER]);
    assert_eq!(
        first.1,
        Some(WholeWorkspaceReason::ImplicitUse {
            path: "A.java".into(),
            name: "close".into(),
            by: ImplicitUse::TryWithResources
        })
    );
    let reverse = search(&[changes[1], changes[0]], &[OTHER]);
    assert_eq!(
        reverse.1,
        Some(WholeWorkspaceReason::ImplicitUse {
            path: "B.kt".into(),
            name: "plus".into(),
            by: ImplicitUse::KotlinOperator
        })
    );
}
