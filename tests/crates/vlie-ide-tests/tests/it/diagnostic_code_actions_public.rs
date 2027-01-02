// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_formatter::{FormatOptions, imports::ImportLayout};
use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::transaction::TransactionError;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;

#[test]
fn conflicting_names_qualify_only_the_use_in_java_and_kotlin() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Helper {}");
    let java = "import a.Helper;\nclass A { Helper h; }";
    let kotlin = "import a.Other as Helper\nclass A(val h: Helper)";
    let local = "class Helper {}\nclass A { Helper h; }";
    let cases = [
        (db.add_java(java).0, DiagnosticKind::UnresolvedTypeRef, java),
        (
            db.add_kotlin(kotlin).0,
            DiagnosticKind::KUnresolvedTypeRef,
            kotlin,
        ),
        (
            db.add_java(local).0,
            DiagnosticKind::UnresolvedTypeRef,
            local,
        ),
    ];
    db.seal_workspace();
    for (file, kind, text) in cases {
        let diagnostic = unresolved_in(kind, text, "Helper");
        let actions = code_actions(db.db(), file, &[diagnostic]);
        assert_eq!(actions.len(), 1, "{text}");
        assert_eq!(actions[0].title, "Qualify as 'b.Helper'", "{text}");
        assert!(actions[0].preferred);
        let tx = compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default())
            .unwrap();
        let at = text.rfind("Helper").unwrap();
        let mut expected = text.to_owned();
        expected.insert_str(at, "b.");
        assert_eq!(
            vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
            expected
        );
    }
}

#[test]
fn fix_all_combines_imports_and_a_qualification() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Helper {}");
    db.add_java("package b; public class Single {}");
    let text = "import a.Helper;\nimport a.Unused;\nclass A { Helper h; Single s; }";
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = [
        unused(text, "import a.Unused;"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Helper"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Single"),
    ];
    assert_eq!(
        source_action(&db, file, &shown, CodeActionKind::FixAll).unwrap(),
        "import a.Helper;\nimport b.Single;\nclass A { b.Helper h; Single s; }"
    );
}

#[test]
fn fix_all_keeps_the_first_overlapping_qualification_and_rejects_stale_ranges() {
    let text = "class A { Helper h; }";
    let (db, file) = TestDb::single_java(text);
    let qualify = |name: &str| CodeActionData::QualifyName {
        fqn: name.into(),
        start: 10,
        end: 16,
    };
    let batch = CodeActionData::FixAll {
        fixes: vec![qualify("b.Helper"), qualify("c.Helper")],
    };
    let tx = compute_code_action(db.db(), file, &batch, &FormatOptions::default()).unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
        "class A { b.Helper h; }"
    );
    assert_eq!(
        compute_code_action(
            db.db(),
            file,
            &qualify("b.Other"),
            &FormatOptions::default()
        ),
        Err(TransactionError::StaleContent(file.file_id(db.db())))
    );
}

fn unresolved(name: &str, at: u32) -> Diagnostic {
    Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        TextRange::at(TextSize::from(at), TextSize::of(name)),
        [SmolStr::new(name)],
    )
}

pub(super) fn unresolved_in(kind: DiagnosticKind, text: &str, name: &str) -> Diagnostic {
    let at = text.rfind(name).unwrap();
    Diagnostic::with_args(
        kind,
        TextRange::at(TextSize::from(at as u32), TextSize::of(name)),
        [SmolStr::new(name)],
    )
}

pub(super) fn unused(text: &str, statement: &str) -> Diagnostic {
    let start = text.find(statement).unwrap();
    Diagnostic::with_args(
        DiagnosticKind::UnusedImport,
        TextRange::at(TextSize::from(start as u32), TextSize::of(statement)),
        [SmolStr::new(statement)],
    )
}

/// The quickfix code actions `diagnostics` offer.
fn code_actions(
    db: &VlieDatabase,
    file: SourceFile,
    diagnostics: &[Diagnostic],
) -> Vec<CodeAction> {
    vlie_ide_code_actions::code_actions::code_actions(
        db,
        file,
        None,
        diagnostics,
        &[],
        &|kind| kind == CodeActionKind::QuickFix,
        &ImportLayout::default,
    )
}

