// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether Kotlin code may write a property: a property that is readable can
//! have a setter that is not (`private set`), which an assignment, an
//! increment and a compound assignment that writes back all call.

use smol_str::SmolStr;
use vlie_def::Visibility;
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::DeclOrigin;

use crate::context::InferenceContext;

/// Report K04003 when the setter of the property `target` names is hidden
/// from the body being typed. A property that is itself hidden is K04002,
/// which reading its name reports.
pub(super) fn check<'db>(ctx: &mut InferenceContext<'db>, target: ExprId<'db>) {
    if super::flow::is_java(ctx) {
        return;
    }
    let mut target = target;
    loop {
        target = match &ctx.bwsm.body.exprs[target] {
            Expr::Annotated { expr, .. } => *expr,
            Expr::SafeCall { call, .. } => *call,
            _ => break,
        };
    }
    let property = match ctx.in_progress.field_resolutions.get(target) {
        Some(Some(member)) => Some(*member),
        _ => match ctx.in_progress.path_resolutions.get(target) {
            Some(ResolvedName::Member {
                owner,
                member_index,
            }) => Some((*owner, *member_index)),
            _ => None,
        },
    };
    let Some((owner, member_index)) = property else {
        return;
    };
    let DeclOrigin::Source(declared) = owner.origin(ctx.db) else {
        return;
    };
    let decl = ctx.type_decl(owner);
    let Some(member) = decl.member(ctx.db, member_index) else {
        return;
    };
    let Some(setter) = member.setter_visibility else {
        return;
    };
    let facade = decl.is_kotlin_file_facade(ctx.db);
    let from = ctx.func.file(ctx.db);
    let hidden = |visibility: Visibility| match visibility {
        Visibility::Private if facade => !vlie_salsa::same_declaring_file(ctx.db, declared, from),
        _ => super::resolve::member_access_denied(ctx, owner, visibility),
    };
    if hidden(member.visibility) || !hidden(setter) {
        return;
    }
    let declaring = if facade {
        vlie_resolve::declaring_file_name(ctx.db, declared)
    } else {
        owner
            .fqn(ctx.db)
            .class_path
            .last()
            .cloned()
            .unwrap_or_default()
    };
    let name = SmolStr::new(member.name.as_str());
    let word = super::resolve::visibility_word(setter);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KInvisibleSetter,
            ctx.selected_name_range(target),
            [name, SmolStr::new_static(word), declaring],
        ));
}
