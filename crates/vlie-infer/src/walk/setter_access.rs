// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether Kotlin code may write a property: a property that is readable can
//! have a setter that is not (`private set`), which an assignment, an
//! increment and a compound assignment that writes back all call. The
//! property of a Java getter has the setter the class pairs with it, or none.

use smol_str::SmolStr;
use vlie_def::Visibility;
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::DeclOrigin;

use crate::context::InferenceContext;

use super::java_property::JavaProperty;

/// How an expression writes the property it targets.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Write {
    /// `=` calls the setter alone.
    Assign,
    /// `++`, `--` and a compound assignment that writes back call the getter
    /// and then the setter.
    Update,
}

/// Report K04003 when the setter of the property `target` names is hidden
/// from the body being typed. A property that is itself hidden is K04002,
/// which reading its name reports. A write to the property of a Java getter
/// resolves to the setter.
pub(super) fn check<'db>(ctx: &mut InferenceContext<'db>, target: ExprId<'db>, write: Write) {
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
    if let Some(property) = ctx.java_properties.remove(&target) {
        write_java_property(ctx, target, &property, write);
        return;
    }
    if let Some(ResolvedName::ScriptProperty { file, item_index }) =
        ctx.in_progress.path_resolutions.get(target).cloned()
    {
        if write == Write::Assign {
            let api = vlie_salsa::kotlin_api_version(ctx.db, ctx.func.file(ctx.db));
            let avail = vlie_def::script_property_api_availability(ctx.db, file, item_index);
            if avail.available_at(api, vlie_def::KotlinApiUseSite::Read)
                && !avail.available_at(api, vlie_def::KotlinApiUseSite::Write)
            {
                let prop_name = ctx
                    .db
                    .lookup_file(file)
                    .and_then(
                        |sf| match ctx.declarations(sf).items.get(item_index as usize) {
                            Some(vlie_def::Item::Property(p)) => {
                                Some(SmolStr::new(p.name.as_str()))
                            }
                            _ => None,
                        },
                    )
                    .unwrap_or_default();
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::KUnresolvedReference,
                        ctx.selected_name_range(target),
                        [prop_name],
                    ));
            }
        }
        return;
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
    if write == Write::Assign {
        let from = ctx.func.file(ctx.db);
        if vlie_resolve::is_kotlin_member_available(
            ctx.db,
            owner,
            member_index,
            from,
            vlie_def::KotlinApiUseSite::Read,
        ) && !vlie_resolve::is_kotlin_member_available(
            ctx.db,
            owner,
            member_index,
            from,
            vlie_def::KotlinApiUseSite::Write,
        ) {
            let prop_name = if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
                match members.get(member_index as usize) {
                    Some(vlie_def::MemberItem::Property(p)) => SmolStr::new(p.name.as_str()),
                    _ => SmolStr::default(),
                }
            } else {
                ctx.type_decl(owner)
                    .member(ctx.db, member_index)
                    .map(|m| SmolStr::new(m.name.as_str()))
                    .unwrap_or_default()
            };
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KUnresolvedReference,
                    ctx.selected_name_range(target),
                    [prop_name],
                ));
            return;
        }
    }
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
    report_hidden_setter(
        ctx,
        target,
        SmolStr::new(member.name.as_str()),
        setter,
        declaring,
    );
}

/// Resolve the write `target` makes to `property` to the setter it calls.
/// Report K21002 when the property has none, and K04003 when the body being
/// typed can access the getter and not the setter. A hidden getter is
/// K04002, which the read of the property reports.
fn write_java_property<'db>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
    property: &JavaProperty<'db>,
    write: Write,
) {
    let Some((owner, member_index)) = property.setter(ctx, target) else {
        // A supertype that doesn't resolve may declare the setter.
        if crate::supertypes::hierarchy_resolved(ctx.db, ctx.view, property.receiver()) {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KValReassignment,
                    ctx.selected_name_range(target),
                    [property.name()],
                ));
        }
        return;
    };
    match write {
        Write::Assign => {
            ctx.in_progress
                .call_resolutions
                .insert(target, Some((owner, member_index)));
        }
        Write::Update => {
            ctx.update_setters.insert(target, (owner, member_index));
        }
    }
    if !property.is_hidden(ctx)
        && super::resolve::kotlin_member_denied(ctx, owner, member_index)
        && let Some(setter) = ctx.type_decl(owner).member(ctx.db, member_index)
    {
        let declaring = owner.fqn(ctx.db).class_path.last().cloned();
        report_hidden_setter(
            ctx,
            target,
            property.name(),
            setter.visibility,
            declaring.unwrap_or_default(),
        );
    }
}

/// Report K04003 for the write `target` makes to the property `name`, whose
/// setter `declaring` declares with `visibility`.
fn report_hidden_setter<'db>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
    name: SmolStr,
    visibility: Visibility,
    declaring: SmolStr,
) {
    let word = super::resolve::visibility_word(visibility);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KInvisibleSetter,
            ctx.selected_name_range(target),
            [name, SmolStr::new_static(word), declaring],
        ));
}
