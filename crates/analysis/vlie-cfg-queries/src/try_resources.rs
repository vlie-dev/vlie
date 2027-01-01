// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java try-with-resources flow diagnostics (`J21010`, `J32003`, `J32004`).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::{Modifiers, Name, TypeRef, Visibility};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BindingId, Body, BodyScopes, BodyWithSourceMap, DefId, DefKind, Expr, ExprId, FunctionLoc,
    InferenceResult, InnerClass, MemberId, ResourceClose, function_body, inner_class_bodies,
};
use vlie_inference_bodies::{SubtypeChecker, inference};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::flow::expr_range;

/// J32003, javac's `try` lint, off by default: a zero-argument `close()`
/// call whose receiver resolves to a resource declared by an enclosing
/// try-with-resources statement and whose resolved method overrides
/// `java.lang.AutoCloseable.close()`, as javac's `Attr.visitSelect` finds it
/// (`TryExplicitCloseCall`). Synthetic closes added by try-with-resources
/// lowering (`resource_closes`) are skipped, as are calls on shadowed
/// locals or fields, aliases, expression resources (`try (outer)`), and
/// calls whose method or `AutoCloseable` relationship cannot be established.
pub(crate) fn collect_explicit_close_of_try_resources<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    scopes: &BodyScopes<'db>,
    infer: &InferenceResult<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let kind = DiagnosticKind::ExplicitCloseOfTryResource;
    let file = func.file(db);
    if !vlie_salsa::check_enabled(db, file, kind) {
        return;
    }
    vlie_runtime::counters::record_check(kind);
    let mut close_ctx: Option<(Type<'db>, ClassViewKey<'db>, SubtypeChecker<'db>)> = None;
    let mut sites: Vec<rowan::TextRange> = Vec::new();
    for (call_id, expr) in bwsm.body.exprs.iter() {
        let Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } = expr
        else {
            continue;
        };
        if method_name.as_str() != "close"
            || !args.is_empty()
            || bwsm.source_map.resource_close(&call_id).is_some()
        {
            continue;
        }
        let Some(&dot) = bwsm.source_map.method_selection_site_in_body(&call_id) else {
            continue;
        };
        let is_resource = match &bwsm.body.exprs[*receiver] {
            Expr::LocalRef(binding) => scopes.is_try_resource(*binding),
            _ => match infer.path_resolutions.get(*receiver) {
                Some(DefId {
                    kind:
                        DefKind::Local {
                            body_owner,
                            binding,
                        },
                }) => {
                    if *body_owner == func {
                        scopes.is_try_resource(*binding)
                    } else {
                        function_body(db, *body_owner)
                            .scopes
                            .is_try_resource(*binding)
                    }
                }
                Some(_) => false,
                None => match &bwsm.body.exprs[*receiver] {
                    Expr::Path(path) if path.segments.len() == 1 => scopes
                        .local_named(*receiver, &path.segments[0])
                        .is_some_and(|b| scopes.is_try_resource(b)),
                    _ => false,
                },
            },
        };
        if !is_resource {
            continue;
        }
        let Some(DefId {
            kind: DefKind::Function(MemberId { owner, index }),
        }) = infer.call_resolutions.get(call_id)
        else {
            continue;
        };
        let (auto_closeable_ty, view, checker) = match &mut close_ctx {
            Some(ctx) => ctx,
            None => {
                let closeable_ref = TypeRef::named(
                    [Name::new("java"), Name::new("lang")],
                    Name::new("AutoCloseable"),
                );
                let Some(auto_closeable) =
                    vlie_name_resolution::resolve_type_ref_to_id(db, fim, &closeable_ref)
                else {
                    return;
                };
                let auto_closeable_ty = Type::new(
                    db,
                    TypeKind::Applied {
                        base: auto_closeable,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::Nullable,
                );
                let view = ClassViewKey::of_file(db, file);
                let checker = SubtypeChecker::new(db, view);
                close_ctx.insert((auto_closeable_ty, view, checker))
            }
        };
        let decl = type_decl_in(db, *view, *owner);
        let Some(member) = decl.member(db, *index) else {
            continue;
        };
        let is_close_override = member.name.as_str() == "close"
            && !member.modifiers.contains(Modifiers::STATIC)
            && member.visibility != Visibility::Private
            && matches!(
                &member.kind,
                MemberDeclKind::Method { params, .. } if params.is_empty()
            );
        if !is_close_override {
            continue;
        }
        let Some(receiver_ty) = infer.expr_types.get(*receiver) else {
            continue;
        };
        if matches!(
            receiver_ty.kind(db),
            TypeKind::Error | TypeKind::Never | TypeKind::Unit | TypeKind::Primitive(_)
        ) || !checker.is_subtype(receiver_ty, *auto_closeable_ty)
        {
            continue;
        }
        let range = bwsm
            .source_map
            .member_name_in_body(&call_id)
            .filter(|name| name.end() >= dot.start())
            .map_or(dot, |name| rowan::TextRange::new(dot.start(), name.end()));
        sites.push(range);
    }
    sites.sort_by_key(|r| r.start());
    for at in sites {
        out.push(Diagnostic::new(kind, at));
    }
}

