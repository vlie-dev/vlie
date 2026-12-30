// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The DSL-marker restriction on the implicit receivers of a Kotlin body
//! (REQ-2525): a receiver whose type carries a `@DslMarker` annotation hides
//! every receiver further out whose type carries the same one, so a bare name
//! can't read or call a member or an extension through those, and a call on
//! a written receiver can't take its dispatch receiver from them.
//!
//! Runs as a post-pass over the typed body. The receiver of a function
//! literal is known only once its call is inferred, and kotlinc too finds the
//! declaration first and then rejects the receiver, so a hidden receiver's
//! member still comes before a declaration further out
//! (`DslMarkerHidesOuterReceiver.kt`).

use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_def::{MemberDeclKind, Modifiers};
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::{SourceFile, TypeId};
use vlie_types::{Type, TypeKind};

use crate::context::InferenceContext;

use super::receivers::{class_with_members_of, implicit_receivers, member_classes};

/// Report each name of the body whose implicit receiver a nearer one hides
/// (K06004).
pub(crate) fn check_dsl_scopes(ctx: &mut InferenceContext<'_>) {
    if super::flow::is_java(ctx) {
        return;
    }
    let Some(file) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return;
    };
    let mut found = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let (name, resolved, bare) = match expr {
            Expr::Call {
                receiver,
                method_name,
                ..
            } => {
                let Some((owner, member_index)) =
                    ctx.in_progress.call_resolutions.get(id).copied().flatten()
                else {
                    continue;
                };
                let resolved = ResolvedName::Member {
                    owner,
                    member_index,
                };
                (method_name, resolved, receiver.is_none())
            }
            Expr::Path(path) if path.segments.len() == 1 => {
                let Some(resolved) = ctx.in_progress.path_resolutions.get(id) else {
                    continue;
                };
                (&path.segments[0], resolved.clone(), true)
            }
            _ => continue,
        };
        if is_hidden(ctx, file, id, &resolved, bare) {
            found.push(Diagnostic::with_args(
                DiagnosticKind::KUnresolvedReference,
                ctx.expr_diagnostic_range(id),
                [name.clone()],
            ));
        }
    }
    ctx.in_progress.diagnostics.extend(found);
}

/// Whether the name at `expr` that `name` answers reaches it through an
/// implicit receiver that shares a DSL marker with a nearer one. A `bare`
/// name has no written receiver. Beside one, only a member extension needs
/// an implicit receiver, the one that dispatches it.
fn is_hidden<'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
    bare: bool,
) -> bool {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return false;
    };
    let receivers = implicit_receivers(ctx, expr);
    if receivers.len() < 2 || !(bare || super::call::is_extension_function(ctx, name)) {
        return false;
    }
    let extended = bare
        .then(|| {
            super::bare_call::implicit_receiver_of(ctx, expr, name)
                .or_else(|| super::extension_property::implicit_receiver_of(ctx, expr, name))
        })
        .flatten();
    let extended = extended.and_then(|ty| receivers.iter().position(|receiver| *receiver == ty));
    let dispatch = has_instance(ctx, owner, member_index)
        .then(|| {
            let selected = ctx.in_progress.dispatch_receivers.get(&expr);
            receivers.iter().position(|receiver| match selected {
                Some(selected) => receiver == selected,
                None => class_with_members_of(ctx, *receiver, owner).is_some(),
            })
        })
        .flatten();
    extended
        .into_iter()
        .chain(dispatch)
        .any(|index| shares_marker(ctx, file, receivers[index], &receivers[..index]))
}

/// Whether a use of the member at `member_index` of `owner` needs an
/// instance of the class: a constructor, an enum's entry and a static member
/// don't.
fn has_instance<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>, member_index: u32) -> bool {
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|member| {
            !member.modifiers.contains(Modifiers::STATIC)
                && matches!(
                    member.kind,
                    MemberDeclKind::Method { .. }
                        | MemberDeclKind::Property { .. }
                        | MemberDeclKind::Field { .. }
                )
        })
}

/// Whether `receiver` has a DSL marker that one of `nearer` has too.
fn shares_marker<'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    receiver: Type<'db>,
    nearer: &[Type<'db>],
) -> bool {
    let markers = markers_of(ctx, file, receiver);
    !markers.is_empty()
        && nearer.iter().any(|other| {
            markers_of(ctx, file, *other)
                .iter()
                .any(|marker| markers.contains(marker))
        })
}

/// The DSL markers of the classes whose members a receiver of type `ty` has.
fn markers_of<'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    ty: Type<'db>,
) -> Vec<TypeId<'db>> {
    member_classes(ctx, ty)
        .into_iter()
        .filter_map(|class| match class.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
        .flat_map(|class| {
            vlie_resolve::dsl_markers_of(ctx.db, file, class)
                .iter()
                .copied()
                .collect::<Vec<_>>()
        })
        .collect()
}
