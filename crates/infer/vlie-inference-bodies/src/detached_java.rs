// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type inference of a Java argument that no file holds yet.

use std::cell::OnceCell;
use std::sync::Arc;

use vlie_hir_queries::flow::FlowSkeleton;
use vlie_hir_queries::{DetachedBody, FunctionLoc, InferenceResult};
use vlie_salsa::Db;
use vlie_type_model::Type;

use vlie_inference_context::InferenceContext;
use vlie_inference_refinements::InferenceFlow;

/// A Java argument typed for its parameter.
pub struct DetachedArgument<'db> {
    /// The types and resolutions of its expressions, with a diagnostic for
    /// each rule it breaks. The ranges are those of the tree it was lowered
    /// from.
    pub types: InferenceResult<'db>,
    /// The checked exceptions that evaluating it can throw (JLS 11.2.1), or
    /// `None` where some call in it doesn't say.
    pub thrown: Option<Vec<Type<'db>>>,
}

/// Infer the types of `detached`, a Java expression lowered in the scope of
/// `func`, as an argument for a parameter of the type `parameter` (JLS 5.3).
///
/// The answer is `None` for an expression that declares a class, whose
/// members are bodies that inference finds through `func`.
pub fn detached_java_argument<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    detached: &DetachedBody<'db>,
    parameter: Type<'db>,
) -> Option<DetachedArgument<'db>> {
    let body = &detached.body.body;
    if !body.anonymous_classes.is_empty() || !body.local_classes.is_empty() {
        return None;
    }
    let file = db.lookup_file(func.file(db))?;
    let imports = vlie_name_resolution::file_import_map(db, file);
    let mut ctx = InferenceContext::new(db, func, Arc::clone(&detached.body), imports);
    ctx.sites = OnceCell::from(Arc::clone(&detached.sites));
    let skeleton = Arc::new(FlowSkeleton::of_body(&detached.body, false));
    ctx.refinements = InferenceFlow::with_skeleton(db, ctx.view, skeleton);
    let thrown = crate::java_argument::walk_java_argument(&mut ctx, parameter);
    Some(DetachedArgument {
        types: crate::fixup_result(ctx),
        thrown,
    })
}