/// J32004, javac's `try` lint, off by default: a resource a
/// try-with-resources declares, other than `_`, that no expression refers
/// to, as javac's `Flow.AssignAnalyzer` finds it (`unrefdResources`). A
/// reference is a name that resolves to the resource's variable, in a later
/// resource's initializer or the block, a lambda's body or a class declared
/// there included; the statement's `catch` clauses and `finally` block are
/// outside the variable's scope (JLS 6.3), and the left side of a plain
/// `=`, which `visitAssign` doesn't scan, refers to nothing. The closes the
/// lowering adds have no source and count for nothing either (ADR-0534).
pub(crate) fn collect_unreferenced_resources<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    scopes: &BodyScopes<'db>,
    infer: &InferenceResult<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let kind = DiagnosticKind::UnusedTryResource;
    if !vlie_salsa::check_enabled(db, func.file(db), kind) {
        return;
    }
    vlie_runtime::counters::record_check(kind);
    let mut resources: Vec<BindingId<'db>> = bwsm
        .source_map
        .resource_close_targets()
        .filter_map(|close| match close {
            ResourceClose::Declared(binding) => Some(*binding),
            ResourceClose::Expression(_) => None,
        })
        .filter(|b| bwsm.body.bindings[*b].name.as_str() != "_")
        .collect();
    if resources.is_empty() {
        return;
    }
    // The references of one body to the locals of `func`, the body's own
    // or, for a class declared in it, captured ones.
    let referenced_in = |body: &BodyWithSourceMap<'db>,
                         infer: &InferenceResult<'db>,
                         assigned: &FxHashSet<ExprId<'db>>,
                         referenced: &mut FxHashSet<BindingId<'db>>| {
        let sourced = |e: ExprId<'db>| {
            !assigned.contains(&e) && body.source_map.expr_source(e).is_some_and(Option::is_some)
        };
        for (e, def) in infer.path_resolutions.iter() {
            if let DefKind::Local {
                body_owner,
                binding,
            } = &def.kind
                && *body_owner == func
                && sourced(e)
            {
                referenced.insert(*binding);
            }
        }
        for (e, expr) in body.body.exprs.iter() {
            if let Expr::LocalRef(binding) = expr
                && sourced(e)
            {
                referenced.insert(*binding);
            }
        }
    };
    let mut referenced: FxHashSet<BindingId<'db>> = FxHashSet::default();
    let assigned = plain_assign_targets(&bwsm.body);
    referenced_in(bwsm, infer, &assigned, &mut referenced);
    // A simple name resolves against the body's scopes whatever inference
    // made of the expression around it: a lambda passed to a generic call
    // that overload selection typed only speculatively keeps no resolution
    // of the names in its body. The scope index answers each name from its
    // own declarations, whatever the depth of the scope tree.
    for (e, expr) in bwsm.body.exprs.iter() {
        let Expr::Path(path) = expr else {
            continue;
        };
        if path.segments.len() != 1
            || assigned.contains(&e)
            || !bwsm.source_map.expr_source(e).is_some_and(Option::is_some)
        {
            continue;
        }
        referenced.extend(scopes.local_named(e, &path.segments[0]));
    }
    let classes = (0..bwsm.body.anonymous_classes.len())
        .map(|i| InnerClass::Anonymous(i as u32))
        .chain((0..bwsm.body.local_classes.len()).map(|i| InnerClass::Local(i as u32)));
    for class in classes {
        for method in inner_class_bodies(db, func, class) {
            let method_bwsm = function_body(db, method);
            let method_assigned = plain_assign_targets(&method_bwsm.body);
            referenced_in(
                &method_bwsm,
                &inference(db, method),
                &method_assigned,
                &mut referenced,
            );
        }
    }
    resources.retain(|b| !referenced.contains(b));
    resources.sort_by_key(|b| {
        bwsm.source_map
            .binding_name_range_in_body(*b)
            .map(|r| r.start())
    });
    for binding in resources {
        if let Some(at) = bwsm.source_map.binding_name_range_in_body(binding) {
            out.push(Diagnostic::with_args(
                kind,
                at,
                [bwsm.body.bindings[binding].name.clone()],
            ));
        }
    }
}

