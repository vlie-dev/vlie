// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K04004 for a typealias that an expression names and can't access. The class
//! the typealias stands for has its own access, which the class checks read.

use smol_str::SmolStr;
use vlie_declaration_index::TypeScope;
use vlie_declarations_kotlin::{ExpandedAliasType, hidden_type_alias_visibility};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_type_attribution::member_type_projection::{type_parameters, visibility_word};
use vlie_item_tree::{Name, TypeRef};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;

use crate::member_access_and_type_resolution::inaccessible_type_visibility;

/// Reports the typealiases that names, qualifiers, class literals and
/// constructor references of a walked Kotlin body use without access. A call
/// reports its own where it reaches the class ([`report_hidden_alias`]).
pub fn check_hidden_aliases(ctx: &mut InferenceContext<'_>) {
    if !ctx.fim().language.is_kotlin() {
        return;
    }
    let mut uses = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let class = match expr {
            Expr::Path(_) => match ctx.in_progress.path_resolutions.get(id) {
                Some(ResolvedName::Type(class)) => Some(*class),
                _ => None,
            },
            Expr::FieldAccess { .. } => ctx.in_progress.type_name(id),
            Expr::MethodRef {
                receiver: None,
                type_ref: None,
                ..
            } => ctx
                .in_progress
                .method_ref_resolutions
                .get(id)
                .copied()
                .flatten()
                .map(|(owner, _)| owner),
            _ => None,
        };
        // A class that is out of reach itself is reported already.
        if let Some(class) = class
            && inaccessible_type_visibility(ctx, class).is_none()
        {
            uses.push((id, class));
        }
    }
    for (id, class) in uses {
        report_hidden_alias(ctx, id, class);
    }
}

/// Reports the typealias of `class` that `expr`, a name or a call of one, uses
/// without access. Returns whether it did.
pub fn report_hidden_alias<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    class: TypeId<'db>,
) -> bool {
    let Some((name, visibility)) = hidden_alias(ctx, expr, class) else {
        return false;
    };
    let at = ctx.selected_name_range(expr);
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::KInaccessibleType,
        at,
        [name, SmolStr::new_static(visibility_word(visibility))],
    ));
    true
}

/// The name and the visibility of the typealias of `class` that `expr` names
/// and has no access to.
fn hidden_alias<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    class: TypeId<'db>,
) -> Option<(SmolStr, vlie_item_tree::Visibility)> {
    if !ctx.fim().language.is_kotlin() {
        return None;
    }
    let mut segments = written_name(ctx, expr)?;
    let name = segments.pop()?;
    let spelled = SmolStr::new(name.as_str());
    let written = TypeRef::named(segments, name);
    let file = ctx.fim().file;
    let enclosing = vlie_name_resolution::enclosing_type_ids(ctx.db, ctx.func);
    let scope = TypeScope {
        // An expression names no type parameter.
        type_parameters: type_parameters(ctx).for_qualifier(),
        ..TypeScope::in_classes(ctx.db, file, &enclosing)
    };
    let visibility = hidden_type_alias_visibility(ctx.db, scope, &written)?;
    // The expression can have taken a local class of the name.
    let alias = vlie_declarations_kotlin::type_alias_in_declaration_scope(ctx.db, scope, &written)?;
    let aliased = vlie_declarations_kotlin::expanded_alias_decl(ctx.db, file, alias)?;
    let ExpandedAliasType::Class { type_id, .. } = aliased.body.as_ref() else {
        return None;
    };
    let canonical = |id| vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, id);
    (canonical(*type_id) == canonical(class)).then_some((spelled, visibility))
}

/// The dotted name that `expr` spells: its own for a name, and that of what it
/// calls or refers to for a call or a callable reference.
fn written_name<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<Vec<Name>> {
    let mut reversed = Vec::new();
    let mut at = Some(expr);
    while let Some(id) = at {
        at = match &ctx.bwsm.body.exprs[id] {
            Expr::Path(path) => {
                reversed.extend(path.segments.iter().rev().map(|s| Name::new(s.as_str())));
                None
            }
            Expr::FieldAccess { receiver, name } => {
                reversed.push(Name::new(name.as_str()));
                Some(*receiver)
            }
            Expr::Call {
                receiver,
                method_name,
                ..
            }
            | Expr::MethodRef {
                receiver,
                method_name,
                ..
            } if id == expr => {
                reversed.push(Name::new(method_name.as_str()));
                *receiver
            }
            _ => return None,
        };
    }
    reversed.reverse();
    Some(reversed)
}
