// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks whether the assignment plugin applies to the actual property receiver.

use vlie_inference_candidate_preparation::java_property_lookup::JavaPropertyOps as _;
use rustc_hash::FxHashSet;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::ExprId;
use vlie_type_model::{InferTy, TypeKind};

use vlie_inference_context::context::InferenceContext;

use crate::setter_access;
use vlie_inference_context::utils::binary_annotation_matches;
use vlie_inference_receiver_lookup::assignment_plugin_configuration::matches_source_annotation;
use vlie_inference_receiver_lookup::assignment_plugin_configuration::written;

/// Whether `target` names a `val` property or a `final` field.
pub fn is_val<'db>(ctx: &InferenceContext<'db>, target: ExprId<'db>) -> bool {
    if let Some(property) = ctx.java_properties.get(&target) {
        return property.is_writable(ctx, target) == Some(false);
    }
    // An initializer names a primary constructor's property as a local.
    if let Some(binding) = ctx.resolve_local(target) {
        let body = &ctx.bwsm.body;
        return !body.bindings[binding].is_mutable
            && (body.is_property(binding) || body.constructor_properties.contains(&binding));
    }
    setter_access::written_member(ctx, target).is_some_and(|(owner, member_index)| {
        ctx.type_decl(owner)
            .member(ctx.db, member_index)
            .is_some_and(|member| {
                !matches!(member.kind, MemberDeclKind::EnumConstant)
                    && setter_access::is_read_only(&member)
            })
    })
}

/// Whether the plugin turns the assignment to `target`, which is typed, into
/// a call.
pub fn takes<'db>(ctx: &mut InferenceContext<'db>, target: ExprId<'db>) -> bool {
    let Some(options) = vlie_salsa::kotlinc_options_of(ctx.db, ctx.func.file(ctx.db)) else {
        return false;
    };
    let annotations: Vec<&str> = options.assignment_annotations().collect();
    if annotations.is_empty() {
        return false;
    }
    let target = written(ctx, target);
    if !is_val(ctx, target) {
        return false;
    }
    let InferTy::Resolved(ty) = ctx.table.shallow_resolve(ctx.expr_ty(target)) else {
        return false;
    };
    let mut seen = FxHashSet::default();
    let mut pending: Vec<_> =
        vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, ty)
            .into_iter()
            .filter_map(|class| match class.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            })
            .collect();
    while let Some(class) = pending.pop() {
        if !seen.insert(class) {
            continue;
        }
        let decl = vlie_declaration_index::type_decl_in(ctx.db, ctx.view, class);
        let annotated = annotations.iter().any(|name| {
            decl.class_file_annotations(ctx.db)
                .iter()
                .any(|annotation| binary_annotation_matches(ctx, annotation, name))
                || decl
                    .annotations(ctx.db)
                    .iter()
                    .any(|annotation| matches_source_annotation(ctx, class, annotation, name))
        });
        if annotated {
            return true;
        }
        pending.extend(vlie_type_hierarchy::supertypes::direct_supertypes(
            ctx.db, ctx.view, class,
        ));
    }
    false
}
