// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type inference of a Kotlin body that no file holds yet.

use std::cell::OnceCell;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_hir::flow::FlowSkeleton;
use vlie_hir::{DetachedBody, FunctionLoc, InferenceResult};
use vlie_salsa::Db;
use vlie_types::Type;

use super::InferenceContext;
use crate::infer::constraints::collect_type_variable_owners;
use crate::refinements::InferenceFlow;
use crate::{SubtypeChecker, walk};

/// Infer the types of `detached`, a Kotlin body lowered as one of the
/// declared function `func`, whose value parameters start with those that
/// the body binds. The ranges of its diagnostics are those of the tree the
/// body was lowered from.
///
/// The answer is `None` for a body that declares a class or a `var`. The
/// members of such a class are bodies of their own, and a `var` can change
/// in a lambda after a later statement: inference finds both through `func`,
/// which knows them only of the body its file holds.
pub fn detached_kotlin_inference<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    detached: &DetachedBody<'db>,
) -> Option<InferenceResult<'db>> {
    let body = &detached.body.body;
    if !body.anonymous_classes.is_empty()
        || !body.local_classes.is_empty()
        || body.bindings.iter().any(|(_, local)| local.is_mutable)
    {
        return None;
    }
    let file = db.lookup_file(func.file(db))?;
    let imports = vlie_resolve::file_import_map(db, file);
    let mut ctx = InferenceContext::new(db, func, Arc::clone(&detached.body), imports);
    ctx.sites = OnceCell::from(Arc::clone(&detached.sites));
    let skeleton = Arc::new(FlowSkeleton::of_body(&detached.body, true));
    ctx.refinements = InferenceFlow::with_skeleton(db, ctx.view, skeleton);
    walk::walk_body(&mut ctx);
    walk::check_dsl_scopes(&mut ctx);
    Some(ctx.fixup_with_lowering_facts().0)
}

/// Whether `sub` is a subtype of `sup` in code that has their type variables
/// in scope, where each stands for one unknown type.
pub fn is_subtype_in_scope<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sub: Type<'db>,
    sup: Type<'db>,
) -> bool {
    let mut owners = FxHashSet::default();
    for ty in [sub, sup] {
        collect_type_variable_owners(db, ty, &mut owners);
    }
    SubtypeChecker::with_distinct_rigid(db, view, owners).is_subtype(sub, sup)
}