/// The source action of `kind` over `shown`, applied to `text`.
fn source_action(
    db: &TestDb,
    file: SourceFile,
    shown: &[Diagnostic],
    kind: CodeActionKind,
) -> Option<String> {
    source_action_with(db, file, shown, kind, &FormatOptions::default())
}

/// [`source_action`] with the file's import layout set by `options`.
pub(super) fn source_action_with(
    db: &TestDb,
    file: SourceFile,
    shown: &[Diagnostic],
    kind: CodeActionKind,
    options: &FormatOptions,
) -> Option<String> {
    let layout = || options.imports;
    let actions = vlie_ide_code_actions::code_actions::code_actions(
        db.db(),
        file,
        None,
        &[],
        shown,
        &|k| k == kind,
        &layout,
    );
    let action = actions.first()?;
    assert_eq!(action.kind, kind);
    let fix = compute_code_action(db.db(), file, &action.data, options).unwrap();
    Some(vlie_ide_edit::transaction::apply(
        file.content(db.db()),
        &fix.file_edits[0].edits,
    ))
}

/// REQ-9933: a lone candidate is preferred and one of two isn't.
#[test]
fn only_a_sole_fix_is_preferred() {
    let mut db = TestDb::new();
    db.add_java("package p.one;\npublic class Helper {}");
    db.add_java("package p.two;\npublic class Helper {}");
    db.add_java("package p.one;\npublic class Single {}");
    let user = "package q;\nclass User { Helper h; Single s; }";
    let (file, _) = db.add_java(user);
    db.seal_workspace();
    let diagnostics = [
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, user, "Helper"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, user, "Single"),
    ];
    let actions = code_actions(db.db(), file, &diagnostics);
    let preferred: Vec<(&str, bool)> = actions
        .iter()
        .map(|a| (a.title.as_str(), a.preferred))
        .collect();
    assert_eq!(
        preferred,
        [
            ("Import 'p.one.Helper'", false),
            ("Import 'p.two.Helper'", false),
            ("Import 'p.one.Single'", true),
        ]
    );
}

/// REQ-9931: organize imports removes the unused, orders the rest, and
/// isn't offered for an organized block, in Java and Kotlin.
#[test]
fn organize_imports_is_a_source_action_in_java_and_kotlin() {
    let text = "package q;\nimport java.util.Map;\nimport java.util.List;\nimport java.io.File;\nclass A { Map<String, String> m; List<String> l; }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let shown = [unused(text, "import java.io.File;")];
    let after = source_action(&db, file, &shown, CodeActionKind::OrganizeImports).unwrap();
    assert_eq!(
        after,
        "package q;\nimport java.util.List;\nimport java.util.Map;\nclass A { Map<String, String> m; List<String> l; }\n"
    );
    let mut db = TestDb::new();
    let (file, _) = db.add_java(&after);
    db.seal_workspace();
    assert_eq!(
        source_action(&db, file, &[], CodeActionKind::OrganizeImports),
        None
    );

    let text = "package k\nimport b.B\nimport a.A\nimport b.B\nclass K\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    let after = source_action(&db, file, &[], CodeActionKind::OrganizeImports).unwrap();
    assert_eq!(after, "package k\nimport a.A\nimport b.B\nclass K\n");
}

