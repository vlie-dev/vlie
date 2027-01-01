// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks whether the assignment plugin is configured for a written target.

use vlie_hir_queries::{Expr, ExprId};

use vlie_inference_context::context::InferenceContext;

/// Assign.
pub const ASSIGN: &str = "assign";

/// Whether the body's compilation configures the plugin.
pub fn is_configured(ctx: &InferenceContext<'_>) -> bool {
    vlie_salsa::kotlinc_options_of(ctx.db, ctx.func.file(ctx.db))
        .is_some_and(|options| options.assignment_annotations().next().is_some())
}

/// Whether `annotation` on source class `class` names `expected_fqn`,
/// supporting both top-level and nested annotation class paths.
pub fn matches_source_annotation<'db>(
    ctx: &InferenceContext<'db>,
    class: vlie_salsa::TypeId<'db>,
    annotation: &vlie_item_tree::Annotation,
    expected_fqn: &str,
) -> bool {
    let qualifier = annotation.qualifier.as_deref().unwrap_or(&[]);
    let type_ref = vlie_item_tree::TypeRef::named(
        Box::<[vlie_item_tree::Name]>::from(qualifier),
        annotation.name.clone(),
    );
    if let Some(resolved) =
        vlie_name_resolution::resolve_type_ref_in_class_in(ctx.db, ctx.view, class, &type_ref)
    {
        return resolved.fqn_ref(ctx.db).display() == expected_fqn;
    }
    let (package, simple) = expected_fqn.rsplit_once('.').unwrap_or(("", expected_fqn));
    vlie_type_hierarchy::identity::names_annotation(
        ctx.db,
        class,
        Some(class),
        annotation,
        package,
        simple,
    )
}

/// Resolve nested binary tail.
pub fn resolve_nested_binary_tail<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    rest: &str,
) -> Option<vlie_salsa::TypeId<'db>> {
    if let Some(direct) = vlie_declaration_index::declared_nested_type_id_in(db, view, owner, rest)
    {
        return Some(direct);
    }
    for (idx, ch) in rest.char_indices() {
        if ch != '$' || idx == 0 || idx + 1 >= rest.len() {
            continue;
        }
        let head = &rest[..idx];
        let tail = &rest[idx + 1..];
        let Some(mid) = vlie_declaration_index::declared_nested_type_id_in(db, view, owner, head)
        else {
            continue;
        };
        if let Some(found) = resolve_nested_binary_tail(db, view, mid, tail) {
            return Some(found);
        }
    }
    None
}

/// `target` without the annotations and the safe call around it.
pub fn written<'db>(ctx: &InferenceContext<'db>, mut target: ExprId<'db>) -> ExprId<'db> {
    loop {
        target = match &ctx.bwsm.body.exprs[target] {
            Expr::Annotated { expr, .. } => *expr,
            Expr::SafeCall { call, .. } => *call,
            _ => return target,
        };
    }
}
