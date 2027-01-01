// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Returns the ordered implicit receiver types available at an expression.

use vlie_hir_queries::FunctionLoc;
use vlie_salsa::Db;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

/// The implicit receivers of one body. Those the body as a whole has are read
/// once, so a check can ask for the receivers at each expression.
pub struct ImplicitReceivers<'db> {
    /// The receivers around the body's lambdas, innermost first: the enclosing
    /// extension declaration's receiver, enclosing classes that have an
    /// instance (`inner` classes, not plain nested classes) with their
    /// identity type arguments and companions, and receivers around local or
    /// anonymous classes.
    pub around: Vec<Type<'db>>,
}

impl<'db> ImplicitReceivers<'db> {
    /// The receivers of the body `func`.
    pub fn of_body(db: &'db dyn Db, func: FunctionLoc<'db>) -> Self {
        let mut around: Vec<Type<'db>> = Vec::new();
        if let Some(file) = db.lookup_file(func.file(db)) {
            let ctx = InferenceContext::new(
                db,
                func,
                vlie_hir_queries::function_body(db, func),
                vlie_name_resolution::file_import_map(db, file),
            );
            around
                .extend(vlie_inference_receiver_lookup::receiver_scope::extension_type(&ctx, None));
            around.extend(
                vlie_inference_receiver_lookup::receiver_scope::kotlin_enclosing_class_and_companion_receivers(
                    &ctx,
                ),
            );
            around.extend(
                vlie_inference_receiver_lookup::receiver_scope::receivers_around_class(&ctx)
                    .into_iter()
                    .map(|around| around.ty),
            );
            around.retain(|ty| !ty.has_error(db));
        }
        Self { around }
    }

    /// The receivers in scope at `scope`, innermost first: those of the
    /// lambdas around it, then those around the body. `scopes` and `inferred`
    /// are the scopes and the inference result of the same body.
    pub fn at(
        &self,
        db: &'db dyn Db,
        scopes: &vlie_hir_queries::BodyScopes<'db>,
        scope: vlie_hir_queries::ScopeIdx<'db>,
        inferred: &vlie_hir_queries::InferenceResult<'db>,
    ) -> Vec<Type<'db>> {
        scopes
            .lambda_scopes(scope)
            .filter_map(|lambda| inferred.lambda_receiver(lambda))
            .filter(|ty| !ty.has_error(db))
            .chain(self.around.iter().copied())
            .collect()
    }
}

/// The implicit receivers in scope at `scope` of `func`, innermost first, as
/// [`ImplicitReceivers::at`] gives them. `inferred` is the inference result
/// of `func` that the caller holds: a read of another inference query here
/// would infer the body a second time.
pub fn implicit_receivers_at<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    scope: vlie_hir_queries::ScopeIdx<'db>,
    inferred: &vlie_hir_queries::InferenceResult<'db>,
) -> Vec<Type<'db>> {
    let body = vlie_hir_queries::function_body(db, func);
    ImplicitReceivers::of_body(db, func).at(db, &body.scopes, scope, inferred)
}
