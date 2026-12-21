// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J31015 and J31016: a member a serializable lambda or class uses that
//! deserialization may not reach (`Check.checkAccessFromSerializableElement`).
//!
//! javac checks each name and member selection javac attributes inside a
//! serializable lambda or method reference, one whose target type is a
//! subtype of `java.io.Serializable`, and, under `-XDwarnOnAccessToMembers`,
//! inside a serializable anonymous class. A use is reported when the member
//! is a field or method whose owner isn't serializable, and the member or a
//! class enclosing it isn't public. In a lambda only a
//! member of a platform package counts, one under `java.`, `javax.` or
//! `sun.`, or with `.internal.` in its name (J31015, lint `serial`); in a
//! class every such member does (J31016).
//!
//! Runs as a post-pass over the typed body, reading the completed call,
//! field and path resolutions and the lambdas' target types.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_def::Visibility;
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

pub(crate) fn check_serializable_access(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }
    let lambda_kind = DiagnosticKind::AccessToMemberFromSerializableLambda;
    let element_kind = DiagnosticKind::AccessToMemberFromSerializableElement;
    // `-XDwarnOnAccessToMembers` turns the `serial` lint on for this check.
    let element = ctx.check_enabled(element_kind);
    let lambda = element || ctx.check_enabled(lambda_kind);
    if !lambda {
        return;
    }
    vlie_common::counters::record_check(lambda_kind);
    if element {
        vlie_common::counters::record_check(element_kind);
    }
    // The serializable lambdas and method references, inside which a use
    // reads as a lambda's; a nested lambda or class inherits the context.
    let casts: FxHashMap<ExprId<'_>, ExprId<'_>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Cast { expr: operand, .. } => Some((*operand, id)),
            _ => None,
        })
        .collect();
    ctx.serializable_functions = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::Lambda { .. } | Expr::MethodRef { .. }))
        .filter(|(id, _)| targets_serializable(ctx, &casts, *id))
        .map(|(id, _)| id)
        .collect();
    let lambdas: Vec<rowan::TextRange> = ctx
        .serializable_functions
        .iter()
        .map(|&id| ctx.expr_diagnostic_range(id))
        .filter(|range| !range.is_empty())
        .collect();
    let entry = entry_context(ctx);
    let in_serializable_class = element && entry.serializable;
    if lambdas.is_empty() && !in_serializable_class && !entry.lambda {
        return;
    }
    let mut out = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let Some((owner, index, name)) = used_member(ctx, id, expr) else {
            continue;
        };
        let at = ctx.expr_diagnostic_range(id);
        if at.is_empty() {
            continue;
        }
        let in_lambda = entry.lambda || lambdas.iter().any(|l| l.contains_range(at));
        if !in_lambda && !in_serializable_class {
            continue;
        }
        if is_serializable(ctx, owner) || !effectively_non_public(ctx, owner, index) {
            continue;
        }
        let kind = if in_lambda {
            if !restricted_package(&owner.fqn(ctx.db).package) {
                continue;
            }
            lambda_kind
        } else {
            element_kind
        };
        // javac reports a selection at its `.`, the position of its tree.
        let sites = &ctx.bwsm.source_map;
        let selected = match expr {
            Expr::FieldAccess { .. } => sites.selection_sites.get(&id),
            Expr::Call { .. } => sites.method_selection_sites.get(&id),
            _ => None,
        };
        let diagnostic = Diagnostic::with_args(kind, at, [name]);
        out.push(match selected {
            Some(dot) => diagnostic.with_reported_at(dot.start()),
            None => diagnostic,
        });
    }
    ctx.in_progress.diagnostics.extend(out);
}

