// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_salsa::TestDb;

use vlie_formatter::imports::ImportLayout;
use vlie_ide_edit::formatting::FormatOptions;
use {
    vlie_ide_code_actions::code_actions::{code_actions, compute_code_action},
    vlie_ide_edit::code_action_api::CodeActionKind,
};

fn rewrite(text: &str, at: &str) -> Option<String> {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public class Object { public String toString(){return null;} }",
    );
    let file = db.add_java(text).0;
    db.seal_workspace();
    let offset = TextSize::of(&text[..text.rfind(at).unwrap()]);
    let actions: Vec<_> = code_actions(
        db.db(),
        file,
        Some(TextRange::empty(offset)),
        &[],
        &[],
        &|kind| kind == CodeActionKind::Rewrite,
        &ImportLayout::default,
    )
    .into_iter()
    .filter(|action| action.id == "add-override")
    .collect();
    let action = actions.first()?;
    assert_eq!(actions.len(), 1);
    assert_eq!(action.title, "Add '@Override'");
    assert_eq!(action.diagnostic, None);
    let tx = compute_code_action(db.db(), file, &action.data, &FormatOptions::default()).unwrap();
    Some(vlie_ide_edit::transaction::apply(
        text,
        &tx.file_edits[0].edits,
    ))
}

#[test]
fn override_language_level_gates_offer_and_stale_resolve() {
    for (text, method, minimum) in [
        (
            "class B { void run() {} } class C extends B { void run() {} }",
            "run",
            5,
        ),
        (
            "interface I { void run(); } class C implements I { public void run() {} }",
            "run",
            6,
        ),
        (
            "@interface A { String value(); } abstract class C implements A { public String value() { return null; } }",
            "value",
            6,
        ),
    ] {
        let (mut db, file) = TestDb::single_java(text);
        db.seal_workspace();
        let id = file.file_id(db.db());
        let offset = TextSize::of(&text[..text.rfind(method).unwrap()]);
        let mut cached = None;
        for release in [6, 5, 4] {
            let versions = vlie_salsa::LanguageVersions::new(
                db.db(),
                [(
                    id,
                    vlie_core::TargetVersions {
                        java: vlie_core::JavaVersion(release),
                        ..Default::default()
                    },
                )]
                .into_iter()
                .collect(),
                Default::default(),
            );
            db.db_mut().set_language_versions(versions);
            let actions: Vec<_> = code_actions(
                db.db(),
                file,
                Some(TextRange::empty(offset)),
                &[],
                &[],
                &|kind| kind == CodeActionKind::Rewrite,
                &ImportLayout::default,
            )
            .into_iter()
            .filter(|action| action.id == "add-override")
            .collect();
            assert_eq!(
                actions.len(),
                usize::from(release >= minimum),
                "{text}, Java {release}"
            );
            if let Some(action) = actions.first() {
                cached = Some(action.data.clone());
            }
            let result = compute_code_action(
                db.db(),
                file,
                cached.as_ref().unwrap(),
                &FormatOptions::default(),
            );
            assert_eq!(result.is_ok(), release >= minimum, "{text}, Java {release}");
            if release < minimum {
                assert!(matches!(
                    result,
                    Err(vlie_ide_edit::transaction::TransactionError::StaleContent(
                        _
                    ))
                ));
            }
        }
    }
}

#[test]
fn override_requires_the_entire_selection_to_be_in_the_header() {
    let text = "interface I { void run(); } class A implements I { public void run() {} }";
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let start = TextSize::of(&text[..text.find("public").unwrap()]);
    for (selection, expected) in [("public void run()", 1), ("public void run() {", 0)] {
        let range = TextRange::at(start, TextSize::of(selection));
        let actions: Vec<_> = code_actions(
            db.db(),
            file,
            Some(range),
            &[],
            &[],
            &|_| true,
            &ImportLayout::default,
        )
        .into_iter()
        .filter(|action| action.id == "add-override")
        .collect();
        assert_eq!(actions.len(), expected, "{selection}");
    }
}

#[test]
fn override_preserves_docs_annotations_indent_and_line_endings() {
    let text = "class B { void run(int n) {} }\r\nclass C extends B {\r\n\t/** Doc. */\r\n\t@Deprecated public void run(int n) {}\r\n}";
    for at in ["@Deprecated", "public", "void", "run", "int n"] {
        assert_eq!(
            rewrite(text, at),
            Some(text.replace("@Deprecated", "@Override\r\n\t@Deprecated")),
            "{at}"
        );
    }
}

