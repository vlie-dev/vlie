// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the import fixes under a file's own import layout (`REQ-3313`).

use vlie_core::{AliasImports, StaticImports};
use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

use super::diagnostic_code_actions_public::{source_action_with, unresolved_in};
use vlie_core::Language;
use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::formatting::{FormatOptions, ImportLayout};

/// REQ-3313: the organize offer and its edit follow the file's own import
/// layout, so a block organized under it offers nothing, in Java and Kotlin.
#[test]
fn organize_imports_follows_the_files_import_layout() {
    let organize = |db: &TestDb, file, options: &FormatOptions| {
        source_action_with(db, file, &[], CodeActionKind::OrganizeImports, options)
    };
    let statics_first = FormatOptions::default().with_imports(ImportLayout::new(
        vlie_core::StaticImports::First,
        vlie_core::AliasImports::Sorted,
    ));
    let text =
        "package q;\nimport java.util.List;\n\nimport static a.A.a;\nclass A { List<String> l; }\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(text);
    db.seal_workspace();
    // The default layout is already satisfied; statics-first is not.
    assert_eq!(organize(&db, file, &FormatOptions::default()), None);
    let after = organize(&db, file, &statics_first).unwrap();
    assert_eq!(
        after,
        "package q;\nimport static a.A.a;\n\nimport java.util.List;\nclass A { List<String> l; }\n"
    );
    let mut db = TestDb::new();
    let (file, _) = db.add_java(&after);
    db.seal_workspace();
    assert_eq!(organize(&db, file, &statics_first), None);
    assert!(organize(&db, file, &FormatOptions::default()).is_some());

    let aliases_last = FormatOptions::default().with_imports(ImportLayout::new(
        vlie_core::StaticImports::Last,
        vlie_core::AliasImports::Last,
    ));
    let text = "package k\nimport a.A as Z\nimport b.B\nclass K\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    assert_eq!(organize(&db, file, &FormatOptions::default()), None);
    let after = organize(&db, file, &aliases_last).unwrap();
    assert_eq!(after, "package k\nimport b.B\n\nimport a.A as Z\nclass K\n");
}

/// REQ-3313: Fix all adds the import where the file's layout puts it, in
/// Java and Kotlin, and the block it leaves is organized.
#[test]
fn fix_all_places_its_import_by_the_files_layout() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Single {}");
    db.add_kotlin("package k\n\nclass Pick\n");
    let java = "import static c.C.c;\nclass A { Single s; }";
    let kotlin = "import c.C as Cc\n\nclass B(val p: Pick)";
    let java_file = db.add_java(java).0;
    let kotlin_file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    let statics_first = FormatOptions::default().with_imports(ImportLayout::new(
        StaticImports::First,
        AliasImports::Sorted,
    ));
    let aliases_last = FormatOptions::default()
        .with_imports(ImportLayout::new(StaticImports::Last, AliasImports::Last));
    for (file, text, kind, name, options, default, configured) in [
        (
            java_file,
            java,
            DiagnosticKind::UnresolvedTypeRef,
            "Single",
            &statics_first,
            "import b.Single;\n\nimport static c.C.c;\nclass A { Single s; }",
            "import static c.C.c;\n\nimport b.Single;\nclass A { Single s; }",
        ),
        (
            kotlin_file,
            kotlin,
            DiagnosticKind::KUnresolvedTypeRef,
            "Pick",
            &aliases_last,
            "import c.C as Cc\nimport k.Pick\n\nclass B(val p: Pick)",
            "import k.Pick\n\nimport c.C as Cc\n\nclass B(val p: Pick)",
        ),
    ] {
        let shown = [unresolved_in(kind, text, name)];
        let fix_all = |options: &FormatOptions| {
            let layout = || options.imports;
            let actions = code_actions(
                db.db(),
                file,
                None,
                &[],
                &shown,
                &|k| k == CodeActionKind::FixAll,
                &layout,
            );
            let tx = compute_code_action(db.db(), file, &actions[0].data, options).unwrap();
            vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits)
        };
        assert_eq!(fix_all(&FormatOptions::default()), default);
        assert_eq!(fix_all(options), configured);
    }
}

/// REQ-9931 and REQ-9932: script actions honor the configured Kotlin layout.
#[test]
fn kotlin_script_actions_follow_aliases_last_layout() {
    let mut db = TestDb::new();
    db.add_kotlin("package k\nclass Pick\n");
    let text = "#!/usr/bin/env kotlin\n@file:Suppress(\"unused\")\n\nimport a.A as Z\nimport b.B\nval s: Pick? = null\n";
    let (file, _) = db.add_file_lang(text, Language::KotlinScript);
    let ordered = "#!/usr/bin/env kotlin\n@file:Suppress(\"unused\")\n\nimport b.B\n\nimport a.A as Z\nval s: Pick? = null\n";
    let (ordered_file, _) = db.add_file_lang(ordered, Language::KotlinScript);
    db.seal_workspace();
    let options = FormatOptions::default()
        .with_imports(ImportLayout::new(StaticImports::Last, AliasImports::Last));
    assert_eq!(
        source_action_with(&db, file, &[], CodeActionKind::OrganizeImports, &options).as_deref(),
        Some(ordered)
    );
    assert_eq!(
        source_action_with(
            &db,
            ordered_file,
            &[],
            CodeActionKind::OrganizeImports,
            &options
        ),
        None
    );
    let shown = [unresolved_in(
        DiagnosticKind::KUnresolvedTypeRef,
        ordered,
        "Pick",
    )];
    assert_eq!(
        source_action_with(&db, ordered_file, &shown, CodeActionKind::FixAll, &options).as_deref(),
        Some(
            "#!/usr/bin/env kotlin\n@file:Suppress(\"unused\")\n\nimport b.B\nimport k.Pick\n\nimport a.A as Z\nval s: Pick? = null\n"
        )
    );
}
