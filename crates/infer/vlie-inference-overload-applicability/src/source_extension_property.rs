// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source extension property.

use crate::candidate_constraints::CandidateOps as _;
use vlie_hir_queries::ExprId;
use vlie_item_tree::{Item, MemberItem};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::DeclOrigin;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::Candidate;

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
            vlie_inference_type_attribution::operand_attribution::check_unsafe_dispatch(
                ctx, expr, dispatch,
            );
        }
        if vlie_inference_context::utils::type_contains_any_postponed(ctx, self.receiver)
            && let Some(candidate) = Candidate::extension_property(ctx, &self.name, self.dispatch)
            && let Some(&formal) = candidate.params.first()
        {
            let formal = if let Some(own) = &candidate.type_params {
                let Some(solved) = crate::delegate_receiver_solving::receiver_solution(
                    ctx,
                    &candidate,
                    self.receiver,
                ) else {
                    return;
                };
                vlie_inference_context::utils::substitute_type_params(
                    ctx, own.owner, formal, &solved,
                )
            } else {
                formal
            };
            vlie_inference_receiver_constraints::receiver_call_constraints::record_postponed_from_expected(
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
    vlie_declaration_types::ItemLoc,
    u32,
    &'a vlie_item_tree::PropertyItem,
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
        return Some((
            file,
            vlie_declaration_types::ItemLoc::top_level(index),
            0,
            property,
        ));
    }
    let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(ctx.db).class_path)?;
    let MemberItem::Property(property) = vlie_declaration_index::class_member(tree, &loc, index)?
    else {
        return None;
    };
    Some((file, loc, index, property))
}
