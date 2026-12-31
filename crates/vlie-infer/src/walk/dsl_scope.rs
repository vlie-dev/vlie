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

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_def::{MemberDeclKind, MemberItem, Modifiers};
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::{SourceFile, TypeId};
use vlie_types::{Type, TypeKind};

use crate::context::InferenceContext;

use super::receivers::{
    class_with_members_of, extension_type, implicit_receivers,
    kotlin_enclosing_class_and_companion_receivers, member_classes, receivers_around_class,
};

/// Report each name of the body whose implicit receiver a nearer one hides
/// (K06004).
pub(crate) fn check_dsl_scopes<'db>(ctx: &mut InferenceContext<'db>) {
    if super::flow::is_java(ctx) {
        return;
    }
    let Some(file) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return;
    };
    let mut marker_cache: FxHashMap<Type<'db>, Vec<TypeId<'db>>> = FxHashMap::default();
    if !body_has_any_dsl_marker(ctx, file, &mut marker_cache) {
        return;
    }
    let mut found = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::Call {
                receiver,
                method_name,
                ..
            } => {
                let callee = ctx
                    .in_progress
                    .call_resolutions
                    .get(id)
                    .copied()
                    .flatten()
                    .or_else(|| ctx.in_progress.field_resolutions.get(id).copied().flatten())
                    .map(|(owner, member_index)| ResolvedName::Member {
                        owner,
                        member_index,
                    })
                    .or_else(|| ctx.in_progress.path_resolutions.get(id).cloned());
                let callee_hidden = callee.as_ref().is_some_and(|resolved| {
                    is_hidden(
                        ctx,
                        file,
                        id,
                        resolved,
                        receiver.is_none(),
                        &mut marker_cache,
                    )
                });
                let invoke_hidden = !callee_hidden
                    && ctx.invoked_operators.get(&id).copied().is_some_and(
                        |(owner, member_index)| {
                            let resolved = ResolvedName::Member {
                                owner,
                                member_index,
                            };
                            is_hidden(ctx, file, id, &resolved, false, &mut marker_cache)
                        },
                    );
                if callee_hidden || invoke_hidden {
                    found.push(Diagnostic::with_args(
                        DiagnosticKind::KUnresolvedReference,
                        ctx.expr_diagnostic_range(id),
                        [method_name.clone()],
                    ));
                }
            }
            Expr::Path(path) if path.segments.len() == 1 => {
                let Some(resolved) = ctx.in_progress.path_resolutions.get(id) else {
                    continue;
                };
                if is_hidden(ctx, file, id, resolved, true, &mut marker_cache) {
                    found.push(Diagnostic::with_args(
                        DiagnosticKind::KUnresolvedReference,
                        ctx.expr_diagnostic_range(id),
                        [path.segments[0].clone()],
                    ));
                }
            }
            Expr::FieldAccess { name, .. } => {
                let Some((owner, member_index)) =
                    ctx.in_progress.field_resolutions.get(id).copied().flatten()
                else {
                    continue;
                };
                let resolved = ResolvedName::Member {
                    owner,
                    member_index,
                };
                if is_hidden(ctx, file, id, &resolved, false, &mut marker_cache) {
                    found.push(Diagnostic::with_args(
                        DiagnosticKind::KUnresolvedReference,
                        ctx.expr_diagnostic_range(id),
                        [name.clone()],
                    ));
                }
            }
            Expr::UnaryOp { .. }
            | Expr::BinaryOp { .. }
            | Expr::Index { .. }
            | Expr::CompoundAssign { .. }
            | Expr::WhenIn { .. } => {
                let Some((owner, member_index)) = ctx
                    .in_progress
                    .call_resolutions
                    .get(id)
                    .copied()
                    .flatten()
                    .or_else(|| ctx.operator_resolutions.get(&id).copied())
                else {
                    continue;
                };
                let resolved = ResolvedName::Member {
                    owner,
                    member_index,
                };
                if is_hidden(ctx, file, id, &resolved, false, &mut marker_cache) {
                    let name = member_name(ctx, owner, member_index)
                        .unwrap_or_else(|| SmolStr::new_static("operator"));
                    found.push(Diagnostic::with_args(
                        DiagnosticKind::KUnresolvedReference,
                        ctx.expr_diagnostic_range(id),
                        [name],
                    ));
                }
            }
            _ => {}
        }
    }
    ctx.in_progress.diagnostics.extend(found);
}

