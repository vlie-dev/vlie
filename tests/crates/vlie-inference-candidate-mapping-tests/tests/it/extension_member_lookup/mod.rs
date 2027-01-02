// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_mapping::extension_member_lookup`.

mod lookup_and_properties;
mod member_extensions;

use std::collections::BTreeMap;

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, function_body};
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, LanguageVersions, SourceFile, TestDb};
use vlie_type_model::Type;

pub(super) fn set_kotlin_version(db: &mut TestDb, version: KotlinVersion) {
    let versions = TargetVersions {
        kotlin: version,
        ..TargetVersions::default()
    };
    let lv = LanguageVersions::new(db.db_mut(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);
}

pub(super) fn context_for_loc<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    func: FunctionLoc<'db>,
) -> InferenceContext<'db> {
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

pub(super) fn bind_first_lambda_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver_ty: Type<'db>,
) -> ExprId<'db> {
    let (lambda_id, body_id) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match *expr {
            Expr::Lambda { body, .. } => Some((id, body)),
            _ => None,
        })
        .expect("expected lambda expression in body");
    let scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(ctx.bwsm.scopes.scope_of(body_id))
        .next()
        .expect("expected lambda scope");
    ctx.lambda_receiver_scopes.insert(
        scope,
        LambdaReceiver {
            lambda: lambda_id,
            ty: receiver_ty,
        },
    );
    lambda_id
}
