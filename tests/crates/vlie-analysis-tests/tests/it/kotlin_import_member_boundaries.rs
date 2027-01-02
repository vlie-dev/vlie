// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_analysis_hir_kotlin::hir::unused_imports::{NamedImport, is_imported};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_test_mocks::TestDb;

#[test]
fn is_imported_requires_dot_separator_before_member_name() {
    let mut db = TestDb::new();
    db.add_kotlin("package a.x\nfun foo() = 1\n");
    let (file, _) = db.add_kotlin("package app\nimport a.xfoo\nfun use() = 1\n");
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let top = vlie_declaration_index::source_package_members(
        db.db(),
        file.file_id(db.db()),
        "a.x",
        "foo",
    );
    let first = top.first().expect("a.x.foo");
    let fake_import = NamedImport {
        path: SmolStr::new("a.xfoo"),
        key: SmolStr::new("xfoo"),
        range: TextRange::default(),
    };
    assert!(!is_imported(
        &cx,
        first.facade,
        first.item_index,
        &fake_import,
        &[]
    ));
}
