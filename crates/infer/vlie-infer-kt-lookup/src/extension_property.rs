// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `extension_property` in `vlie-infer-kt-lookup`.

use crate::candidate::CandidateOps as _;
use vlie_def::{Item, MemberItem};
use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_salsa::DeclOrigin;
use vlie_types::Type;

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_ctx::state::Candidate;

/// A selected extension property and its type through both receivers.

/// A selected extension property and its type through both receivers.
pub struct Property<'db> {
    /// The selected declaration.
    pub name: ResolvedName<'db>,
    /// Its type with both receivers' type arguments substituted.
    pub ty: Type<'db>,
    /// The extension receiver used to solve the property's type parameters.
    pub receiver: Type<'db>,
    /// The implicit dispatch receiver, when the property has one.
    pub dispatch: Option<Type<'db>>,
}

impl<'db> Property<'db> {
    /// Check the selected dispatch receiver and publish constraints of the
    /// selected extension receiver.
    pub fn check_dispatch(&self, ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
        if let Some(dispatch) = self.dispatch {
            vlie_infer_solve::flow::check_unsafe_dispatch(ctx, expr, dispatch);
        }
        if vlie_infer_ctx::utils::type_contains_any_postponed(ctx, self.receiver)
            && let Some(candidate) = Candidate::extension_property(ctx, &self.name, self.dispatch)
            && let Some(&formal) = candidate.params.first()
        {
            let formal = if let Some(own) = &candidate.type_params {
                let Some(solved) =
                    crate::delegate::receiver_solution(ctx, &candidate, self.receiver)
                else {
                    return;
                };
                vlie_infer_ctx::utils::substitute_type_params(ctx, own.owner, formal, &solved)
            } else {
                formal
            };
            vlie_infer_java_func::call::record_postponed_from_expected(
                ctx,
                expr,
                self.receiver,
                formal,
                None,
            );
        }
    }
}

/// The source declaration of a property that is member `index` of `owner`,
/// or of its file when `owner` is the file's facade, with where it is.
pub fn source_property<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u32,
) -> Option<(
    vlie_salsa::SourceFile,
    vlie_def::ItemLoc,
    u32,
    &'a vlie_def::PropertyItem,
)> {
    let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        return None;
    };
    let file = ctx.db.lookup_file(file)?;
    let tree = ctx.declarations(file);
    if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        let Item::Property(property) = tree.items.get(index as usize)? else {
            return None;
        };
        return Some((file, vlie_def::ItemLoc::top_level(index), 0, property));
    }
    let loc = vlie_def::locate_class_path(tree, &owner.fqn(ctx.db).class_path)?;
    let MemberItem::Property(property) = vlie_def::class_member(tree, &loc, index)? else {
        return None;
    };
    Some((file, loc, index, property))
}