#[test]
fn override_uses_the_matching_supertype_signature() {
    for text in [
        "interface I { void run(); } class A implements I { public void run() {} }",
        "interface I { void run(); } interface J extends I { public void run(); }",
        "class A { public String toString() { return null; } }",
        "class B { void run() {} } class A extends B { void run(int x) {} public void run() {} }",
    ] {
        assert_eq!(
            rewrite(text, "public"),
            Some(text.replace("public", "@Override\npublic")),
            "{text}"
        );
    }
}

#[test]
fn override_skips_ineligible_methods_and_bodies() {
    for (declaration, at) in [
        ("@Override void run() {}", "run"),
        ("@java.lang.Override void run() {}", "run"),
        ("static void run() {}", "run"),
        ("private void run() {}", "run"),
        ("void other() {}", "other"),
        ("void run(int x) {}", "run"),
        ("void run() { return; }", "return"),
        ("C() {}", "C()"),
        (
            "void f() { class Local extends B { void run() {} } }",
            "run",
        ),
        ("B b = new B() { void run() {} };", "run"),
    ] {
        let text = format!("class B {{ void run() {{}} }} class C extends B {{ {declaration} }}");
        assert_eq!(rewrite(&text, at), None, "{declaration}");
    }
}

#[test]
fn override_is_not_offered_when_no_spelling_resolves() {
    let text = "interface I { void run(); } class C implements I { @interface Override {} class java {}\n    public void run() {} }";
    assert_eq!(rewrite(text, "run"), None);
}

#[test]
fn override_qualifies_when_a_member_shadows_java_lang_override() {
    let text = "interface I { void run(); } class C implements I { @interface Override {}\n    @Override public void run() {} }";
    assert_eq!(
        rewrite(text, "run"),
        Some(text.replace("@Override", "@java.lang.Override\n    @Override"))
    );
}

/// A Java method is offered `@Override` in every view of its file, and the
/// edit is the same.
#[test]
fn a_shared_java_method_is_offered_override_in_every_view() {
    use std::collections::BTreeMap;
    use vlie_core::{Language, TargetPlatform};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let cid = |name: &str| CompilationId {
        module: "app".into(),
        name: name.into(),
    };
    let text =
        "package p; interface I { void run(); } class A implements I { public void run() {} }";
    let mut db = TestDb::new();
    let mut by_file = BTreeMap::new();
    let mut views = Vec::new();
    for set in ["common", "threaded", "jvm"] {
        let (file, id) = db.add_file_at("A.java", text, Language::Java);
        by_file.insert(id, cid(set));
        views.push((set, file));
    }
    db.seal_workspace();
    let meta = BTreeMap::from([
        (
            cid("common"),
            Compilation {
                target_platform: TargetPlatform::Common,
                ..Compilation::default()
            },
        ),
        (
            cid("threaded"),
            Compilation {
                target_platform: TargetPlatform::Jvm,
                kmp_depends_on: vec![cid("common")],
                ..Compilation::default()
            },
        ),
        (
            cid("jvm"),
            Compilation {
                target_platform: TargetPlatform::Jvm,
                kmp_depends_on: vec![cid("common"), cid("threaded")],
                ..Compilation::default()
            },
        ),
    ]);
    let table = FileCompilations::new(db.db(), by_file, meta);
    db.db_mut().set_file_compilations(table);

    let at = TextSize::try_from(text.rfind("run").unwrap()).unwrap();
    for (set, file) in views {
        let rewrites = |kind| kind == CodeActionKind::Rewrite;
        let actions: Vec<_> = code_actions(
            db.db(),
            file,
            Some(TextRange::empty(at)),
            &[],
            &[],
            &rewrites,
            &ImportLayout::default,
        )
        .into_iter()
        .filter(|action| action.id == "add-override")
        .collect();
        assert_eq!(actions.len(), 1, "{set}");
        let fix = compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default())
            .unwrap();
        let fixed = vlie_ide_edit::transaction::apply(text, &fix.file_edits[0].edits);
        assert!(
            fixed.contains("@Override\npublic void run() {}"),
            "{set}: {fixed}"
        );
    }
}