/// REQ-9931: organizing removes the unused imports of a file with no
/// unresolved name and keeps them in one with an unresolved name, which it
/// still orders, and `organized_text` is `None` for an organized block.
#[test]
fn organize_keeps_unused_imports_of_a_file_with_an_unresolved_name() {
    let text = "package q;\nimport java.util.Map;\nimport java.io.File;\nclass A { Map<String, String> m; Missing x; }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let options = FormatOptions::default();
    let unused = unused(text, "import java.io.File;");
    let missing = unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Missing");

    let after = vlie_ide_code_actions::code_actions::organized_text(
        db.db(),
        file,
        std::slice::from_ref(&unused),
        &options,
    );
    assert_eq!(
        after.as_deref(),
        Some("package q;\nimport java.util.Map;\nclass A { Map<String, String> m; Missing x; }\n")
    );
    let after = vlie_ide_code_actions::code_actions::organized_text(
        db.db(),
        file,
        &[unused, missing],
        &options,
    );
    assert_eq!(
        after.as_deref(),
        Some(
            "package q;\nimport java.io.File;\nimport java.util.Map;\nclass A { Map<String, String> m; Missing x; }\n"
        )
    );
    let mut db = TestDb::new();
    let (file, _) =
        db.add_java("package q;\nimport java.io.File;\nimport java.util.Map;\nclass A {}\n");
    db.seal_workspace();
    assert_eq!(
        vlie_ide_code_actions::code_actions::organized_text(db.db(), file, &[], &options),
        None
    );
}

/// REQ-9931: every kind of unresolved name, in Java and Kotlin, keeps the
/// unused imports of its file.
#[test]
fn each_unresolved_name_kind_keeps_the_unused_imports() {
    let text = "package q;\nimport java.util.Map;\nimport java.io.File;\nclass A { Map<String, String> m; Missing x; }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let options = FormatOptions::default();
    let unused = unused(text, "import java.io.File;");
    let kinds = [
        DiagnosticKind::UnresolvedName,
        DiagnosticKind::UnresolvedTypeRef,
        DiagnosticKind::UnresolvedQualifierSegment,
        DiagnosticKind::UnresolvedMethod,
        DiagnosticKind::UnresolvedField,
        DiagnosticKind::UnresolvedImport,
        DiagnosticKind::KUnresolvedImport,
        DiagnosticKind::KUnresolvedTypeRef,
        DiagnosticKind::KUnresolvedReference,
        DiagnosticKind::KUnresolvedReferenceWrongReceiver,
    ];
    for kind in kinds {
        let missing = unresolved_in(kind, text, "Missing");
        let after = vlie_ide_code_actions::code_actions::organized_text(
            db.db(),
            file,
            &[unused.clone(), missing],
            &options,
        );
        assert_eq!(
            after.as_deref(),
            Some(
                "package q;\nimport java.io.File;\nimport java.util.Map;\nclass A { Map<String, String> m; Missing x; }\n"
            ),
            "{kind:?}"
        );
    }
}