/// The member a use names: a called method, a selected field, or a field
/// named alone. A local, a parameter, `this` and `super` name none.
fn used_member<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    expr: &Expr<'db>,
) -> Option<(TypeId<'db>, u32, SmolStr)> {
    let named = |(owner, index): (TypeId<'db>, u32)| {
        let name = ctx
            .type_decl(owner)
            .member(ctx.db, index)
            .map(|m| SmolStr::new(m.name.as_str()))?;
        Some((owner, index, name))
    };
    match expr {
        Expr::Call { .. } => ctx
            .in_progress
            .call_resolutions
            .get(id)
            .copied()
            .flatten()
            .and_then(named),
        Expr::FieldAccess { .. } => ctx
            .in_progress
            .field_resolutions
            .get(id)
            .copied()
            .flatten()
            .and_then(named),
        Expr::Path(_) => match ctx.in_progress.path_resolutions.get(id) {
            Some(ResolvedName::Member {
                owner,
                member_index,
            }) => named((*owner, *member_index)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the target type of the lambda or method reference `id` is a
/// subtype of `java.io.Serializable` (`Resolve.isSerializable`): the type of
/// the cast it is the operand of, an intersection such as
/// `Runnable & Serializable` included, or else the functional interface
/// type inference typed it against.
fn targets_serializable<'db>(
    ctx: &InferenceContext<'db>,
    casts: &FxHashMap<ExprId<'db>, ExprId<'db>>,
    id: ExprId<'db>,
) -> bool {
    let cast_target = casts
        .get(&id)
        .and_then(|&cast| match ctx.in_progress.expr_tys.get(cast) {
            Some(InferTy::Resolved(t)) => Some(*t),
            _ => None,
        });
    let Some(ty) = cast_target.or_else(|| ctx.functional_targets.get(&id).copied()) else {
        return false;
    };
    let serializable = |ty: Type<'db>| match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => is_serializable(ctx, *base),
        _ => false,
    };
    match ty.kind(ctx.db) {
        TypeKind::Intersection(parts) => parts.iter().any(|&part| serializable(part)),
        _ => serializable(ty),
    }
}

/// The context javac attributes a body in, as far as this check reads it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct EntryContext {
    /// `AttrContext.isSerializable`: the body's class, or a class a local or
    /// anonymous class around it is declared in, is serializable.
    serializable: bool,
    /// `AttrContext.isSerializableLambda`: a local or anonymous class around
    /// the body is declared inside a serializable lambda.
    lambda: bool,
}

/// The context the body starts in. javac's `Attr.attribClass` marks the
/// environment of a serializable class, and a local or anonymous class takes
/// a copy of the environment where it is declared, lambda included, so the
/// context passes inward through every local and anonymous class. A member
/// class gets its environment from `Enter`, before any of this is set, so
/// the walk stops at the class the item tree declares.
fn entry_context(ctx: &InferenceContext<'_>) -> EntryContext {
    let db = ctx.db;
    let mut entry = EntryContext::default();
    let mut func = ctx.func;
    while let Some(step) = func.inner_step(db) {
        let parent = func.parent(db);
        let parent_body = vlie_hir::function_body(db, parent);
        let (class, site) = match step.class {
            vlie_hir::InnerClass::Anonymous(index) => (
                Some(vlie_hir::anonymous_class_type_id(db, parent, index)),
                parent_body
                    .body
                    .anonymous_classes
                    .get(index as usize)
                    .and_then(|info| info.declaration_site.as_ref())
                    .map(|site| site.range),
            ),
            vlie_hir::InnerClass::Local(index) => (
                vlie_hir::local_class_type_id(db, &parent_body.body, parent, index),
                parent_body
                    .body
                    .local_classes
                    .get(index as usize)
                    .map(|info| info.declaration_site.range),
            ),
        };
        if class.is_some_and(|class| is_serializable(ctx, class)) {
            entry.serializable = true;
        }
        if let Some(site) = site {
            let parent_inference = crate::inference_cyclic(db, parent);
            let in_lambda = parent_inference.serializable_functions().iter().any(|&id| {
                parent_body
                    .source_map
                    .expr_map_back
                    .get(id)
                    .and_then(|ptr| ptr.as_ref())
                    .is_some_and(|ptr| ptr.range.contains_range(site))
            });
            if in_lambda {
                entry.serializable = true;
                entry.lambda = true;
                return entry;
            }
        }
        func = parent;
    }
    // Every body on the path shares the item-tree member, whose class this is.
    if super::resolve::enclosing_owner_type_id(ctx).is_some_and(|class| is_serializable(ctx, class))
    {
        entry.serializable = true;
    }
    entry
}

/// Whether `class` is `java.io.Serializable` or a subtype of it.
fn is_serializable(ctx: &InferenceContext<'_>, class: TypeId<'_>) -> bool {
    let mut seen = FxHashSet::default();
    let mut stack = vec![class];
    while let Some(current) = stack.pop() {
        if !seen.insert(current) {
            continue;
        }
        if current.is(ctx.db, vlie_salsa::WellKnownType::JavaIoSerializable) {
            return true;
        }
        // A local or anonymous class's supertypes come from its lowering.
        stack.extend(crate::supertypes::direct_supertypes(
            ctx.db, ctx.view, current,
        ));
    }
    false
}

/// Whether the member, or a class enclosing it, isn't public
/// (`Check.isEffectivelyNonPublic`). javac exempts a symbol of its root
/// package, which no class belongs to: the unnamed package is another
/// package, so a member there counts.
fn effectively_non_public(ctx: &InferenceContext<'_>, owner: TypeId<'_>, index: u32) -> bool {
    let fqn = owner.fqn(ctx.db);
    let member_public = ctx
        .type_decl(owner)
        .member(ctx.db, index)
        .is_some_and(|m| m.visibility == Visibility::Public);
    if !member_public {
        return true;
    }
    // The owner and each class enclosing it, innermost first.
    let mut classes = Vec::new();
    let Some(mut current) =
        vlie_def::resolve_type_id_from(ctx.db, ctx.file, &fqn.package, &fqn.class_path[0])
    else {
        return false;
    };
    classes.push(current);
    for segment in &fqn.class_path[1..] {
        match vlie_def::resolve_nested_type_in(ctx.db, ctx.view, current, segment) {
            vlie_def::NestedLookup::Declared(next) => {
                current = next;
                classes.push(next);
            }
            _ => break,
        }
    }
    classes
        .iter()
        .any(|class| ctx.type_decl(*class).visibility(ctx.db) != Visibility::Public)
}

/// Whether `package` is one javac restricts a serializable lambda's access
/// to (`Check.belongsToRestrictedPackage`).
fn restricted_package(package: &str) -> bool {
    package.starts_with("java.")
        || package.starts_with("javax.")
        || package.starts_with("sun.")
        || package.contains(".internal.")
}
