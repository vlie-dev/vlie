// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `lambda_tail`, `collect_branch_leaves`, `branch_results`, and
//! `has_nested_branch_call`.

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::postponed_argument_facts::{
    branch_results, collect_branch_leaves, has_nested_branch_call, lambda_tail,
};
use vlie_type_model::Nullability;

use crate::common::{StubWalk, applied_ty, find_all_exprs_sorted, find_expr, resolve_class};

use super::{base_paf_db, class_ctx, find_local_by_name, kt_ty, make_nested_call};

fn branch_fixture() -> (vlie_salsa::TestDb, vlie_salsa::SourceFile) {
    let mut db = base_paf_db();
    let (sf, _) = db.add_kotlin(
        "package paf\n\
         class Host {\n\
             fun tails(a: Int) {\n\
                 val l0 = { a }\n\
                 val l1 = { val t = a; a }\n\
                 val l2 = { run { a } }\n\
                 val l3 = { val u = a }\n\
             }\n\
             fun ifElse(c: Boolean, a: Int, b: Int) {\n\
                 val r = if (c) a else b\n\
             }\n\
             fun ifNoElse(c: Boolean, a: Int) {\n\
                 if (c) a\n\
             }\n\
             fun whenArms(x: Int, a: Int, b: Int, c: Int) {\n\
                 val r = when (x) {\n\
                     1 -> a\n\
                     2 -> b\n\
                     else -> c\n\
                 }\n\
             }\n\
             fun emptyWhen(x: Int) {\n\
                 when (x) {}\n\
             }\n\
             fun tryCatch(a: Int, b: Int, c: Int, f: Int) {\n\
                 val r = try {\n\
                     a\n\
                 } catch (e1: Exception) {\n\
                     b\n\
                 } catch (e2: RuntimeException) {\n\
                     c\n\
                 } finally {\n\
                     f\n\
                 }\n\
             }\n\
             fun elvisSimple(a: Int?, b: Int) {\n\
                 val r = a ?: b\n\
             }\n\
             fun elvisNested(c: Boolean, a: Int?, b: Int?, d: Int?, e: Int) {\n\
                 val r1 = (if (c) a else b) ?: e\n\
                 val r2 = a ?: (b ?: e)\n\
                 val r3 = (a ?: d) ?: e\n\
                 val r4 = if (c) (a ?: b) else d\n\
             }\n\
             fun annotatedAndBlocks(x: Int, a: Int?, b: Int) {\n\
                 val r = when (x) {\n\
                     1 -> { a }\n\
                     else -> @Suppress(\"X\") (a ?: b)\n\
                 }\n\
             }\n\
             fun annotatedLeaf(a: Int) {\n\
                 val r = @Suppress(\"X\") a\n\
             }\n\
             fun plainExpr(a: Int) {\n\
                 val r = a\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

#[test]
fn lambda_tail_unwraps_blocks_and_stops_at_non_block_or_tail_less_block() {
    let (db, sf) = branch_fixture();
    let ctx = class_ctx(&db, sf, "paf", "Host", "tails");
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert!(lambdas.len() >= 4);

    // Lambda 0: `{ a }` -> tail unwraps directly to `LocalRef(a)`.
    let Expr::Lambda { body: body0, .. } = ctx.bwsm.body.exprs[lambdas[0]] else {
        panic!("expected lambda");
    };
    let tail0 = lambda_tail::<StubWalk>(&ctx, body0);
    assert!(ctx.resolve_local(tail0).is_some());
    // Calling lambda_tail on a non-block returns it unchanged.
    assert_eq!(lambda_tail::<StubWalk>(&ctx, tail0), tail0);

    // Lambda 1: `{ val t = a; a }` -> tail unwraps to final local ref `a`.
    let Expr::Lambda { body: body1, .. } = ctx.bwsm.body.exprs[lambdas[1]] else {
        panic!("expected lambda");
    };
    let tail1 = lambda_tail::<StubWalk>(&ctx, body1);
    assert!(ctx.resolve_local(tail1).is_some());

    // Lambda 4 (`{ val u = a }`) has `tail: None` -> returns the block itself.
    let Expr::Lambda { body: body4, .. } = ctx.bwsm.body.exprs[lambdas[4]] else {
        panic!("expected lambda");
    };
    let tail4 = lambda_tail::<StubWalk>(&ctx, body4);
    assert_eq!(tail4, body4);
    assert!(matches!(
        ctx.bwsm.body.exprs[tail4],
        Expr::Block { tail: None, .. }
    ));

    // Nested block `{ { { a } } }` from `annotatedAndBlocks` unwraps through block tail.
    let ctx_ab = class_ctx(&db, sf, "paf", "Host", "annotatedAndBlocks");
    let blk_with_tail = find_expr(&ctx_ab, |e| matches!(e, Expr::Block { tail: Some(_), .. }));
    let innermost = lambda_tail::<StubWalk>(&ctx_ab, blk_with_tail);
    assert!(!matches!(
        ctx_ab.bwsm.body.exprs[innermost],
        Expr::Block { tail: Some(_), .. }
    ));
}

#[test]
fn collect_branch_leaves_covers_if_when_try_elvis_annotated_and_rejects_non_branches() {
    let (db, sf) = branch_fixture();

    // `if (c) a else b` -> [(a, false), (b, false)].
    let ctx_if = class_ctx(&db, sf, "paf", "Host", "ifElse");
    let if_expr = find_expr(&ctx_if, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: Some(_),
                ..
            }
        )
    });
    let a_if = find_local_by_name(&ctx_if, "a");
    let b_if = find_local_by_name(&ctx_if, "b");
    assert_eq!(
        collect_branch_leaves(&ctx_if, if_expr),
        Some(vec![(a_if, false), (b_if, false)])
    );

    // One-armed `if (c) a` without else -> None.
    let ctx_no_else = class_ctx(&db, sf, "paf", "Host", "ifNoElse");
    let if_no_else = find_expr(&ctx_no_else, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: None,
                ..
            }
        )
    });
    assert_eq!(collect_branch_leaves(&ctx_no_else, if_no_else), None);

    // `when (x) { 1 -> a; 2 -> b; else -> c }` -> [(a, false), (b, false), (c, false)] in source order.
    let ctx_when = class_ctx(&db, sf, "paf", "Host", "whenArms");
    let when_expr = find_expr(&ctx_when, |e| matches!(e, Expr::Match { .. }));
    let a_w = find_local_by_name(&ctx_when, "a");
    let b_w = find_local_by_name(&ctx_when, "b");
    let c_w = find_local_by_name(&ctx_when, "c");
    assert_eq!(
        collect_branch_leaves(&ctx_when, when_expr),
        Some(vec![(a_w, false), (b_w, false), (c_w, false)])
    );

    // Empty `when (x) {}` has 0 arms -> leaves empty -> None.
    let ctx_empty_w = class_ctx(&db, sf, "paf", "Host", "emptyWhen");
    let empty_when = find_expr(&ctx_empty_w, |e| matches!(e, Expr::Match { .. }));
    assert_eq!(collect_branch_leaves(&ctx_empty_w, empty_when), None);

    // `try { a } catch { b } catch { c } finally { f }` -> [(a, false), (b, false), (c, false)] (finally excluded).
    let ctx_try = class_ctx(&db, sf, "paf", "Host", "tryCatch");
    let try_expr = find_expr(&ctx_try, |e| matches!(e, Expr::Try { .. }));
    let a_t = find_local_by_name(&ctx_try, "a");
    let b_t = find_local_by_name(&ctx_try, "b");
    let c_t = find_local_by_name(&ctx_try, "c");
    assert_eq!(
        collect_branch_leaves(&ctx_try, try_expr),
        Some(vec![(a_t, false), (b_t, false), (c_t, false)])
    );

    // `a ?: b` -> [(a, true), (b, false)].
    let ctx_elvis = class_ctx(&db, sf, "paf", "Host", "elvisSimple");
    let elvis_expr = find_expr(&ctx_elvis, |e| matches!(e, Expr::Elvis { .. }));
    let a_e = find_local_by_name(&ctx_elvis, "a");
    let b_e = find_local_by_name(&ctx_elvis, "b");
    assert_eq!(
        collect_branch_leaves(&ctx_elvis, elvis_expr),
        Some(vec![(a_e, true), (b_e, false)])
    );

    // `@Suppress("X") a` -> [(a, false)].
    let ctx_ann = class_ctx(&db, sf, "paf", "Host", "annotatedLeaf");
    let ann_expr = find_expr(&ctx_ann, |e| matches!(e, Expr::Annotated { .. }));
    let a_ann = find_local_by_name(&ctx_ann, "a");
    assert_eq!(
        collect_branch_leaves(&ctx_ann, ann_expr),
        Some(vec![(a_ann, false)])
    );

    // Plain LocalRef is not a branching expression -> None.
    let ctx_plain = class_ctx(&db, sf, "paf", "Host", "plainExpr");
    let a_plain = find_local_by_name(&ctx_plain, "a");
    assert_eq!(collect_branch_leaves(&ctx_plain, a_plain), None);
}