/// REQ-9932: fix-all removes the unused import and adds only the
/// one-candidate import, in one edit, in Java and Kotlin.
#[test]
fn fix_all_applies_only_the_fixes_that_need_no_choice() {
    let mut db = TestDb::new();
    db.add_java("package p.one;\npublic class Helper {}");
    db.add_java("package p.two;\npublic class Helper {}");
    db.add_java("package p.one;\npublic class Single {}");
    let text = "package q;\nimport java.io.File;\nclass User { Helper h; Single s; }";
    let (file, _) = db.add_java(text);
    let kt = "package k\nimport java.io.File\nclass K(val h: Helper, val s: Single)";
    let (kotlin, _) = db.add_kotlin(kt);
    db.seal_workspace();
    let shown = [
        unused(text, "import java.io.File;"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Helper"),
        unresolved_in(DiagnosticKind::UnresolvedTypeRef, text, "Single"),
    ];
    let after = source_action(&db, file, &shown, CodeActionKind::FixAll).unwrap();
    assert_eq!(
        after,
        "package q;\nimport p.one.Single;\nclass User { Helper h; Single s; }"
    );
    let shown = [
        unresolved_in(DiagnosticKind::KUnresolvedTypeRef, kt, "Helper"),
        unresolved_in(DiagnosticKind::KUnresolvedTypeRef, kt, "Single"),
    ];
    let after = source_action(&db, kotlin, &shown, CodeActionKind::FixAll).unwrap();
    assert_eq!(
        after,
        "package k\nimport java.io.File\nimport p.one.Single\nclass K(val h: Helper, val s: Single)"
    );
    assert_eq!(
        source_action(&db, kotlin, &shown[..1], CodeActionKind::FixAll),
        None
    );
}

/// REQ-8770: an unresolved qualifier is an unresolved name too, so
/// `Helper.one()` offers `Helper`'s import, and a dotted qualifier, a
/// package path, offers none.
#[test]
fn an_unresolved_qualifier_offers_its_imports() {
    let mut db = TestDb::new();
    db.add_java("package p;\npublic class Helper { public static void one() {} }");
    let user = "package q;\nclass User { void f() { Helper.one(); } }";
    let (file, _) = db.add_java(user);
    db.seal_workspace();
    let shown = [unresolved_in(
        DiagnosticKind::UnresolvedQualifierSegment,
        user,
        "Helper",
    )];
    let titles: Vec<String> = code_actions(db.db(), file, &shown)
        .into_iter()
        .map(|a| a.title)
        .collect();
    assert_eq!(titles, ["Import 'p.Helper'"]);
    let dotted = [Diagnostic::with_args(
        DiagnosticKind::UnresolvedQualifierSegment,
        shown[0].range,
        [SmolStr::new("p.Helper")],
    )];
    assert!(code_actions(db.db(), file, &dotted).is_empty());
}

/// REQ-8770, REQ-1465: an unresolved type name offers one import per
/// candidate, and resolving one inserts its import.
#[test]
fn an_unresolved_type_offers_its_imports() {
    let mut db = TestDb::new();
    db.add_java("package p.one;\npublic class Helper {}");
    db.add_java("package p.two;\npublic class Helper {}");
    let user = "package q;\nimport java.io.File;\nclass User { Helper h; }";
    let (file, _) = db.add_java(user);
    db.seal_workspace();
    let actions = code_actions(db.db(), file, &[unresolved("Helper", 40)]);
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, ["Import 'p.one.Helper'", "Import 'p.two.Helper'"]);
    assert!(actions.iter().all(|a| a.diagnostic == Some(0)));
    let fix =
        compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    assert_eq!(
        fix.file_edits[0].edits[0].new_text,
        "\nimport p.one.Helper;"
    );
}

/// The registered kinds are the registry's, once each, so a provider of
/// a new kind registers it.
#[test]
fn the_offered_kinds_are_the_registrys() {
    assert_eq!(
        CodeActionRegistry::default().offered_kinds(),
        [
            CodeActionKind::QuickFix,
            CodeActionKind::OrganizeImports,
            CodeActionKind::FixAll,
            CodeActionKind::Rewrite,
            CodeActionKind::Extract,
        ]
    );
    assert_eq!(
        CodeActionData::FixAll { fixes: Vec::new() }.kind(),
        CodeActionKind::FixAll
    );
}

/// REQ-9930: removing an unused Kotlin import deletes its line, an alias
/// included.
#[test]
fn an_unused_kotlin_import_is_removed_with_its_line() {
    let text = "package p\n\nimport java.util.Map\nimport java.util.List as L\n\nclass A\n";
    let (db, file) = TestDb::single_kotlin(text);
    let statement = "import java.util.List as L";
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::KUnusedImport,
        TextRange::at(
            TextSize::from(text.find(statement).unwrap() as u32),
            TextSize::of(statement),
        ),
        [SmolStr::new("java.util.List")],
    );
    let actions = code_actions(db.db(), file, &[diagnostic]);
    assert_eq!(actions[0].title, "Remove unused import 'java.util.List'");
    let fix =
        compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    let after = vlie_ide_edit::transaction::apply(text, &fix.file_edits[0].edits);
    assert_eq!(after, "package p\n\nimport java.util.Map\n\nclass A\n");
}

