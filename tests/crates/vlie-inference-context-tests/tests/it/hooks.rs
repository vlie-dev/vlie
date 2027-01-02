// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The link-time providers of the crates above the context, answered by the
//! test that runs. Each has the answer of a binary without a provider until
//! [`infer_bodies_with`] scripts the body inference of the calling test.

use std::cell::Cell;
use std::sync::Arc;

use rowan::TextSize;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, InferenceResult, PropertyReceiver};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::walk_query_hooks::ResolveHooksProvider;
use vlie_inference_flow_facts::{NarrowTarget, resolve_local};
use vlie_inference_interface::body_inference_hooks::BodyInferenceProvider;
use vlie_item_tree::TypeRef;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_type_model::Type;

/// The inference of a body, for its first stage and for the completed one.
pub type BodyInference = for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> InferenceResult<'db>;

/// The omitted return type of a body.
pub type ReturnType = for<'db> fn(&'db dyn Db, FunctionLoc<'db>) -> Option<Type<'db>>;

/// A type of a file's declaration as a reader sees it.
pub type Viewed = for<'db> fn(&'db dyn Db, SourceFile, Type<'db>) -> Type<'db>;

/// The type that a written one names in a body, at an offset of the file.
pub type ReadTypeRef = for<'db> fn(&InferenceContext<'db>, &TypeRef, Option<TextSize>) -> Type<'db>;

/// Whether a member, by its owner and index, is hidden at a receiver of a class.
pub type HiddenMember = for<'db> fn(&InferenceContext<'db>, TypeId<'db>, TypeId<'db>, u32) -> bool;

thread_local! {
    static READ_TYPE_REF: Cell<ReadTypeRef> = const { Cell::new(no_type) };
    static HIDDEN_MEMBER: Cell<HiddenMember> = const { Cell::new(|_, _, _, _| false) };
    static INFERENCE: Cell<BodyInference> = const { Cell::new(nothing_inferred) };
    static COMPLETED: Cell<BodyInference> = const { Cell::new(nothing_inferred) };
    static RETURN_TYPE: Cell<ReturnType> = const { Cell::new(no_return_type) };
    static VIEWED: Cell<Viewed> = const { Cell::new(as_declared) };
}

fn nothing_inferred<'db>(_db: &'db dyn Db, _body: FunctionLoc<'db>) -> InferenceResult<'db> {
    InferenceResult::empty()
}

/// Answer every read of another body's inference in this test with `inference`.
pub fn infer_bodies_with(inference: BodyInference) {
    infer_stages_with(inference, inference);
}

/// Answer a read of the first stage of another body's inference with `first`,
/// and one of its completed inference with `completed`.
pub fn infer_stages_with(first: BodyInference, completed: BodyInference) {
    INFERENCE.set(first);
    COMPLETED.set(completed);
}

fn inferred<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    Arc::new(INFERENCE.get()(db, body))
}

fn completed<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    Arc::new(COMPLETED.get()(db, body))
}

fn no_return_type<'db>(_db: &'db dyn Db, _body: FunctionLoc<'db>) -> Option<Type<'db>> {
    None
}

fn as_declared<'db>(_db: &'db dyn Db, _file: SourceFile, ty: Type<'db>) -> Type<'db> {
    ty
}

/// Answer every read of an omitted return type in this test with `inferred`,
/// which a reader sees as `viewed` gives it.
pub fn return_types_with(inferred: ReturnType, viewed: Viewed) {
    RETURN_TYPE.set(inferred);
    VIEWED.set(viewed);
}

fn no_type<'db>(
    ctx: &InferenceContext<'db>,
    _written: &TypeRef,
    _at: Option<TextSize>,
) -> Type<'db> {
    Type::new_error(ctx.db)
}

/// Answer every read of a written type in this test with `read`, and every
/// question for a hidden member with `hidden`.
pub fn resolve_with(read: ReadTypeRef, hidden: HiddenMember) {
    READ_TYPE_REF.set(read);
    HIDDEN_MEMBER.set(hidden);
}

inventory::submit! {
    BodyInferenceProvider {
        anonymous_supertype: |_, _, _| None,
        omitted_member_type: |_, _, _, _, _| None,
        inferred_member_return_type: |_, _, _, _, _| None,
        fn_inferred_return_type: |db, body| RETURN_TYPE.get()(db, body),
        property_type_from_body: |_, _| None,
        declared_member_function: |db, view, file, loc, member_index| {
            let (loc, index) =
                vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
            FunctionLoc::of_member(db, file.file_id(db), loc, index)
        },
        as_viewed: |db, _, file, ty| VIEWED.get()(db, file, ty),
        inference_cyclic: inferred,
        first_stage_inference: inferred,
        completed_lexical_ancestor: completed,
        implicit_return_is_acyclic: |_, _| false,
    }
}

inventory::submit! {
    ResolveHooksProvider {
        resolve_type_ref_in_body_scope: |ctx, written, at| READ_TYPE_REF.get()(ctx, written, at),
        kotlin_member_hidden: |ctx, site, owner, index| {
            HIDDEN_MEMBER.get()(ctx, site, owner, index)
        },
        resolve_narrow_target: written_place,
    }
}

/// The place `expr` names: a local of the body, a local of a body around it,
/// or a property of `this`, which stands for the body's extension receiver.
fn written_place<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    if let Some(binding) = resolve_local(expr, body, &ctx.bwsm.scopes) {
        return Some(NarrowTarget::Local(binding));
    }
    match &body.exprs[expr] {
        Expr::Path(path) => {
            let [name] = &path.segments[..] else {
                return None;
            };
            let local = vlie_name_resolution::captured_local(ctx.db, ctx.func, name)?;
            Some(NarrowTarget::Captured {
                owner: local.owner,
                binding: local.binding,
            })
        }
        Expr::FieldAccess { receiver, name }
            if matches!(body.exprs[*receiver], Expr::This { .. }) =>
        {
            Some(NarrowTarget::Property {
                receiver: PropertyReceiver::Extension(ctx.func),
                name: name.clone(),
            })
        }
        _ => None,
    }
}
