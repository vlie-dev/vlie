// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attribute Java and Kotlin patterns against the scrutinee type.

use vlie_hir_queries::{Expr, Pat, PatId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::utils::is_java;
use vlie_inference_operand_attribution::numeric_and_condition_attribution::check_case_constant;
use vlie_inference_receiver_lookup::operand_types::{
    check_primitive_inconvertible, record_pattern_infers,
};
use vlie_inference_type_attribution::operand_attribution::check_record_pattern;
use vlie_type_model::{InferTy, TypeKind};

/// Attribute a pattern using the inferred type of its scrutinee.
pub fn infer_pat<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    pat_id: PatId<'db>,
    ty: InferTy<'db>,
) {
    let mut work = vec![(pat_id, ty)];
    while let Some((pat_id, ty)) = work.pop() {
        let pat = ctx.bwsm.body.pats[pat_id].clone();
        match pat {
            Pat::Missing | Pat::Wild => {}
            Pat::Bind { binding, subpat } => {
                ctx.binding_types.insert(binding, ty.clone());
                if let Some(s) = subpat {
                    work.push((s, ty));
                }
            }
            Pat::Literal(e) => {
                if let Some(shorthand) =
                    crate::path_and_field_attribution::resolve_when_shorthand::<Walk>(ctx, e, &ty)
                {
                    ctx.in_progress.record_expr(e, shorthand);
                    continue;
                }
                // A Java classic `switch` case label (`case SINGLE:`) lowers to a
                // bare `Pat::Literal` wrapping a `Path` expression — JLS §14.11.1
                // resolves that name against the switch's own scrutinee enum
                // type, not the ordinary scope chain, so evaluating it through
                // the normal `infer_expr` bare-name resolution (which knows
                // nothing about this context) reported every cross-file enum
                // constant as unresolved (`file_declares_enum_constant_named`
                // only ever sees enum declarations in the *current* file).
                // Resolving it directly against the scrutinee's real type first
                // sidesteps that gap entirely instead of widening the file-scoped
                // fallback's search radius.
                if is_java(ctx)
                    && let Expr::Path(path) = &ctx.bwsm.body.exprs[e]
                    && let [name] = path.segments.as_ref()
                    && let InferTy::Resolved(scrutinee_ty) = &ty
                    && let TypeKind::Applied { base: tid, .. } = scrutinee_ty.kind(ctx.db)
                    && vlie_inference_type_lookup::body_scope_type_lookup::type_declares_enum_constant(
                        ctx,
                        *tid,
                        name.as_str(),
                    )
                {
                    ctx.in_progress.record_expr(e, ty);
                    continue;
                }
                Walk::infer_expr(ctx, e);
                if is_java(ctx) {
                    check_case_constant(ctx, e, &ty);
                    vlie_inference_operand_attribution::switch_check_case_label::check_case_label(
                        ctx, e, &ty,
                    );
                }
            }
            Pat::TypeTest {
                type_ref, binding, ..
            } => {
                // JLS 14.30.1: a `var` component pattern takes the type of the
                // record component it matches, which the enclosing record
                // pattern passes as `ty`.
                let narrow_ty = if type_ref.is_var() {
                    ty.clone()
                } else {
                    let at = ctx.pat_position(pat_id);
                    let resolved = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_tested_type(
                        ctx, &type_ref, at, &ty, None,
                    );
                    ctx.in_progress.type_ref_resolutions.insert(
                        vlie_hir_queries::TypeRefSource::Pattern { pat: pat_id },
                        resolved,
                    );
                    if is_java(ctx)
                        && vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db))
                            .java_preview
                    {
                        check_primitive_inconvertible(ctx, ctx.pat_range(pat_id), &ty, resolved);
                    }
                    InferTy::Resolved(resolved)
                };
                if let Some(b) = binding {
                    ctx.binding_types.insert(b, narrow_ty);
                }
            }
            Pat::Destructure { type_ref, fields } => {
                let fields: Vec<_> = fields.to_vec();
                let resolved_record = type_ref.as_ref().map(|t| {
                    let record = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                        ctx,
                        t,
                        ctx.pat_position(pat_id),
                    );
                    if is_java(ctx) {
                        ctx.in_progress
                            .type_ref_resolutions
                            .insert(vlie_hir_queries::TypeRefSource::Pattern { pat: pat_id }, record);
                    }
                    record
                });
                let components = resolved_record.and_then(|record| {
                    if is_java(ctx) {
                        // Invalid generic pattern instantiations must still be
                        // diagnosed by check_record_pattern, with no component facts.
                        if record_pattern_infers(ctx, record, &ty) == Some(false) {
                            return None;
                        }
                    }
                    vlie_inference_member_attribution::member_access_and_type_resolution::record_component_types(ctx, record, &ty)
                });
                if is_java(ctx)
                    && let (Some(type_ref), Some(record)) = (type_ref.as_ref(), resolved_record)
                {
                    check_record_pattern(
                        ctx,
                        pat_id,
                        type_ref,
                        record,
                        &ty,
                        components.as_deref(),
                        fields.len(),
                    );
                }
                let components = components.filter(|c| c.len() == fields.len());
                let mut field_work = Vec::with_capacity(fields.len());
                for (i, f) in fields.into_iter().enumerate() {
                    let field_ty = match components.as_ref().and_then(|c| c.get(i)) {
                        Some(t) => {
                            ctx.record_component_types.insert(f, *t);
                            InferTy::Resolved(*t)
                        }
                        None => ctx.table.fresh_var(),
                    };
                    field_work.push((f, field_ty));
                }
                work.extend(field_work.into_iter().rev());
            }
            Pat::Or(pats) => {
                for &p in pats.iter().rev() {
                    work.push((p, ty.clone()));
                }
            }
        }
    }
}