/// REQ-8771: removing an unused import deletes its line and leaves no
/// blank line in the import block.
#[test]
fn an_unused_import_is_removed_with_its_line() {
    let text =
        "import java.util.List;\nimport java.util.Map;\nclass A { Map<String, String> m; }\n";
    let start = text.find("import java.util.List").unwrap();
    let end = start + "import java.util.List;".len();
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnusedImport,
        TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32)),
        [SmolStr::new("java.util.List")],
    );
    let actions = code_actions(db.db(), file, &[diagnostic]);
    assert_eq!(actions[0].title, "Remove unused import 'java.util.List'");
    let fix =
        compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    let after = vlie_ide_edit::transaction::apply(text, &fix.file_edits[0].edits);
    assert_eq!(
        after,
        "import java.util.Map;\nclass A { Map<String, String> m; }\n"
    );
}

#[test]
fn a_lower_case_name_offers_no_import() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("class A { int f() { return value; } }");
    db.seal_workspace();
    assert!(code_actions(db.db(), file, &[unresolved("value", 27)]).is_empty());
}

fn two_spaces() -> FormatOptions {
    FormatOptions::new(vlie_core::IndentStyle::Spaces, 2, 100)
}

fn tabs() -> FormatOptions {
    FormatOptions::new(vlie_core::IndentStyle::Tabs, 4, 100)
}

/// `quickfix` code actions, organize imports, Fix all and the add-import transaction
/// keep their results under non-default settings, in Java and Kotlin.
#[test]
fn import_fixes_keep_their_edits_under_non_default_options() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Single {}");
    db.add_kotlin("package k\n\nclass Pick\n");
    let java = "import a.Unused;\nclass A { Single s; }";
    let kotlin = "import a.Unused\n\nclass B(val p: Pick)";
    let java_file = db.add_java(java).0;
    let kotlin_file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    for options in [two_spaces(), tabs()] {
        let tx =
            vlie_ide_edit::import_transaction(db.db(), java_file, "b.Single", &options).unwrap();
        assert_eq!(
            vlie_ide_edit::transaction::apply(java, &tx.file_edits[0].edits),
            "import a.Unused;\nimport b.Single;\nclass A { Single s; }"
        );
        let tx =
            vlie_ide_edit::import_transaction(db.db(), kotlin_file, "k.Pick", &options).unwrap();
        assert_eq!(
            vlie_ide_edit::transaction::apply(kotlin, &tx.file_edits[0].edits),
            "import a.Unused\nimport k.Pick\n\nclass B(val p: Pick)"
        );
        for (file, text, kind, name, expected) in [
            (
                java_file,
                java,
                DiagnosticKind::UnresolvedTypeRef,
                "Single",
                "import a.Unused;\nimport b.Single;\nclass A { Single s; }",
            ),
            (
                kotlin_file,
                kotlin,
                DiagnosticKind::KUnresolvedTypeRef,
                "Pick",
                "import a.Unused\nimport k.Pick\n\nclass B(val p: Pick)",
            ),
        ] {
            let shown = [unresolved_in(kind, text, name)];
            let actions = vlie_ide_code_actions::code_actions::code_actions(
                db.db(),
                file,
                None,
                &[],
                &shown,
                &|k| k == CodeActionKind::FixAll,
                &ImportLayout::default,
            );
            let tx = compute_code_action(db.db(), file, &actions[0].data, &options).unwrap();
            assert_eq!(
                vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
                expected
            );
        }
    }
}

/// Kotlin scripts are Kotlin source: import fixes, organize imports and
/// Fix all are offered in `.kts` files.
#[test]
fn kotlin_script_gets_import_organize_and_fix_all_actions() {
    let mut db = TestDb::new();
    db.add_java("package p.one;\npublic class Single {}");
    let text = "import b.B\nimport a.A\nval s: Single? = null\n";
    let (file, _) = db.add_file_lang(text, Language::KotlinScript);
    let call = "val s = Single.make()\n";
    let (call_file, _) = db.add_file_lang(call, Language::KotlinScript);
    db.seal_workspace();
    let shown = [unresolved_in(
        DiagnosticKind::KUnresolvedTypeRef,
        text,
        "Single",
    )];
    let actions = code_actions(db.db(), file, &shown);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Import 'p.one.Single'");
    assert_eq!(
        source_action(&db, file, &[], CodeActionKind::OrganizeImports).unwrap(),
        "import a.A\nimport b.B\nval s: Single? = null\n"
    );
    assert_eq!(
        source_action(&db, file, &shown, CodeActionKind::FixAll).unwrap(),
        "import b.B\nimport a.A\nimport p.one.Single\nval s: Single? = null\n"
    );

    let shown = [unresolved_in(
        DiagnosticKind::KUnresolvedReference,
        call,
        "Single",
    )];
    let actions = code_actions(db.db(), call_file, &shown);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Import 'p.one.Single'");
    let tx = compute_code_action(
        db.db(),
        call_file,
        &actions[0].data,
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(call, &tx.file_edits[0].edits),
        "import p.one.Single\n\nval s = Single.make()\n"
    );
}

