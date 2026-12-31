// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The assignment compiler plugin: in a compilation that configures it with
//! annotations, `x = v` is the call `x.assign(v)` when `x` is a `val`
//! property or a `final` Java field whose class, or a supertype of it,
//! carries one of them. A `var`, a local and a parameter keep their
//! assignment.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_def::MemberDeclKind;
use vlie_hir::{CompoundAssignOperator, Expr, ExprId};
use vlie_types::{InferTy, TypeKind};

use crate::context::InferenceContext;

use super::call::ReceiverCall;
use super::operator_call;
use super::operator_selection::{self, Inapplicable, Miss, Selection};
use super::setter_access;

const ASSIGN: &str = "assign";

/// Whether the body's compilation configures the plugin.
pub(super) fn is_configured(ctx: &InferenceContext<'_>) -> bool {
    vlie_salsa::kotlinc_options_of(ctx.db, ctx.func.file(ctx.db))
        .is_some_and(|options| options.assignment_annotations().next().is_some())
}

/// Whether the plugin turns the assignment to `target`, which is typed, into
/// a call.
pub(super) fn takes<'db>(ctx: &mut InferenceContext<'db>, target: ExprId<'db>) -> bool {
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
    let mut pending: Vec<_> = super::receivers::member_classes(ctx, ty)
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
        let decl = vlie_def::type_decl_in(ctx.db, ctx.view, class);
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
        pending.extend(crate::supertypes::direct_supertypes(
            ctx.db, ctx.view, class,
        ));
    }
    false
}

/// Whether a class-file annotation binary name (`p.Outer$Inner` or `p.Ann$V1`)
/// matches a configured dotted FQN string (`p.Outer.Inner` or `p.Ann$V1`).
///
/// Fast-paths exact equality. When `binary_ann` contains `$`, resolves it in
/// `ctx.view` so nested annotations match their canonical dotted FQN while
/// top-level classes with literal `$` in their names do not collide with dotted
/// paths; falls back to `$` -> `.` replacement only when unresolved.
pub(super) fn binary_annotation_matches(
    ctx: &InferenceContext<'_>,
    binary_ann: &str,
    target: &str,
) -> bool {
    binary_annotation_matches_in_view(ctx.db, ctx.view, binary_ann, target)
}

fn binary_annotation_matches_in_view<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    binary_ann: &str,
    target: &str,
) -> bool {
    if binary_ann == target {
        return true;
    }
    if !binary_ann.contains('$') {
        return false;
    }
    match resolve_binary_type_in_view(db, view, binary_ann) {
        Some(tid) => tid.fqn(db).display() == target,
        None => binary_ann.replace('$', ".") == target,
    }
}

fn resolve_binary_type_in_view<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    binary_name: &str,
) -> Option<vlie_salsa::TypeId<'db>> {
    let (package, simple) = binary_name.rsplit_once('.').unwrap_or(("", binary_name));
    if let Some(tid) = vlie_def::resolve_type_id_in_view(db, view, package, simple) {
        return Some(tid);
    }
    for (idx, ch) in simple.char_indices() {
        if ch != '$' || idx == 0 || idx + 1 >= simple.len() {
            continue;
        }
        let top = &simple[..idx];
        let rest = &simple[idx + 1..];
        let Some(owner) = vlie_def::resolve_type_id_in_view(db, view, package, top) else {
            continue;
        };
        if let Some(nested) = resolve_nested_binary_tail(db, view, owner, rest) {
            return Some(nested);
        }
    }
    None
}

fn resolve_nested_binary_tail<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    rest: &str,
) -> Option<vlie_salsa::TypeId<'db>> {
    if let Some(direct) = vlie_def::declared_nested_type_id_in(db, view, owner, rest) {
        return Some(direct);
    }
    for (idx, ch) in rest.char_indices() {
        if ch != '$' || idx == 0 || idx + 1 >= rest.len() {
            continue;
        }
        let head = &rest[..idx];
        let tail = &rest[idx + 1..];
        let Some(mid) = vlie_def::declared_nested_type_id_in(db, view, owner, head) else {
            continue;
        };
        if let Some(found) = resolve_nested_binary_tail(db, view, mid, tail) {
            return Some(found);
        }
    }
    None
}

/// Whether `annotation` on source class `class` names `expected_fqn`,
/// supporting both top-level and nested annotation class paths.
fn matches_source_annotation<'db>(
    ctx: &InferenceContext<'db>,
    class: vlie_salsa::TypeId<'db>,
    annotation: &vlie_def::Annotation,
    expected_fqn: &str,
) -> bool {
    let qualifier = annotation.qualifier.as_deref().unwrap_or(&[]);
    let type_ref = vlie_def::TypeRef::named(
        Box::<[vlie_def::Name]>::from(qualifier),
        annotation.name.clone(),
    );
    if let Some(resolved) =
        vlie_resolve::resolve_type_ref_in_class_in(ctx.db, ctx.view, class, &type_ref)
    {
        return resolved.fqn_ref(ctx.db).display() == expected_fqn;
    }
    let (package, simple) = expected_fqn.rsplit_once('.').unwrap_or(("", expected_fqn));
    crate::identity::names_annotation(ctx.db, class, Some(class), annotation, package, simple)
}