/// Whether any implicit receiver reachable in the body carries a `@DslMarker`,
/// populating `marker_cache` for reuse during the body scan.
fn body_has_any_dsl_marker<'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    marker_cache: &mut FxHashMap<Type<'db>, Vec<TypeId<'db>>>,
) -> bool {
    if ctx.refinements.narrows_receivers() {
        return true;
    }
    let body_types = ctx
        .lambda_receiver_scopes
        .values()
        .map(|literal| literal.ty)
        .chain(extension_type(ctx, None))
        .chain(kotlin_enclosing_class_and_companion_receivers(ctx))
        .chain(receivers_around_class(ctx).into_iter().map(|r| r.ty))
        .chain(ctx.in_progress.dispatch_receivers.values().copied())
        .chain(ctx.in_progress.dispatch_receiver_types.values().copied());
    for ty in body_types {
        if !markers_of_cached(ctx, file, ty, marker_cache).is_empty() {
            return true;
        }
    }
    false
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
    marker_cache: &mut FxHashMap<Type<'db>, Vec<TypeId<'db>>>,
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
    if receivers.len() < 2 || !(bare || is_member_extension(ctx, name)) {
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
            let selected = ctx
                .in_progress
                .dispatch_receivers
                .get(&expr)
                .or_else(|| ctx.in_progress.dispatch_receiver_types.get(&expr));
            selected
                .and_then(|selected| receivers.iter().position(|receiver| receiver == selected))
                .or_else(|| {
                    receivers
                        .iter()
                        .position(|receiver| class_with_members_of(ctx, *receiver, owner).is_some())
                })
        })
        .flatten();
    extended.into_iter().chain(dispatch).any(|index| {
        shares_marker(
            ctx,
            file,
            receivers[index],
            &receivers[..index],
            marker_cache,
        )
    })
}

/// Whether `name` is a member extension function or property.
fn is_member_extension<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    if super::call::is_extension_function(ctx, name) {
        return true;
    }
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
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Property(prop)) if prop.receiver_type.is_some()
        );
    }
    if let Some((_, _, _, prop)) =
        super::extension_property::source_property(ctx, owner, member_index)
    {
        return prop.receiver_type.is_some();
    }
    ctx.type_decl(owner)
        .kotlin_receiver_type(member_index)
        .is_some()
}

/// The declared name of member `member_index` of `owner`.
fn member_name<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<SmolStr> {
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        return match members.get(member_index as usize)? {
            MemberItem::Method(m) => Some(m.name.as_str().into()),
            MemberItem::Property(p) => Some(p.name.as_str().into()),
            MemberItem::Field(f) => Some(f.name.as_str().into()),
            _ => None,
        };
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .map(|member| member.name.as_str().into())
}

/// Whether a use of the member at `member_index` of `owner` needs an
/// instance of the class: a constructor, an enum's entry and a static member
/// don't.
fn has_instance<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>, member_index: u32) -> bool {
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        return match members.get(member_index as usize) {
            Some(MemberItem::Method(m)) => !m.modifiers.contains(Modifiers::STATIC),
            Some(MemberItem::Property(p)) => !p.modifiers.contains(Modifiers::STATIC),
            Some(MemberItem::Field(f)) => !f.modifiers.contains(Modifiers::STATIC),
            _ => false,
        };
    }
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
    marker_cache: &mut FxHashMap<Type<'db>, Vec<TypeId<'db>>>,
) -> bool {
    let markers = markers_of_cached(ctx, file, receiver, marker_cache).to_vec();
    !markers.is_empty()
        && nearer.iter().any(|&other| {
            markers_of_cached(ctx, file, other, marker_cache)
                .iter()
                .any(|marker| markers.contains(marker))
        })
}

/// Cached lookup of the DSL markers on the classes whose members `ty` has.
fn markers_of_cached<'a, 'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    ty: Type<'db>,
    cache: &'a mut FxHashMap<Type<'db>, Vec<TypeId<'db>>>,
) -> &'a [TypeId<'db>] {
    cache
        .entry(ty)
        .or_insert_with(|| markers_of(ctx, file, ty))
        .as_slice()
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

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn dsl_marker_hides_outer_member_extension_operator_and_property() {
        let mut db = TestDb::new();
        db.add_kotlin("package kotlin\nannotation class DslMarker");
        let (sf, _) = db.add_kotlin(
            "@DslMarker
            annotation class MyDsl

            @MyDsl
            class Outer {
                operator fun String.unaryPlus() {}
                val String.tag: Int get() = 1
                fun inner(block: Inner.() -> Unit) {}
            }

            @MyDsl
            class Inner

            fun build(block: Outer.() -> Unit) {}

            fun test() {
                build {
                    inner {
                        +\"text\"
                        val n = \"text\".tag
                    }
                }
            }",
        );
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        let unresolved: Vec<_> = diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KUnresolvedReference)
            .map(|d| d.args.first().map(|s| s.as_str()).unwrap_or(""))
            .collect();
        assert!(
            unresolved.contains(&"unaryPlus"),
            "expected K06004 on outer member extension unary operator `+\"text\"`: {diags:?}"
        );
        assert!(
            unresolved.contains(&"tag"),
            "expected K06004 on outer member extension property `\"text\".tag`: {diags:?}"
        );
    }
}
