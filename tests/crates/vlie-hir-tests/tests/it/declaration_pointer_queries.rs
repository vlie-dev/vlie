// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

    use vlie_item_tree::queries::item_tree;
    use vlie_salsa::TestDb;
    use vlie_syntax_kind::SyntaxKind;

    use vlie_hir_queries::bodies::{
        DECLARATION_PTRS_BUILDS, DECLARATION_PTRS_VISITS, declaration_node_in_file,
        declaration_ptrs, file_functions,
    };
    use vlie_hir_queries::function_body;

    #[test]
    fn declaration_ptrs_recomputes_on_edit() {
        let initial = "class C { void a() {} void b() {} }";
        let (mut db, file) = TestDb::single_java(initial);
        db.seal_workspace();

        DECLARATION_PTRS_BUILDS.with(|c| c.set(0));
        DECLARATION_PTRS_VISITS.with(|c| c.set(0));

        let (first_ptrs, b_id) = {
            let db = db.db();
            let funcs = file_functions(db, file);
            assert!(funcs.len() >= 2);
            for func in funcs {
                let _ = function_body(db, func);
            }
            let ptrs = declaration_ptrs(db, file);
            assert_eq!(DECLARATION_PTRS_BUILDS.with(std::cell::Cell::get), 1);
            assert_eq!(
                DECLARATION_PTRS_VISITS.with(std::cell::Cell::get),
                ptrs.len()
            );
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
            let tree = item_tree(db, file);
            let vlie_item_tree::Item::Class(cls) = &tree.items[0] else {
                panic!("expected class");
            };
            let vlie_item_tree::MemberItem::Method(b) = &cls.members[1] else {
                panic!("expected method b");
            };
            let node = declaration_node_in_file(db, file, &root, b.ast_id).expect("b node");
            assert_eq!(node.kind(), SyntaxKind::METHOD_DECL);
            assert!(node.text().to_string().contains("b()"));
            (ptrs, b.ast_id)
        };

        // Shifting the declaration updates `declaration_ptrs` and keeps lookup accurate.
        let edited = "    class C { void a() {} void b() {} }";
        db.set_file_text(file, edited);
        let db = db.db();
        for func in file_functions(db, file) {
            let _ = function_body(db, func);
        }
        let second_ptrs = declaration_ptrs(db, file);
        assert_ne!(first_ptrs, second_ptrs);
        assert_eq!(DECLARATION_PTRS_BUILDS.with(std::cell::Cell::get), 2);
        assert_eq!(
            DECLARATION_PTRS_VISITS.with(std::cell::Cell::get),
            2 * second_ptrs.len()
        );
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let node = declaration_node_in_file(db, file, &root, b_id).expect("shifted b node");
        assert_eq!(node.kind(), SyntaxKind::METHOD_DECL);
        assert!(node.text().to_string().contains("b()"));

        // Verify Kotlin `file_annotation_bodies` across all 5 positions
        // (`@file`, top-level fun, class, property, method) reuse a single
        // `declaration_ptrs` build and recompute cleanly on edit.
        let kt_initial = "\
@file:A(1)
annotation class A(val v: Int)
@A(2) fun top() {}
@A(3) class Holder {
    @A(4) val p: Int = 0
    @A(5) fun m() {}
}
";
        let (mut kdb, kfile) = TestDb::single_kotlin(kt_initial);
        kdb.seal_workspace();
        DECLARATION_PTRS_BUILDS.with(|c| c.set(0));
        DECLARATION_PTRS_VISITS.with(|c| c.set(0));
        let collect_vals = |db: &dyn vlie_salsa::Db| -> Vec<i64> {
            vlie_hir_queries::file_annotation_bodies(db, kfile)
                .into_iter()
                .map(|func| {
                    let body = &function_body(db, func).body;
                    let Some(vlie_hir_queries::Expr::Block { stmts, .. }) =
                        body.body_expr.map(|e| &body.exprs[e])
                    else {
                        panic!("annotation body must be a block");
                    };
                    let vlie_hir_queries::Stmt::Expr(expr) = body.stmts[stmts[0]] else {
                        panic!("annotation value must be an expr");
                    };
                    match body.exprs[expr] {
                        vlie_hir_queries::Expr::Literal(vlie_hir_queries::Literal {
                            kind: vlie_hir_queries::LiteralKind::Int(n),
                        }) => n,
                        _ => panic!("expected int literal"),
                    }
                })
                .collect()
        };
        {
            let db = kdb.db();
            assert_eq!(collect_vals(db), vec![1, 2, 3, 4, 5]);
            let ptrs = declaration_ptrs(db, kfile);
            assert_eq!(DECLARATION_PTRS_BUILDS.with(std::cell::Cell::get), 1);
            assert_eq!(
                DECLARATION_PTRS_VISITS.with(std::cell::Cell::get),
                ptrs.len()
            );
        }
        let kt_edited = format!("    {kt_initial}");
        kdb.set_file_text(kfile, &kt_edited);
        {
            let db = kdb.db();
            assert_eq!(collect_vals(db), vec![1, 2, 3, 4, 5]);
            let ptrs = declaration_ptrs(db, kfile);
            assert_eq!(DECLARATION_PTRS_BUILDS.with(std::cell::Cell::get), 2);
            assert_eq!(
                DECLARATION_PTRS_VISITS.with(std::cell::Cell::get),
                2 * ptrs.len()
            );
        }
    }