/// `target` without the annotations and the safe call around it.
fn written<'db>(ctx: &InferenceContext<'db>, mut target: ExprId<'db>) -> ExprId<'db> {
    loop {
        target = match &ctx.bwsm.body.exprs[target] {
            Expr::Annotated { expr, .. } => *expr,
            Expr::SafeCall { call, .. } => *call,
            _ => return target,
        };
    }
}

/// Whether `target` names a `val` property or a `final` field.
fn is_val<'db>(ctx: &InferenceContext<'db>, target: ExprId<'db>) -> bool {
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

/// Type the assignment `expr_id` as the call of `assign` on `target` with
/// `value`, which has to return `Unit`.
pub(super) fn infer_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
) {
    // The property is read and never written.
    ctx.java_properties.remove(&written(ctx, target));
    let receiver = ctx.expr_ty(target);
    let args = [value];
    let arg_tys = operator_selection::argument_types(ctx, &args);
    let call = ReceiverCall {
        expr_id,
        method_name: ASSIGN,
        args: &args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: super::call::Pass::Final,
    };
    let selection = operator_selection::select_function(ctx, &call, target, &receiver);
    let function = match selection {
        Selection::Unique(function) => function,
        // An operator leaves its one member's arguments to the check of the
        // operand; the value of an assignment has no other check.
        Selection::Absent(Miss::Arguments(Inapplicable::OneMember)) => {
            if super::kotlin_call::kt_arguments_are_judged(ctx, &args, &arg_tys) {
                let range = operator_call::operator_range(ctx, expr_id);
                super::kotlin_call::report_kotlin_overload(
                    ctx,
                    DiagnosticKind::KInapplicableCandidate,
                    range,
                    ASSIGN,
                );
            }
            return;
        }
        selection => {
            operator_call::report_at_operator(ctx, &call, &receiver, &selection);
            return;
        }
    };
    // Flow analysis reads this: the assignment calls an assignment operator
    // and writes nothing.
    ctx.compound_assign_operators
        .insert(expr_id, CompoundAssignOperator::Assign);
    function.settle_arguments(ctx, &call);
    operator_call::record(ctx, expr_id, &function);
    let result = operator_call::result_type(ctx, &call, &receiver, *function);
    if operator_selection::is_unknown(ctx.db, &result) {
        return;
    }
    let result = super::overload::arg_type(ctx, &result);
    if !crate::kotlin_view::is_unit(ctx.db, ctx.view, result) {
        let range = operator_call::operator_range(ctx, expr_id);
        let found = ctx.type_printer().display_type(result);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KAssignmentOperatorReturnsUnit,
            range,
            [SmolStr::new_static(ASSIGN), SmolStr::new(found)],
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::binary_annotation_matches_in_view;
    use vlie_def::ClassViewKey;
    use vlie_salsa::TestDb;

    #[test]
    fn binary_annotation_matches_distinguishes_nested_from_literal_dollar() {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin(
            "package p\n\
             annotation class `Ann$V1`\n\
             class Outer { annotation class NestedAnn }\n\
             class `Outer$1` { annotation class `Inner$2` }\n",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let view = ClassViewKey::of_file(db, file);

        // Exact match fast path.
        assert!(binary_annotation_matches_in_view(
            db, view, "p.Ann", "p.Ann"
        ));
        assert!(!binary_annotation_matches_in_view(
            db, view, "p.Ann", "p.Other"
        ));

        // Top-level annotation with literal `$` must not collide with dotted path.
        assert!(binary_annotation_matches_in_view(
            db, view, "p.Ann$V1", "p.Ann$V1"
        ));
        assert!(!binary_annotation_matches_in_view(
            db, view, "p.Ann$V1", "p.Ann.V1"
        ));

        // Nested annotation matches canonical dotted FQN.
        assert!(binary_annotation_matches_in_view(
            db,
            view,
            "p.Outer$NestedAnn",
            "p.Outer.NestedAnn"
        ));

        // Nested annotation where both segments contain literal `$`.
        assert!(binary_annotation_matches_in_view(
            db,
            view,
            "p.Outer$1$Inner$2",
            "p.Outer$1.Inner$2"
        ));
        assert!(!binary_annotation_matches_in_view(
            db,
            view,
            "p.Outer$1$Inner$2",
            "p.Outer.1.Inner.2"
        ));

        // Unresolved annotation falls back to `$` -> `.` replacement.
        assert!(binary_annotation_matches_in_view(
            db,
            view,
            "missing.Outer$Inner",
            "missing.Outer.Inner"
        ));
    }
}
