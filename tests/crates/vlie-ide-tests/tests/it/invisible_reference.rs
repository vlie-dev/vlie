// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Hover and go to definition on a Kotlin reference that `K04002` flags: the
//! reference still resolves, so the editor can open the declaration.

use std::collections::BTreeMap;

use rowan::TextSize;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, ModuleAssignments, SourceFile, TestDb,
};

use {
    vlie_ide_symbol_queries::Destination,
    vlie_ide_navigation_targets::navigation_ext::definition,
    vlie_ide_declaration_rendering::hover,
};

fn at(text: &str, needle: &str) -> TextSize {
    TextSize::from(text.find(needle).expect("needle in text") as u32)
}

fn compilation(module: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: "main".into(),
    }
}

/// Asserts that `K04002` flags `name` at its use in `user`, and that hover and
/// go to definition there answer with the declaration in `declaring`.
fn assert_flagged_reference_resolves(
    db: &TestDb,
    user: (SourceFile, &str),
    declaring: (SourceFile, &str),
    name: &str,
    declaration: &str,
) {
    let (user_file, user_text) = user;
    let (declaring_file, declaring_text) = declaring;
    let use_offset = at(user_text, &format!(".{name}")) + TextSize::from(1);
    let flagged = vlie_analysis::all_diagnostics(db.db(), user_file)
        .iter()
        .any(|d| d.kind == DiagnosticKind::KInvisibleReference && d.range.contains(use_offset));
    assert!(flagged, "K04002 is expected at `{name}`");

    let targets = definition(db.db(), user_file, use_offset);
    let [Destination::Workspace(target)] = targets.as_slice() else {
        panic!("one workspace declaration is expected, got {targets:?}");
    };
    assert_eq!(target.file, declaring_file.file_id(db.db()));
    assert_eq!(&declaring_text[target.focus_range], name);

    let shown = hover(db.db(), user_file, use_offset).expect("hover answers on a flagged name");
    assert!(
        shown.markdown.contains(declaration),
        "hover shows the declaration: {}",
        shown.markdown
    );
}

#[test]
fn a_private_member_of_another_class_hovers_and_navigates() {
    let lib = "package p\nclass Vault {\n    private fun open(): Int = 1\n}\n";
    let user = "package p\nfun use(v: Vault) = v.open()\n";
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_file_at("src/p/Vault.kt", lib, Language::Kotlin);
    let (user_file, _) = db.add_file_at("src/p/Use.kt", user, Language::Kotlin);
    db.seal_workspace();
    assert_flagged_reference_resolves(
        &db,
        (user_file, user),
        (lib_file, lib),
        "open",
        "private fun open(): Int",
    );
}

#[test]
fn an_internal_member_of_another_module_hovers_and_navigates() {
    let lib = "package p\nclass Vault {\n    internal val code: Int = 0\n}\n";
    let user = "package p\nfun use(v: Vault) = v.code\n";
    let mut db = TestDb::new();
    let (lib_file, lib_id) = db.add_file_at("lib/p/Vault.kt", lib, Language::Kotlin);
    let (user_file, user_id) = db.add_file_at("app/p/Use.kt", user, Language::Kotlin);
    let by_file = BTreeMap::from([(lib_id, compilation("lib")), (user_id, compilation("app"))]);
    let compilations = BTreeMap::from([
        (compilation("lib"), Compilation::default()),
        (
            compilation("app"),
            Compilation {
                depends_on: vec![compilation("lib")],
                ..Compilation::default()
            },
        ),
    ]);
    let table = FileCompilations::new(db.db(), by_file, compilations);
    vlie_salsa::Db::set_file_compilations(db.db_mut(), table);
    let modules = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(lib_id, "lib".into()), (user_id, "app".into())]),
        BTreeMap::from([("app".into(), vec!["lib".into()])]),
    );
    db.db_mut().set_module_assignments(modules);
    db.seal_workspace();
    assert_flagged_reference_resolves(
        &db,
        (user_file, user),
        (lib_file, lib),
        "code",
        "internal val code: Int",
    );
}
