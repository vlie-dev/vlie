// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference under hypothetical signature changes.
//!
//! The body keeps its source and its parameters' positions. What changes is
//! the types that a method's own body and its callers read.

pub use vlie_inference_context::state::{ChangedMethod, ChangedSignatures, NewOverload};

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{ExprId, FunctionLoc, InferenceResult, MemberId, function_body};
use vlie_salsa::{Db, DeclOrigin};
use vlie_type_model::Type;

use crate::InferenceStage;
use vlie_inference_context::context::{InferenceContext, LexicalEnvironment};
use vlie_inference_context::refinements;

/// A call that a change rewrites, beside the methods it could mean instead.
#[derive(Clone, Debug)]
pub struct ChangedCall<'db> {
    /// The call as it is written.
    pub call: ExprId<'db>,
    /// The methods of the new name that may take it. Those that an import
    /// brings need not be among them.
    pub rivals: Vec<MemberId<'db>>,
    /// The arguments that it gets.
    pub arguments: Vec<ChangedArgument<'db>>,
}

/// An argument of a [`ChangedCall`].
#[derive(Copy, Clone, Debug)]
pub enum ChangedArgument<'db> {
    /// The one that the written call has at this position.
    Written(usize),
    /// A new one of this type.
    Added(Type<'db>),
}

/// A body inferred with changed signatures.
#[derive(Clone)]
pub struct BodyWithChanges<'db> {
    /// Its types, resolutions and diagnostics.
    pub result: Arc<InferenceResult<'db>>,
    /// The calls and method references that would no longer mean the method
    /// they mean, because a new overload takes them, makes them ambiguous or
    /// hides it.
    pub lost: Arc<[ExprId<'db>]>,
    /// The Kotlin calls that several methods take as far as inference knows,
    /// as with a reference to one of several methods for an argument.
    pub undecided: FxHashSet<ExprId<'db>>,
    /// The type that the body gives its Kotlin function or property, which
    /// writes none.
    pub declares: Option<Type<'db>>,
    environment: LexicalEnvironment<'db>,
}

/// The body of `func` with the types and resolutions that `changes` leaves,
/// where `known` keeps each body inferred with the same `changes`. The bodies
/// around a local or anonymous class's member are inferred so first, because
/// it captures their locals.
pub fn inference_with_changes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    changes: &Arc<ChangedSignatures<'db>>,
    known: &mut FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>,
) -> Option<BodyWithChanges<'db>> {
    let mut chain = vec![func];
    let mut inner = func;
    while let Some(site) = vlie_name_resolution::capture_site(db, inner) {
        inner = site.owner;
        chain.push(inner);
    }
    while let Some(body) = chain.pop() {
        if known.contains_key(&body) {
            continue;
        }
        db.unwind_if_revision_cancelled();
        let types = infer(db, body, changes, None, known)?;
        // A captured local keeps a narrowing only where every closure's write
        // does, which the types of a whole walk tell.
        let inferred = if types.result.has_capture_candidates() {
            infer(db, body, changes, Some(&types.result), known)?
        } else {
            types
        };
        known.insert(body, inferred);
    }
    known.get(&func).cloned()
}

/// Those of `calls`, calls in the body of `func` that `changes` rewrites, that
/// would mean another method than the changed one or be ambiguous. `known` is
/// that of [`inference_with_changes`].
pub fn moved_calls<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    changes: &Arc<ChangedSignatures<'db>>,
    calls: &[ChangedCall<'db>],
    known: &mut FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>,
) -> Option<Vec<ExprId<'db>>> {
    let result = inference_with_changes(db, func, changes, known)?.result;
    let captured = result.has_capture_candidates().then_some(&*result);
    let mut ctx = walked(db, func, changes, captured, known)?;
    Some(crate::moved_calls::moved_calls(&mut ctx, changes, calls))
}

fn infer<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    changes: &Arc<ChangedSignatures<'db>>,
    captured: Option<&InferenceResult<'db>>,
    known: &FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>,
) -> Option<BodyWithChanges<'db>> {
    let mut ctx = walked(db, func, changes, captured, known)?;
    crate::check_walked_body(&mut ctx);
    let lost = crate::new_overload::lost_calls(&ctx, changes);
    let undecided = std::mem::take(&mut ctx.undecided_calls);
    let declares = crate::entry::omitted_result_type(&ctx);
    let result = Arc::new(crate::fixup_result(ctx));
    let body = function_body(db, func);
    let mut captures = refinements::compute_captured_mutated_locals(db, func, &body);
    captures.load_snapshot(db, &result);
    Some(BodyWithChanges {
        result: Arc::clone(&result),
        lost: lost.into(),
        undecided,
        declares,
        environment: LexicalEnvironment {
            result,
            captures: Arc::new(captures),
        },
    })
}

/// The inference of a body whose statements are walked, and nothing else.
fn walked<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    changes: &Arc<ChangedSignatures<'db>>,
    captured: Option<&InferenceResult<'db>>,
    known: &FxHashMap<FunctionLoc<'db>, BodyWithChanges<'db>>,
) -> Option<InferenceContext<'db>> {
    let file = db.lookup_file(func.file(db))?;
    let body = function_body(db, func);
    let imports = vlie_name_resolution::file_import_map(db, file);
    let mut ctx = InferenceContext::new(db, func, body, imports);
    ctx.changed_signatures = Some(Arc::clone(changes));
    let mut inner = func;
    while let Some(site) = vlie_name_resolution::capture_site(db, inner) {
        if let Some(around) = known.get(&site.owner) {
            ctx.enclosing_overrides
                .insert(site.owner, around.environment.clone());
        }
        inner = site.owner;
    }
    if let Some(types) = captured {
        ctx.stage = InferenceStage::Complete;
        ctx.captured_mutable_locals.load_snapshot(db, types);
    }
    crate::entry::walk_body(&mut ctx);
    Some(ctx)
}

/// The body of `member`, a method or constructor that `view` lists: of a
/// class the workspace declares, a local or an anonymous one. `None` for a
/// member of a class file, and for one that is no function.
pub fn member_function<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<FunctionLoc<'db>> {
    if vlie_hir_queries::is_local_or_anonymous(db, member.owner) {
        return vlie_hir_queries::inner_member_function(db, member.owner, member.index);
    }
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(file)?;
    let declarations = vlie_declaration_index::declarations_in(db, view, file);
    let loc =
        vlie_declaration_index::locate_class_path(declarations, &member.owner.fqn(db).class_path)?;
    Some(
        vlie_inference_interface::body_inference_hooks::declared_member_function(
            db,
            view,
            file,
            &loc,
            member.index,
        ),
    )
}