/// J21010: a try-with-resources resource that names a variable, as Java 9
/// allows, needs the variable final or effectively final (JLS 14.20.3), which
/// javac's flow analysis checks as it checks a capture. Only a local can be
/// effectively final, so a field has to be `final`.
/// The body source map records each such resource's expression with its
/// implicit close (ADR-0534).
pub(crate) fn collect_resource_variables<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    reassigned: &FxHashSet<BindingId<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    let mut resources: Vec<ExprId<'db>> = bwsm
        .source_map
        .resource_close_targets()
        .filter_map(|close| match close {
            ResourceClose::Expression(expr) => Some(*expr),
            ResourceClose::Declared(_) => None,
        })
        .collect();
    // In source order, so the diagnostics come out in a stable order.
    resources.sort_by_key(|e| expr_range(&bwsm.source_map, *e).map(|r| r.start()));
    let mut sites = None;
    for expr in resources {
        let resolution = infer
            .path_resolutions
            .get(expr)
            .or_else(|| infer.field_resolutions.get(expr))
            .map(|def| def.kind);
        let local = match (&bwsm.body.exprs[expr], resolution) {
            (Expr::LocalRef(binding), _) => Some((func, *binding)),
            (
                _,
                Some(DefKind::Local {
                    body_owner,
                    binding,
                }),
            ) => Some((body_owner, binding)),
            _ => None,
        };
        let name = match (local, resolution) {
            (Some((body_owner, binding)), _) if body_owner == func => (bwsm.body.bindings[binding]
                .is_mutable
                && !infer.is_final_binding(binding)
                && reassigned.contains(&binding))
            .then(|| bwsm.body.bindings[binding].name.clone()),
            (Some((body_owner, binding)), _) => {
                let owner_bwsm = function_body(db, body_owner);
                (owner_bwsm.body.bindings[binding].is_mutable
                    && !inference(db, body_owner).is_final_binding(binding)
                    && crate::effective_finality::reassigned_in_body(db, body_owner)
                        .contains(&binding))
                .then(|| owner_bwsm.body.bindings[binding].name.clone())
            }
            (None, Some(DefKind::Field(field))) => reassignable_field(db, func, field),
            _ => None,
        };
        let (Some(name), Some(range)) = (name, expr_range(&bwsm.source_map, expr)) else {
            continue;
        };
        let kind = DiagnosticKind::TryResourceNotEffectivelyFinal;
        let mut diagnostic = Diagnostic::with_args(kind, range, [name]);
        // javac reports a field access at its `.`.
        let sites = sites.get_or_insert_with(|| vlie_hir_queries::body_sites(db, func));
        if let Some(selection) = sites.java().member_selection_in_body(&expr) {
            diagnostic = diagnostic.with_reported_at(selection.start());
        }
        out.push(diagnostic);
    }
}

/// The target expressions of plain `=` assignments in `body`.
fn plain_assign_targets<'db>(body: &Body<'db>) -> FxHashSet<ExprId<'db>> {
    body.exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect()
}

/// The name of `field` when it isn't `final`.
fn reassignable_field<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    field: MemberId<'db>,
) -> Option<SmolStr> {
    let view = ClassViewKey::of_file(db, func.file(db));
    let member = type_decl_in(db, view, field.owner).member(db, field.index)?;
    (matches!(member.kind, MemberDeclKind::Field { .. })
        && !member.modifiers.contains(Modifiers::FINAL))
    .then(|| SmolStr::new(member.name.as_str()))
}
