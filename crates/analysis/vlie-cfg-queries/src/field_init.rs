// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Blank `final` field initialization (JLS 8.3.1.2, 16.9).
//!
//! Each Java class's static initialization, and each of its constructors, or
//! its default constructor when it declares none, and each constructor a
//! plugin adds that names the fields it assigns, is lowered as one body in
//! which every blank `final` field of that kind is a local declared without a
//! value (`vlie_hir_queries::JavaFieldInitLowering`). The ordinary engine then decides
//! every rule a field shares with a local: a read before it is assigned, a
//! second assignment, and whether it is assigned when the initialization
//! completes. Only the field bindings are reported here; the locals of a
//! constructor's body are checked by the constructor's own flow analysis.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{FieldInit, FieldInitBody, FunctionLoc, JavaFieldInitLowering};
use vlie_item_tree::{Item, MemberItem};
use vlie_salsa::{Db, SourceFile};

use crate::{FinalViolation, SwitchCoverage, definite_assignment, final_write_violations};

/// The field-initialization diagnostics of every class of a Java `file`,
/// member classes at any depth included, without repeats: a read in an
/// initializer block is checked once for each constructor, and reported once.
pub(crate) fn java_field_init_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    let Some(lowering) = JavaFieldInitLowering::new(db, file) else {
        return Vec::new();
    };
    let declarations = vlie_extension_declarations::extensions::java_declarations(db, file);
    let mut classes: Vec<(vlie_declaration_types::ItemLoc, &vlie_item_tree::ClassItem)> =
        declarations
            .tree
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                Item::Class(class) => Some((
                    vlie_declaration_types::ItemLoc::top_level(index as u32),
                    &**class,
                )),
                _ => None,
            })
            .collect();
    let mut out: Vec<Diagnostic> = Vec::new();
    let mut seen: FxHashSet<(&'static str, rowan::TextRange)> = FxHashSet::default();
    while let Some((item_loc, class)) = classes.pop() {
        for (index, member) in class.members.iter().enumerate() {
            if let MemberItem::Nested(inner) = member {
                classes.push((item_loc.clone().nested(index as u32), inner));
            }
        }
        let default_constructor =
            vlie_extension_declarations::extensions::has_default_constructor(db, file, &item_loc);
        let mut kinds = vec![FieldInit::Static];
        if default_constructor {
            kinds.push(FieldInit::DefaultConstructor);
        }
        // The constructors the source declares, then each one a plugin adds
        // and names the fields of (ADR-0694).
        kinds.extend(
            class
                .members
                .iter()
                .enumerate()
                .filter(|(i, m)| {
                    matches!(m, MemberItem::Constructor(_))
                        && declarations.synthetic(&item_loc, *i as u32).is_none()
                })
                .map(|(i, _)| FieldInit::Constructor(i as u32)),
        );
        kinds.extend(
            declarations
                .synthetic_members()
                .iter()
                .filter(|s| s.class == item_loc && s.constructor_init.is_some())
                .map(|s| FieldInit::PluginConstructor(s.member_index)),
        );
        let loc = FunctionLoc::of_member(db, file.file_id(db), item_loc, 0);
        for kind in kinds {
            let Some(init) = lowering.lower(loc, kind) else {
                continue;
            };
            for d in check(db, loc, &init, kind) {
                if seen.insert((d.kind.code(), d.range)) {
                    out.push(d);
                }
            }
        }
    }
    // Local and anonymous classes initialize their blank `final` fields by
    // the same rules (JLS 8.3.1.2, 15.9.5).
    for (scope, kind, init) in lowering.local_class_inits() {
        for d in check(db, scope, &init, kind) {
            if seen.insert((d.kind.code(), d.range)) {
                out.push(d);
            }
        }
    }
    out
}

