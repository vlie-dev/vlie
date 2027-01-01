// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{BinaryOp, Binding, Body, Expr, Pat, Stmt};
use vlie_salsa::TestDb;

use vlie_name_resolution::{WrittenFacts, file_import_map};
use vlie_name_resolution::constant::OnDemandConstants;
use vlie_hir_queries::{ExprId, FunctionLoc, function_body};
use vlie_item_tree::TypeRef;
use vlie_type_model::constant::Constant;

#[test]
fn folds_ten_thousand_left_nested_string_operands() {
    let (mut db, sf) = TestDb::single_java("class C { String s = \"a\"; }");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let mut bwsm = (*function_body(db, func)).clone();
    let literal = bwsm.body.body_expr.unwrap();
    // Allocate directly in HIR to exercise evaluation independently of lowering.
    let mut root = literal;
    for _ in 1..10_000 {
        let rhs = bwsm.body.exprs.alloc(bwsm.body.exprs[literal].clone());
        root = bwsm.body.exprs.alloc(Expr::BinaryOp {
            lhs: root,
            rhs,
            op: BinaryOp::Add,
        });
    }
    let fim = file_import_map(db, sf);
    let mut evaluator =
        OnDemandConstants::with_facts(db, func, &bwsm, &fim, &WrittenFacts);
    assert_eq!(
        evaluator.eval(root),
        Some(Constant::String("a".repeat(10_000).into()))
    );
}

/// Adds a final local and returns a reference to it for synthetic HIR tests.
fn final_int_local<'db>(
    body: &mut Body<'db>,
    name: smol_str::SmolStr,
    initializer: ExprId<'db>,
) -> ExprId<'db> {
    let binding = body.bindings.alloc(Binding {
        name,
        is_mutable: false,
        annotations: Box::default(),
    });
    let pat = body.pats.alloc(Pat::Bind {
        binding,
        subpat: None,
    });
    let declaration = body.stmts.alloc(Stmt::Let {
        pat,
        type_ref: Some(TypeRef::Primitive(vlie_item_tree::PrimitiveType::Int)),
        initializer: Some(initializer),
        delegate: None,
        is_mutable: false,
    });
    body.local_declarations.insert(binding, declaration);
    body.exprs.alloc(Expr::LocalRef(binding))
}

#[test]
fn a_local_that_reads_itself_is_not_constant() {
    let (mut db, sf) = TestDb::single_java("class C { int seed = 1; }");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let mut bwsm = (*function_body(db, func)).clone();
    let initializer = bwsm.body.body_expr.unwrap();
    let one = bwsm.body.exprs.alloc(bwsm.body.exprs[initializer].clone());
    let local = final_int_local(&mut bwsm.body, "x".into(), initializer);
    // Model `final int x = x + 1` with a resolved local reference so the
    // evaluator necessarily reaches its own in-progress memo entry.
    bwsm.body.exprs[initializer] = Expr::BinaryOp {
        lhs: local,
        rhs: one,
        op: BinaryOp::Add,
    };

    let fim = file_import_map(db, sf);
    let mut evaluator =
        OnDemandConstants::with_facts(db, func, &bwsm, &fim, &WrittenFacts);
    assert_eq!(evaluator.eval(initializer), None);
    assert_eq!(evaluator.eval(local), None);
    assert_eq!(evaluator.eval(one), Some(Constant::Int(1)));
}

#[test]
fn folds_a_chain_of_ten_thousand_final_locals() {
    let (mut db, sf) = TestDb::single_java("class C { int seed = 1; }");
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let mut bwsm = (*function_body(db, func)).clone();
    let mut value = bwsm.body.body_expr.unwrap();
    for index in 0..10_000 {
        value = final_int_local(&mut bwsm.body, smol_str::format_smolstr!("x{index}"), value);
    }

    let fim = file_import_map(db, sf);
    let mut evaluator =
        OnDemandConstants::with_facts(db, func, &bwsm, &fim, &WrittenFacts);
    assert_eq!(evaluator.eval(value), Some(Constant::Int(1)));
}