/// REQ-8770 and REQ-9932: the first script import follows both header forms.
#[test]
fn kotlin_script_import_follows_shebang_and_file_annotation() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Single {}");
    let text = "#!/usr/bin/env kotlin\n@file:Suppress(\"unused\")\n\nval s: Single? = null\n";
    let (file, _) = db.add_file_lang(text, Language::KotlinScript);
    db.seal_workspace();
    let shown = [unresolved_in(
        DiagnosticKind::KUnresolvedTypeRef,
        text,
        "Single",
    )];
    let actions = code_actions(db.db(), file, &shown);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Import 'p.Single'");
    let tx =
        compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    let expected = "#!/usr/bin/env kotlin\n@file:Suppress(\"unused\")\n\nimport p.Single\n\nval s: Single? = null\n";
    assert_eq!(
        vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
        expected
    );
    assert_eq!(
        source_action(&db, file, &shown, CodeActionKind::FixAll).as_deref(),
        Some(expected)
    );
}

#[test]
fn replace_text_offers_only_the_rewrite_a_diagnostic_carries() {
    let mut db = TestDb::new();
    let text = "class A { int f(String s) { return Integer.valueOf(s).intValue(); } }";
    let file = db.add_java(text).0;
    db.seal_workspace();
    let at = text.find("Integer.valueOf").unwrap();
    let end = text.find(".intValue()").unwrap() + ".intValue()".len();
    let range = TextRange::new(TextSize::from(at as u32), TextSize::from(end as u32));
    let bare = Diagnostic::new(DiagnosticKind::TemporaryObjectOnStringParse, range);
    assert!(code_actions(db.db(), file, std::slice::from_ref(&bare)).is_empty());

    let carried = bare.with_replacement(vlie_diagnostics::TextReplacement {
        range,
        text: "Integer.parseInt(s)".into(),
        title: "Call 'Integer.parseInt'".into(),
        names: Box::default(),
    });
    let actions = code_actions(db.db(), file, &[carried]);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Call 'Integer.parseInt'");
    assert!(actions[0].preferred);
    let tx =
        compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
        "class A { int f(String s) { return Integer.parseInt(s); } }"
    );
}

#[test]
fn eager_fixes_share_an_import_and_isolate_invalid_sites() {
    let text = "class A { int a() { return 0; } int b() { return 1; } int c() { return 2; } }";
    let (db, file) = TestDb::single_java(text);
    let diagnostic = |old: &str, replacement: &str| {
        let start = text.find(old).unwrap();
        let range = TextRange::new(
            TextSize::of(&text[..start]),
            TextSize::of(&text[..start + old.len()]),
        );
        Diagnostic::new(DiagnosticKind::ManualHashCombination, range).with_replacement(
            vlie_diagnostics::TextReplacement {
                range,
                text: replacement.into(),
                title: "Rewrite".into(),
                names: Box::new([vlie_diagnostics::TypeName {
                    at: 0,
                    fqn: "java.util.Objects".into(),
                    import: true,
                }]),
            },
        )
    };
    let shown = [
        diagnostic("0", "Objects.hash(0)"),
        diagnostic("1", "Objects.hash("),
        diagnostic("2", "Objects.hash(2)"),
    ];
    let edits = resolve_diagnostic_code_actions(
        db.db(),
        file,
        shown.iter(),
        &FormatOptions::default(),
        |tx| {
            Some(vlie_ide_edit::transaction::apply(
                text,
                &tx.file_edits[0].edits,
            ))
        },
    );
    for (index, original, replacement) in [(0, "0", "Objects.hash(0)"), (2, "2", "Objects.hash(2)")]
    {
        assert_eq!(
            edits[index],
            [ResolvedCodeAction {
                id: "replace-text".into(),
                title: "Rewrite".to_owned(),
                edit: format!(
                    "import java.util.Objects;\n\n{}",
                    text.replacen(original, replacement, 1)
                ),
            }],
        );
    }
    assert!(edits[1].is_empty());
}