/// The switches in the synthetic field-initialization arena `bwsm` that must
/// be exhaustive (JLS 14.11.1.1, 14.11.2, 14.22): every switch expression,
/// every switch statement with a pattern or `null` label, and every switch
/// statement whose corresponding original body's inferred selector type makes
/// it enhanced. Matching by source range and syntax kind keeps synthetic
/// `ExprId`s separate from the original bodies' arenas. The synthetic body's
/// source map keeps file coordinates because it combines several declarations;
/// ordinary body maps use declaration-relative coordinates. Both switch
/// coverage queries therefore look up the synthetic file range with the
/// original body's current base.
fn synthetic_expected_exhaustive<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
) -> FxHashSet<vlie_hir_queries::ExprId<'db>> {
    let mut exhaustive = FxHashSet::default();
    let mut pending: Vec<(vlie_hir_queries::ExprId<'db>, vlie_hir_queries::CstPtr)> = Vec::new();
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        let vlie_hir_queries::Expr::Match {
            arms,
            is_expression,
            ..
        } = expr
        else {
            continue;
        };
        if *is_expression
            || arms
                .iter()
                .any(|a| crate::exhaustiveness::has_pattern_or_null_label(&bwsm.body, a.pat))
        {
            exhaustive.insert(expr_id);
        } else if let Some(Some(ptr)) = bwsm.source_map.expr_source(expr_id) {
            pending.push((expr_id, ptr.clone()));
        }
    }
    if pending.is_empty() {
        return exhaustive;
    }
    let origins = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .chain(vlie_hir_queries::file_field_initializers(db, sf));
    for orig_func in origins {
        if pending.is_empty() {
            break;
        }
        let orig_bwsm = vlie_hir_queries::function_body(db, orig_func);
        let orig_base = vlie_hir_queries::body_base_offset(db, orig_func);
        pending.retain(|(synth_id, ptr)| {
            let Some(orig_expr) = orig_bwsm.source_map.expr_for_file_range(
                ptr.file_range(rowan::TextSize::default()),
                ptr.kind(),
                orig_base,
            ) else {
                return true;
            };
            if vlie_name_resolution::ResolutionFacts::switch_is_enhanced(
                &vlie_inference_bodies::InferredFacts,
                db,
                orig_func,
                orig_expr,
            ) {
                exhaustive.insert(*synth_id);
            }
            false
        });
    }
    exhaustive
}

/// The switch expressions in `bwsm` whose original in a body of `sf` is one
/// of its [`SwitchCoverage::uncovered_groups`], matched as
/// [`synthetic_expected_exhaustive`] matches a switch statement.
fn synthetic_uncovered_groups<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
) -> FxHashSet<vlie_hir_queries::ExprId<'db>> {
    let mut pending: Vec<_> = crate::exhaustiveness::group_switch_expressions(bwsm)
        .filter_map(|(switch, ..)| {
            let ptr = bwsm.source_map.expr_source(switch)?.clone()?;
            Some((switch, ptr))
        })
        .collect();
    if pending.is_empty() {
        return FxHashSet::default();
    }
    let mut uncovered = FxHashSet::default();
    let origins = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .chain(vlie_hir_queries::file_field_initializers(db, sf));
    for origin in origins {
        if pending.is_empty() {
            break;
        }
        let body = vlie_hir_queries::function_body(db, origin);
        let body_base = vlie_hir_queries::body_base_offset(db, origin);
        let original_expr = |ptr: &vlie_hir_queries::CstPtr| {
            body.source_map.expr_for_file_range(
                ptr.file_range(rowan::TextSize::default()),
                ptr.kind(),
                body_base,
            )
        };
        if !pending.iter().any(|(_, ptr)| original_expr(ptr).is_some()) {
            continue;
        }
        let infer = vlie_inference_bodies::inference(db, origin);
        let of_origin = crate::exhaustiveness::uncovered_groups(db, origin, &body, &infer);
        pending.retain(|(switch, ptr)| {
            let Some(original) = original_expr(ptr) else {
                return true;
            };
            if of_origin.contains(&original) {
                uncovered.insert(*switch);
            }
            false
        });
    }
    uncovered
}