#[test]
fn collect_branch_leaves_propagates_elvis_nullability_through_nested_branches() {
    let (db, sf) = branch_fixture();
    let ctx = class_ctx(&db, sf, "paf", "Host", "elvisNested");
    let root_blk = ctx.bwsm.body.body_expr.expect("body expr");
    let Expr::Block { stmts, .. } = &ctx.bwsm.body.exprs[root_blk] else {
        panic!("expected root block");
    };
    let inits: Vec<_> = stmts
        .iter()
        .filter_map(|&stmt_id| match &ctx.bwsm.body.stmts[stmt_id] {
            vlie_hir_queries::Stmt::Let {
                initializer: Some(init),
                ..
            } => Some(*init),
            _ => None,
        })
        .collect();
    assert_eq!(inits.len(), 4);

    let leaf_names = |expr| {
        collect_branch_leaves(&ctx, expr)
            .expect("branch leaves")
            .into_iter()
            .map(|(id, nullable)| {
                let b = ctx.resolve_local(id).expect("expected local leaf");
                (ctx.bwsm.body.bindings[b].name.as_str(), nullable)
            })
            .collect::<Vec<_>>()
    };

    // r1 = (if (c) a else b) ?: e -> a and b inherit nullable=true, e has nullable=false.
    assert_eq!(
        leaf_names(inits[0]),
        vec![("a", true), ("b", true), ("e", false)]
    );
    // r2 = a ?: (b ?: e) -> a true, b true, e false.
    assert_eq!(
        leaf_names(inits[1]),
        vec![("a", true), ("b", true), ("e", false)]
    );
    // r3 = (a ?: d) ?: e -> outer Elvis marks (a ?: d) nullable=true so both a and d are true!
    assert_eq!(
        leaf_names(inits[2]),
        vec![("a", true), ("d", true), ("e", false)]
    );
    // r4 = if (c) (a ?: b) else d -> only a is true; b and d are false.
    assert_eq!(
        leaf_names(inits[3]),
        vec![("a", true), ("b", false), ("d", false)]
    );

    // `when` with block arm and annotated Elvis arm.
    let ctx_ab = class_ctx(&db, sf, "paf", "Host", "annotatedAndBlocks");
    let when_ab = find_expr(&ctx_ab, |e| matches!(e, Expr::Match { .. }));
    let leaves_ab: Vec<_> = collect_branch_leaves(&ctx_ab, when_ab)
        .expect("when leaves")
        .into_iter()
        .map(|(id, nullable)| {
            let b = ctx_ab.resolve_local(id).expect("expected local leaf");
            (ctx_ab.bwsm.body.bindings[b].name.as_str(), nullable)
        })
        .collect();
    assert_eq!(leaves_ab, vec![("a", false), ("a", true), ("b", false)]);
}

