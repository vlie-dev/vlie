// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{body_syntax, file_functions};
use vlie_item_tree::queries::item_tree;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

#[test]
fn body_syntax_on_annotated_abstract_method_returns_declaration_not_annotation() {
    let java = "\
abstract class C {
    @Deprecated
    abstract void foo();
}
";
    let (mut db, file) = TestDb::single_java(java);
    db.seal_workspace();
    let db = db.db();
    let tree = item_tree(db, file);
    let func = file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "foo")
        })
        .expect("abstract method foo");
    let green = body_syntax(db, func).expect("method syntax");
    let node = SyntaxNode::new_root(green);
    assert_eq!(node.kind(), SyntaxKind::METHOD_DECL);
    assert!(node.text().to_string().contains("foo()"));

    let kotlin = "\
abstract class C {
    @Deprecated(\"old\")
    abstract fun foo()
}
";
    let (mut kdb, kfile) = TestDb::single_kotlin(kotlin);
    kdb.seal_workspace();
    let kdb = kdb.db();
    let ktree = item_tree(kdb, kfile);
    let kfunc = file_functions(kdb, kfile)
        .into_iter()
        .find(|f| {
            f.function_item(kdb, ktree)
                .is_some_and(|item| item.name.as_str() == "foo")
        })
        .expect("abstract kotlin fun foo");
    let kgreen = body_syntax(kdb, kfunc).expect("kotlin method syntax");
    let knode = SyntaxNode::new_root(kgreen);
    assert_eq!(knode.kind(), SyntaxKind::KT_FUN_DECL);
    assert!(knode.text().to_string().contains("fun foo()"));
}

#[test]
fn shifted_body_syntax_retains_its_local_coordinates() {
    let (mut fixture, file) = TestDb::single_kotlin("fun first() = 1\nfun second() = 2");
    fixture.seal_workspace();
    let read = |fixture: &TestDb| {
        let db = fixture.db();
        let func = vlie_hir_queries::FunctionLoc::of_member(
            db,
            file.file_id(db),
            vlie_hir_queries::ItemLoc::top_level(1),
            0,
        );
        body_syntax(db, func).expect("body syntax")
    };
    let before = read(&fixture);
    fixture.set_file_text(file, "fun first() = 100000\nfun second() = 2");
    let after = read(&fixture);
    assert_eq!(before, after);
    let node = SyntaxNode::new_root(after);
    assert_eq!(node.text_range().start(), rowan::TextSize::default());
    assert!(node.text().to_string().contains("second"));
}
