// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java switch exhaustiveness diagnostics and Kotlin `when` coverage.
//!
//! Java diagnostic coverage uses the HIR patterns and inferred types of
//! `Expr::Match`. Kotlin tests `when` conditions against its subject domain.

mod java;

use rustc_hash::FxHashSet;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_hir::{
    Body, BodySourceMap, BodyWithSourceMap, Expr, ExprId, FunctionLoc, InferenceResult, MatchArm,
};
use vlie_resolve::import_map::file_import_map;
use vlie_salsa::Db;

/// What inference decides about the switches of a Java body for its graph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwitchCoverage<'db> {
    /// The switches that must be exhaustive, and so complete normally only
    /// through their arms (JLS 14.11.1.1, 14.22): every switch expression, and
    /// each enhanced switch statement (JLS 14.11.2). It doesn't tell whether
    /// one is exhaustive.
    pub expected_exhaustive: FxHashSet<ExprId<'db>>,
    /// The switch expressions of colon-form groups known to leave a value of
    /// their selector without a case. Running out of the last group leaves
    /// nothing assigned to the code after such a switch: javac's
    /// `Flow.AssignAnalyzer` takes that path as dead.
    pub uncovered_groups: FxHashSet<ExprId<'db>>,
}

impl<'db> SwitchCoverage<'db> {
    /// The switches of `func`'s body `bwsm`, with its inference result.
    pub fn of_body(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &BodyWithSourceMap<'db>,
        infer: &InferenceResult<'db>,
    ) -> Self {
        Self {
            expected_exhaustive: infer.java_exhaustive_switches().iter().copied().collect(),
            uncovered_groups: uncovered_groups(db, func, bwsm, infer),
        }
    }
}

/// See [`SwitchCoverage::uncovered_groups`].
pub(crate) fn uncovered_groups<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
) -> FxHashSet<ExprId<'db>> {
    let mut groups = group_switch_expressions(bwsm).peekable();
    if groups.peek().is_none() {
        return FxHashSet::default();
    }
    let Some(file) = db.lookup_file(func.file(db)) else {
        return FxHashSet::default();
    };
    let fim = file_import_map(db, file);
    let coverage = java::Coverage::new(db, func, &fim, &bwsm.body, infer, file.file_id(db));
    groups
        .filter(|&(_, scrutinee, arms)| leaves_a_value(db, &coverage, infer, scrutinee, arms))
        .map(|(switch, ..)| switch)
        .collect()
}

/// The switch expressions of `bwsm` whose last arm is a colon-form group,
/// each with its selector and arms.
pub(crate) fn group_switch_expressions<'a, 'db>(
    bwsm: &'a BodyWithSourceMap<'db>,
) -> impl Iterator<Item = (ExprId<'db>, ExprId<'db>, &'a [MatchArm<'db>])> {
    // The block of a group is made for it and so has no source of its own.
    let is_group = |arm: &MatchArm<'db>| {
        !bwsm
            .source_map
            .expr_source(arm.body)
            .is_some_and(Option::is_some)
    };
    bwsm.body
        .exprs
        .iter()
        .filter_map(move |(id, expr)| match expr {
            Expr::Match {
                scrutinee,
                arms,
                is_expression: true,
            } if arms.last().is_some_and(is_group) => Some((id, *scrutinee, arms.as_ref())),
            _ => None,
        })
}

/// Whether `arms` are known to miss a value of the selector `scrutinee`. A
/// selector or a label that didn't resolve leaves it unknown.
fn leaves_a_value<'db>(
    db: &'db dyn Db,
    coverage: &java::Coverage<'_, 'db>,
    infer: &InferenceResult<'db>,
    scrutinee: ExprId<'db>,
    arms: &[MatchArm<'db>],
) -> bool {
    infer
        .expr_types
        .get(scrutinee)
        .is_some_and(|ty| coverage.covers(ty.capture_upper_bound(db), arms) == Some(false))
}

/// Emit `J22001` and `J22002` for Java switches with a known uncovered
/// selector value.
pub(crate) fn collect_exhaustiveness<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    infer: &InferenceResult<'db>,
    expected_exhaustive: &FxHashSet<ExprId<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return;
    };
    let fim = file_import_map(db, file);
    let coverage = java::Coverage::new(db, func, &fim, body, infer, file.file_id(db));
    for (expr_id, expr) in body.exprs.iter() {
        let Expr::Match {
            scrutinee,
            arms,
            is_expression,
        } = expr
        else {
            continue;
        };
        let kind = if *is_expression {
            DiagnosticKind::NonExhaustiveSwitchExpression
        } else if expected_exhaustive.contains(&expr_id) {
            DiagnosticKind::NonExhaustiveSwitchStatement
        } else {
            // Legacy constant switch statements need not be exhaustive.
            continue;
        };
        if !leaves_a_value(db, &coverage, infer, *scrutinee, arms) {
            continue;
        }
        if let Some(ptr) = source_map.expr_source(expr_id).and_then(|p| p.as_ref()) {
            out.push(Diagnostic::new(kind, ptr.range_in_body()));
        }
    }
}

/// The Java switches that must be exhaustive, and so complete normally only
/// through their arms (JLS 14.11.1.1, 14.22): every switch expression, and an
/// enhanced switch statement (JLS 14.11.2), which has a pattern or `null`
/// label or a selector type that is none of `char`, `byte`, `short`, `int`,
/// their boxes, `String` and an enum.
///
/// A selector whose type didn't resolve makes no switch enhanced, because a
/// statement taken as exhaustive loses its edge past the arms and a guess
/// there reports the code after it as unreachable. `view` is the class view
/// of the body's compilation, which reads a library selector class
/// (ADR-0620).
pub(crate) use vlie_infer::flow_match::{base_type_id, has_default_pat, has_pattern_or_null_label};
