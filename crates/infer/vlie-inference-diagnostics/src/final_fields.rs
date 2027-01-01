// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `TryResourceAssignment` (J21009), an assignment to a try-with-resources
//! resource, and `AssignmentToFinal` (J21006) for a Java `final` field: an
//! assignment
//! javac's attribution rejects whatever the flow, because the field isn't
//! one the assigning code may initialize (JLS 4.12.4, 8.3.1.2, 16).
//!
//! A blank `final` field may be assigned only by its simple name or as
//! `this.name` from its own class's constructors, instance initializers and
//! instance field initializers, or a static one from its class's static
//! initializers and static field initializers; whether it is assigned
//! exactly once there is flow analysis's question. Every other assignment
//! to a `final` field is an error: one in a method or a lambda in a method,
//! one through another object, one of another class's field, one to a record
//! component's field in a compact constructor, and one to a constant. An
//! assignment in a lambda in a constructor, one in an anonymous or local
//! class's body, and one to a field with a non-constant initializer from an
//! initializing body go unreported, because this check reports only what it
//! knows.

use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId, Pat};
use vlie_item_tree::{ClassKind, MemberItem, Modifiers};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;

use vlie_inference_context::context::InferenceContext;

/// The kind of body the assignment sits in.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Site {
    /// A method, of a named, anonymous or local class.
    Method,
    /// A constructor, an instance initializer or an instance field's
    /// initializer.
    InstanceInit,
    /// A record's compact constructor, which assigns the components' fields
    /// itself (JLS 8.10.4.2). A component's simple name is its parameter.
    CompactConstructor,
    /// A static initializer or a static field's initializer.
    StaticInit,
}

fn site(ctx: &InferenceContext<'_>) -> Option<Site> {
    // A body of an anonymous or local class may be one of its constructors
    // or initializers, which this can't tell from a method.
    if ctx.func.inner_step(ctx.db).is_some() {
        return None;
    }
    let sf = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let tree = ctx.declarations(sf);
    let cls = vlie_declaration_index::navigate_class_item(tree, ctx.func.item_loc(ctx.db)?)?;
    match cls.members.get(ctx.func.member(ctx.db)? as usize)? {
        MemberItem::Method(_) => Some(Site::Method),
        MemberItem::Constructor(_)
            if cls.kind == ClassKind::Record && takes_record_components(ctx) =>
        {
            Some(Site::CompactConstructor)
        }
        MemberItem::Constructor(_) => Some(Site::InstanceInit),
        MemberItem::Initializer(i) if i.is_static => Some(Site::StaticInit),
        MemberItem::Initializer(_) => Some(Site::InstanceInit),
        MemberItem::Field(f) if f.modifiers.contains(Modifiers::STATIC) => Some(Site::StaticInit),
        MemberItem::Field(_) => Some(Site::InstanceInit),
        _ => None,
    }
}

/// Whether the body's parameters are written as a record's components, which
/// only a compact constructor's are.
fn takes_record_components(ctx: &InferenceContext<'_>) -> bool {
    let body = &ctx.bwsm.body;
    body.params.iter().any(|&pat| match body.pats[pat] {
        Pat::Bind { binding, .. } => ctx.bwsm.source_map.is_record_component(binding),
        _ => false,
    })
}

/// The field an assignment target names, its owner and index, and whether
/// the target is the simple name or `this.name`.
fn target_field<'db>(
    ctx: &InferenceContext<'db>,
    target: ExprId<'db>,
) -> Option<(TypeId<'db>, u32, bool)> {
    match &ctx.bwsm.body.exprs[target] {
        Expr::Path(path) => match ctx.in_progress.path_resolutions.get(target)? {
            ResolvedName::Member {
                owner,
                member_index,
            } => Some((*owner, *member_index, path.segments.len() == 1)),
            _ => None,
        },
        Expr::FieldAccess { receiver, .. } => {
            let (owner, index) = (*ctx.in_progress.field_resolutions.get(target)?)?;
            let this = matches!(
                ctx.bwsm.body.exprs[*receiver],
                Expr::This { qualifier: None }
            );
            Some((owner, index, this))
        }
        _ => None,
    }
}

/// Check final field assignments.
pub fn check_final_field_assignments(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }
    let targets: Vec<ExprId<'_>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. }
            | Expr::CompoundAssign { target, .. }
            | Expr::PreIncrement { target }
            | Expr::PreDecrement { target }
            | Expr::PostIncrement { target }
            | Expr::PostDecrement { target } => Some(*target),
            _ => None,
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    let mut found = Vec::new();
    // A try-with-resources resource is implicitly final, and javac names
    // the assignment to it on its own (JLS 14.20.3).
    for &target in &targets {
        let binding = match &ctx.bwsm.body.exprs[target] {
            Expr::LocalRef(b) => *b,
            Expr::Path(_) => match ctx.in_progress.path_resolutions.get(target) {
                Some(ResolvedName::Local(b)) => *b,
                _ => continue,
            },
            _ => continue,
        };
        if ctx.bwsm.scopes.is_try_resource(binding) {
            found.push(Diagnostic::with_args(
                DiagnosticKind::TryResourceAssignment,
                ctx.expr_diagnostic_range(target),
                [ctx.bwsm.body.bindings[binding].name.clone()],
            ));
        }
    }
    let Some(site) = site(ctx) else {
        ctx.in_progress.diagnostics.extend(found);
        return;
    };
    let own_class =
        vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx);
    for target in targets {
        let Some((owner, index, simple)) = target_field(ctx, target) else {
            continue;
        };
        let Some(field) = ctx.type_decl(owner).member(ctx.db, index) else {
            continue;
        };
        let vlie_declaration_types::MemberDeclKind::Field { is_const, .. } = field.kind else {
            continue;
        };
        if !field.modifiers.contains(Modifiers::FINAL) {
            continue;
        }
        let is_static = field.modifiers.contains(Modifiers::STATIC);
        let initializing_site = match site {
            Site::Method => false,
            Site::InstanceInit => !is_static,
            // A component's simple name is the parameter, so an assignment to
            // its field names the field through `this`.
            Site::CompactConstructor => false,
            Site::StaticInit => is_static,
        };
        let may_initialize = !is_const && simple && initializing_site && own_class == Some(owner);
        if !may_initialize {
            found.push(Diagnostic::with_args(
                DiagnosticKind::AssignmentToFinal,
                ctx.expr_diagnostic_range(target),
                [field.name.as_str().into()],
            ));
        }
    }
    ctx.in_progress.diagnostics.extend(found);
}
