// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_name_resolution::import_map::file_import_map;
use vlie_test_mocks::TestDb;
use vlie_type_model::Nullability;

use vlie_inference_constraints::{Bound, BoundSource, InferenceSession};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_inference_context::pcla::{bind_receiver, fix_implicit_receivers, substitutions};
use vlie_type_model::{InferVarFlavour, Type, TypeKind};

#[test]
fn pcla_preserves_kotlin_any_bounds_and_nullable_implicit_receiver() {
    let (mut db, sf) = TestDb::single_kotlin("fun test() { val x = 1 }");
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, sf)[0];
    let bwsm = vlie_hir_queries::function_body(db, func);
    let expr_id = bwsm
        .body
        .exprs
        .iter()
        .next()
        .map(|(id, _)| id)
        .expect("body has expression");
    let scope = bwsm.scopes.scope_of(expr_id);
    let fim = file_import_map(db, sf);
    let mut ctx = InferenceContext::new(db, func, bwsm, fim);

    let any = vlie_type_views::kotlin_view::builtin(db, ctx.view, "Any");
    let string_ty = vlie_type_views::kotlin_view::builtin(db, ctx.view, "String");
    let var_id = ctx.pcla.variable(expr_id, 0);

    // `record` must keep `kotlin.Any` bounds (whose synthetic `TypeId` has
    // `has_error == true`).
    assert!(
        ctx.pcla.record(
            db,
            var_id,
            Bound::lower(any, BoundSource::Receiver),
            expr_id,
        ),
        "Pcla::record must accept kotlin.Any"
    );

    // `substitutions` must preserve `kotlin.Any` solutions.
    let mut sess = InferenceSession::new(ctx.view);
    sess.nullable_occurrences = true;
    let local = sess.postponed_alias(var_id);
    sess.fix(db, &KotlinPolicy, local, any);
    assert_eq!(substitutions(&ctx, &sess, None), vec![(var_id, any)]);

    // `fix_implicit_receivers` must preserve `?` on a nullable variable
    // occurrence (`α?` fixed to `String` becomes `String?`).
    let nullable_var = Type::new(
        db,
        TypeKind::InferVar {
            id: var_id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::Nullable,
    );
    bind_receiver(
        &mut ctx,
        scope,
        LambdaReceiver {
            lambda: expr_id,
            ty: nullable_var,
        },
    );
    fix_implicit_receivers(&mut ctx, var_id, string_ty);
    assert_eq!(
        ctx.lambda_receiver_scopes.get(&scope).map(|r| r.ty),
        Some(string_ty.or_null(db))
    );
}