#[test]
fn collect_branch_leaves_and_branch_results_return_none_for_java() {
    let mut db = base_paf_db();
    let (sf, _) = db.add_java(
        "package jpaf;\n\
         class JHost {\n\
             int test(boolean c, int a, int b) {\n\
                 return c ? a : b;\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let mut ctx = class_ctx(&db, sf, "jpaf", "JHost", "test");
    let ternary = find_expr(&ctx, |e| matches!(e, Expr::If { .. }));
    let a = find_local_by_name(&ctx, "a");
    let owner = resolve_class(db.db(), "jpaf", "JHost");
    let ret = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );
    ctx.nested_calls.insert(a, make_nested_call(a, owner, ret));

    assert_eq!(collect_branch_leaves(&ctx, ternary), None);
    assert_eq!(branch_results::<StubWalk>(&ctx, ternary), None);
    assert!(!has_nested_branch_call::<StubWalk>(&ctx, ternary));
}

#[test]
fn branch_results_and_has_nested_branch_call_respect_nested_call_presence() {
    let (db, sf) = branch_fixture();
    let mut ctx = class_ctx(&db, sf, "paf", "Host", "elvisSimple");
    let elvis = find_expr(&ctx, |e| matches!(e, Expr::Elvis { .. }));
    let a = find_local_by_name(&ctx, "a");
    let b = find_local_by_name(&ctx, "b");
    let owner = resolve_class(db.db(), "paf", "Host");
    let int_ty = kt_ty(&db, "Int", Nullability::NotNull);

    // 1. Empty nested_calls -> None / false.
    assert_eq!(branch_results::<StubWalk>(&ctx, elvis), None);
    assert!(!has_nested_branch_call::<StubWalk>(&ctx, elvis));

    // 2. Unrelated expression in nested_calls -> leaves do not contain any nested call -> None / false.
    let root_blk = ctx.bwsm.body.body_expr.expect("body expr");
    ctx.nested_calls
        .insert(root_blk, make_nested_call(root_blk, owner, int_ty));
    assert_eq!(branch_results::<StubWalk>(&ctx, elvis), None);
    assert!(!has_nested_branch_call::<StubWalk>(&ctx, elvis));

    // 3. Leaf `a` in nested_calls -> returns ALL leaves `[(a, true), (b, false)]` and true.
    ctx.nested_calls
        .insert(a, make_nested_call(a, owner, int_ty));
    assert_eq!(
        branch_results::<StubWalk>(&ctx, elvis),
        Some(vec![(a, true), (b, false)])
    );
    assert!(has_nested_branch_call::<StubWalk>(&ctx, elvis));

    // 4. Non-branching leaf `a` itself returns None from `branch_results` (both because it's in
    // nested_calls and not a branch).
    assert_eq!(branch_results::<StubWalk>(&ctx, a), None);
    assert!(!has_nested_branch_call::<StubWalk>(&ctx, a));

    // 5. Outer branching expression `elvis` ALSO in nested_calls -> short-circuits to None / false!
    ctx.nested_calls
        .insert(elvis, make_nested_call(elvis, owner, int_ty));
    assert_eq!(branch_results::<StubWalk>(&ctx, elvis), None);
    assert!(!has_nested_branch_call::<StubWalk>(&ctx, elvis));
}