#[test]
fn replace_text_refuses_a_range_the_file_no_longer_has() {
    let mut db = TestDb::new();
    let file = db.add_java("class A {}").0;
    db.seal_workspace();
    for (start, end) in [(3, 3), (5, 4), (4, 400)] {
        let data = CodeActionData::ReplaceText {
            start,
            end,
            text: "x".into(),
            import: None,
        };
        let result = compute_code_action(db.db(), file, &data, &FormatOptions::default());
        assert!(
            matches!(result, Err(TransactionError::StaleContent(_))),
            "{start}..{end}"
        );
    }
}

#[test]
fn replace_text_imports_a_type_unless_an_import_binds_it() {
    let mut db = TestDb::new();
    let plain = "class A { int f() { return 0; } }";
    let wildcard = "import java.util.*;\nclass A { int f() { return 0; } }";
    let files = [db.add_java(plain).0, db.add_java(wildcard).0];
    db.seal_workspace();
    let edits = |file, text: &str| {
        let at = text.find("return 0;").unwrap() as u32;
        let data = CodeActionData::ReplaceText {
            start: at,
            end: at + 9,
            text: "return Objects.hash(1);".into(),
            import: Some("java.util.Objects".into()),
        };
        let tx = compute_code_action(db.db(), file, &data, &FormatOptions::default()).unwrap();
        vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits)
    };
    assert_eq!(
        edits(files[0], plain),
        "import java.util.Objects;\n\nclass A { int f() { return Objects.hash(1); } }"
    );
    assert_eq!(
        edits(files[1], wildcard),
        "import java.util.*;\nclass A { int f() { return Objects.hash(1); } }"
    );
}

/// The file after the one fix that rewrites `old` to `new`, naming `name`
/// at `at` in `new`.
fn rewritten(text: &str, old: &str, new: &str, name: Option<(u32, &str, bool)>) -> String {
    rewrite(text, old, new, name).expect("the fix is offered")
}

/// The same file, or `None` when no fix is offered.
fn rewrite(text: &str, old: &str, new: &str, name: Option<(u32, &str, bool)>) -> Option<String> {
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let start = text.find(old).unwrap() as u32;
    let range = TextRange::new(
        TextSize::from(start),
        TextSize::from(start + old.len() as u32),
    );
    let diagnostic = Diagnostic::new(DiagnosticKind::ManualHashCombination, range)
        .with_replacement(vlie_diagnostics::TextReplacement {
            range,
            text: new.into(),
            title: "Rewrite".into(),
            names: name
                .map(|(at, fqn, import)| vlie_diagnostics::TypeName {
                    at,
                    fqn: fqn.into(),
                    import,
                })
                .into_iter()
                .collect(),
        });
    let actions = code_actions(db.db(), file, &[diagnostic]);
    let action = actions.first()?;
    let tx = compute_code_action(db.db(), file, &action.data, &FormatOptions::default()).unwrap();
    Some(vlie_ide_edit::transaction::apply(
        text,
        &tx.file_edits[0].edits,
    ))
}

