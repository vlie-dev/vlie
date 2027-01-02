// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Body facade contracts for name completion and call attribution.

use vlie_hir_queries::{Expr, FunctionLoc};
use vlie_inference_context::context::InferenceContext;
use vlie_name_resolution::file_import_map;
use vlie_test_mocks::TestDb;

fn call_and_placeholder<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    method_name: &str,
) -> (vlie_hir_queries::ExprId<'db>, rowan::TextRange) {
    let bwsm = vlie_hir_queries::function_body(db, func);
    let base = vlie_hir_queries::body_base_offset(db, func);
    for (id, expr) in bwsm.body.exprs.iter() {
        if let Expr::Call {
            method_name: name,
            args,
            ..
        } = expr
            && name.as_str() == method_name
        {
            let placeholder = *args.last().expect("placeholder argument");
            let range = bwsm.source_map.expr_range_at(placeholder, base);
            return (id, range);
        }
    }
    panic!("no call to '{method_name}' found in test function");
}

fn member_slot<'db>(
    db: &'db dyn vlie_salsa::Db,
    file_id: vlie_core::FileId,
    class_name: &str,
    method_name: &str,
) -> (vlie_salsa::TypeId<'db>, u32) {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
    let tid = vlie_declaration_index::resolve_type_id_in_view(db, view, "", class_name)
        .expect("test class resolved");
    let decl = vlie_declaration_index::type_decl_in(db, view, tid);
    let member_index = decl
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == method_name)
        .expect("test method resolved")
        .member_index;
    (tid, member_index)
}

#[test]
fn kotlin_nameable_parameters_source_vararg_named_and_positional() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Api {
                 fun takes(vararg xs: Int, tail: String = \"\") {}
             }
             fun positional(api: Api, cur: Int) {
                 api.takes(1, 2, cur)
             }
             fun namedVararg(api: Api, arr: IntArray, cur: Int) {
                 api.takes(xs = arr, cur)
             }
             fun wrongPositional(api: Api, cur: Int) {
                 api.takes(\"bad\", cur)
             }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let candidate = member_slot(db_ref, file_id, "Api", "takes");

    let pos_fn = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let (pos_call, pos_typed) = call_and_placeholder(db_ref, pos_fn, "takes");
    assert_eq!(
        vlie_inference_bodies::kotlin_nameable_parameters(
            db_ref,
            pos_fn,
            pos_call,
            &[candidate],
            pos_typed
        ),
        Some(vec![vec![1]]),
        "positional vararg elements should leave `tail` nameable"
    );

    let named_fn = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let (named_call, named_typed) = call_and_placeholder(db_ref, named_fn, "takes");
    assert_eq!(
        vlie_inference_bodies::kotlin_nameable_parameters(
            db_ref,
            named_fn,
            named_call,
            &[candidate],
            named_typed
        ),
        Some(vec![vec![1]]),
        "named vararg taking IntArray should fit and leave `tail` nameable"
    );

    let bad_fn = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let (bad_call, bad_typed) = call_and_placeholder(db_ref, bad_fn, "takes");
    assert_eq!(
        vlie_inference_bodies::kotlin_nameable_parameters(
            db_ref,
            bad_fn,
            bad_call,
            &[candidate],
            bad_typed
        ),
        Some(vec![vec![]]),
        "wrongly typed positional vararg argument should reject candidate"
    );
}

#[test]
fn kotlin_nameable_parameters_mixed_named_and_positional() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Api {
                 fun mixed(a: Int, b: String, c: Boolean = false) {}
             }
             fun afterPositional(api: Api, cur: Int) {
                 api.mixed(1, cur)
             }
             fun afterPositionalAndNamed(api: Api, cur: Int) {
                 api.mixed(1, c = true, cur)
             }
             fun afterNamed(api: Api, cur: Int) {
                 api.mixed(b = \"hi\", cur)
             }
             fun wrongType(api: Api, cur: Int) {
                 api.mixed(\"bad\", cur)
             }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let candidate = member_slot(db_ref, file_id, "Api", "mixed");

    let f1 = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let (c1, t1) = call_and_placeholder(db_ref, f1, "mixed");
    assert_eq!(
        vlie_inference_bodies::kotlin_nameable_parameters(db_ref, f1, c1, &[candidate], t1),
        Some(vec![vec![1, 2]])
    );

    let f2 = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let (c2, t2) = call_and_placeholder(db_ref, f2, "mixed");
    assert_eq!(
        vlie_inference_bodies::kotlin_nameable_parameters(db_ref, f2, c2, &[candidate], t2),
        Some(vec![vec![1]])
    );

    let f3 = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let (c3, t3) = call_and_placeholder(db_ref, f3, "mixed");
    assert_eq!(
        vlie_inference_bodies::kotlin_nameable_parameters(db_ref, f3, c3, &[candidate], t3),
        Some(vec![vec![0, 2]])
    );

    let f4 = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(4),
        0,
    );
    let (c4, t4) = call_and_placeholder(db_ref, f4, "mixed");
    assert_eq!(
        vlie_inference_bodies::kotlin_nameable_parameters(db_ref, f4, c4, &[candidate], t4),
        Some(vec![vec![]])
    );
}

#[test]
fn bounded_late_t_charges_enclosing_call() {
    let (mut db, sf) = TestDb::single_java(
        "class List<E> {}
         interface Fn<A, B> { B apply(A a); }
         class C {
           static <V extends List<String>> V bounded(V v) { return v; }
           static <A, T> T lateT(Fn<A, T> f) { return null; }
           void run(List raw) {
             bounded(lateT(x -> raw));
           }
         }",
    );
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(2),
        2,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let fim = file_import_map(db.db(), sf);
    let mut ctx = InferenceContext::new(db.db(), func, bwsm, fim);
    vlie_inference_bodies::entry::walk_body(&mut ctx);
    let summary: Vec<String> = ctx
        .in_progress
        .invocations
        .iter()
        .map(|(&id, inv)| {
            let name = match &ctx.bwsm.body.exprs[id] {
                vlie_hir_queries::Expr::Call { method_name, .. } => method_name.as_str(),
                _ => "?",
            };
            let ty = ctx.in_progress.expr_tys.get(id).map(|t| format!("{t:?}"));
            format!(
                "{name}: unchecked={} (bound={}, args={}, red={}, prop={}) ty={ty:?}",
                inv.is_unchecked(),
                inv.unchecked_bound,
                inv.unchecked_args.len(),
                ctx.unchecked_reduction_invocations.contains(&id),
                ctx.propagated_invocations.contains(&id),
            )
        })
        .collect();
    assert!(
        summary
            .iter()
            .any(|s| s.starts_with("bounded: unchecked=true")),
        "expected bounded to be unchecked, got: {summary:?}, diags={:?}",
        ctx.in_progress.diagnostics
    );
    assert!(
        summary
            .iter()
            .any(|s| s.starts_with("lateT: unchecked=false")),
        "expected lateT to stay clean, got: {summary:?}"
    );
}