fn check<'db>(
    db: &'db dyn Db,
    loc: FunctionLoc<'db>,
    init: &FieldInitBody<'db>,
    kind: FieldInit,
) -> Vec<Diagnostic> {
    let bwsm = &init.body;
    let Some(sf) = db.lookup_file(loc.file(db)) else {
        return Vec::new();
    };
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let switches = SwitchCoverage {
        expected_exhaustive: synthetic_expected_exhaustive(db, sf, bwsm),
        uncovered_groups: synthetic_uncovered_groups(db, sf, bwsm),
    };
    let is_enhanced = |switch| switches.expected_exhaustive.contains(&switch);
    let facts = vlie_name_resolution::SwitchFacts::new(loc, &is_enhanced);
    // A constant condition folds here as in a method body (JLS 15.29, 16):
    // `while (ON) { x = 1; break; }` assigns `x` on every exit.
    let constants = vlie_name_resolution::constant::constants_of_file_positioned_body_with(
        db,
        loc,
        bwsm,
        vlie_hir_queries::body_base_offset(db, loc),
        &facts,
    );
    let scopes =
        vlie_name_resolution::completion::scopes_in_force(db, &fim, loc, bwsm, &is_enhanced);
    let cfg = crate::cfg(&bwsm.body, &scopes, &constants, &switches);
    let mut fields: FxHashMap<vlie_hir_queries::BindingId<'db>, rowan::TextRange> =
        FxHashMap::default();
    for &(b, r) in &init.fields {
        fields.entry(b).or_insert(r);
    }
    let name = |b: vlie_hir_queries::BindingId<'_>| bwsm.body.bindings[b].name.clone();
    // A delegated constructor's assignments report at its invocation.
    let range = |e| {
        bwsm.source_map
            .expr_source(e)
            .and_then(|p| p.as_ref())
            .or_else(|| bwsm.source_map.report_site(&e))
            .map(|p| p.range_in_body())
    };
    let mut out = Vec::new();

    for err in definite_assignment(&cfg).errors {
        // A field read in the early construction context is J24002's, as
        // javac reports `cant.ref.before.ctor.called` there and no flow error.
        if fields.contains_key(&err.binding)
            && let Some(r) = range(err.use_expr)
            && !init.early.is_some_and(|early| early.contains_range(r))
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::VariableMightNotBeInitialized,
                r,
                [name(err.binding)],
            ));
        }
    }

    for w in final_write_violations(&cfg, |b| fields.contains_key(&b)) {
        let code = match w.violation {
            FinalViolation::MightAlreadyBeAssigned => {
                DiagnosticKind::FinalVariableMightAlreadyBeAssigned
            }
            FinalViolation::AssignedInLoop => DiagnosticKind::FinalVariableAssignedInLoop,
            FinalViolation::Param | FinalViolation::Initialized => continue,
        };
        if let Some(r) = range(w.write_expr) {
            out.push(Diagnostic::with_args(code, r, [name(w.binding)]));
        }
    }

    if !init.delegates {
        let candidates: Vec<_> = init.fields.iter().map(|(b, _)| *b).collect();
        // A compact constructor assigns each component its body leaves alone,
        // so only one it assigns on some paths is reported.
        let unassigned = if init.compact {
            vlie_cfg_model::definite_assignment::partly_assigned_at_normal_completion(
                &cfg,
                &candidates,
            )
        } else {
            vlie_cfg_model::definite_assignment::unassigned_at_normal_completion(&cfg, &candidates)
        };
        for b in unassigned {
            let declared = fields.get(&b).copied();
            let (code, at) = match kind {
                FieldInit::Constructor(_) | FieldInit::PluginConstructor(_) => {
                    (DiagnosticKind::VariableMightNotBeInitialized, init.end)
                }
                FieldInit::DefaultConstructor => (
                    DiagnosticKind::FinalFieldNotInitializedInDefaultConstructor,
                    declared,
                ),
                FieldInit::Static => (DiagnosticKind::VariableMightNotBeInitialized, declared),
            };
            if let Some(r) = at {
                out.push(Diagnostic::with_args(code, r, [name(b)]));
            }
        }
    }
    out
}