#[test]
fn replace_text_spells_a_type_in_full_where_another_declaration_binds_its_name() {
    let objects = Some((7, "java.util.Objects", true));
    let call = "return Objects.hash(1);";
    let guava = "import com.google.common.base.Objects;\nclass A { int f() { return 0; } }";
    assert_eq!(
        rewritten(guava, "return 0;", call, objects),
        "import com.google.common.base.Objects;\nclass A { int f() { return java.util.Objects.hash(1); } }"
    );
    let top = "class A { int f() { return 0; } }\nclass Objects {}";
    assert_eq!(
        rewritten(top, "return 0;", call, objects),
        "class A { int f() { return java.util.Objects.hash(1); } }\nclass Objects {}"
    );
    let nested = "class A { class Objects {} int f() { return 0; } }";
    assert_eq!(
        rewritten(nested, "return 0;", call, objects),
        "class A { class Objects {} int f() { return java.util.Objects.hash(1); } }"
    );
    let wrapper = "class A { class Integer {} int f(String s) { return java.lang.Integer.valueOf(s).intValue(); } }";
    assert_eq!(
        rewritten(
            wrapper,
            "java.lang.Integer.valueOf(s).intValue()",
            "Integer.parseInt(s)",
            Some((0, "java.lang.Integer", false)),
        ),
        "class A { class Integer {} int f(String s) { return java.lang.Integer.parseInt(s); } }"
    );
}

/// A variable obscures the type of its name, and a type parameter shadows it
/// (JLS 6.4.1, 6.4.2).
#[test]
fn replace_text_spells_a_type_so_that_it_is_the_one_meant() {
    let objects = Some((7, "java.util.Objects", true));
    let call = "return Objects.hash(1);";
    let full = "return java.util.Objects.hash(1);";
    for source in [
        "class A { int f(String Objects) { return 0; } }",
        "class A { String Objects; int f() { return 0; } }",
        "class A<Objects> { int f() { return 0; } }",
        "class A { int f() { class Objects {} return 0; } }",
        "class A { void g() { class L { class Objects {} int f() { return 0; } } } }",
    ] {
        assert_eq!(
            rewritten(source, "return 0;", call, objects),
            source.replace("return 0;", full)
        );
    }
    let free = "class A { int f() { return 0; } int g(String Objects, int java) { return 1; } }";
    assert_eq!(
        rewritten(free, "return 0;", call, objects),
        format!(
            "import java.util.Objects;\n\n{}",
            free.replace("return 0;", call)
        )
    );
    // Neither spelling names the type here.
    let obscured = "class A { int f(String Objects, int java) { return 0; } }";
    assert_eq!(rewrite(obscured, "return 0;", call, objects), None);
}

#[test]
fn replace_text_keeps_the_rewrite_apart_from_the_code_around_it() {
    let text = "class A { int f(long v) { return(int) (v ^ (v >>> 32)); } }";
    assert_eq!(
        rewritten(text, "(int) (v ^ (v >>> 32))", "Long.hashCode(v)", None),
        "class A { int f(long v) { return Long.hashCode(v); } }"
    );
    let tight = "class A { int f(long v) { return 1+(int) (v ^ (v >>> 32)); } }";
    assert_eq!(
        rewritten(tight, "(int) (v ^ (v >>> 32))", "Long.hashCode(v)", None),
        "class A { int f(long v) { return 1+Long.hashCode(v); } }"
    );
}

#[test]
fn fix_all_shares_one_import_between_replacements() {
    let text = "class A { int f() { return 0; } int g() { return 1; } int h() { return 2; } }";
    let (db, file) = TestDb::single_java(text);
    let fixes = ["return 0;", "return 1;", "return 2;"]
        .iter()
        .map(|old| {
            let at = text.find(old).unwrap() as u32;
            CodeActionData::ReplaceText {
                start: at,
                end: at + 9,
                text: "return Objects.hash();".into(),
                import: Some("java.util.Objects".into()),
            }
        })
        .collect();
    let tx = compute_code_action(
        db.db(),
        file,
        &CodeActionData::FixAll { fixes },
        &FormatOptions::default(),
    )
    .unwrap();
    let fixed = vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits);
    assert_eq!(fixed.matches("Objects.hash()").count(), 3, "{fixed}");
    assert_eq!(
        fixed.matches("import java.util.Objects;").count(),
        1,
        "{fixed}"
    );
}
