// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The unused-local and dead-store diagnostics flow analysis reads off
//! liveness: Java's J50002 and J50003 (SPC-1850) and Kotlin's K29001–K29004
//! (SPC-1929), each off by default.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BindingId, Body, BodySourceMap, BodyWithSourceMap, Expr, ExprId, FunctionLoc, Pat, Stmt,
};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use crate::Cfg;
use crate::flow::{expr_range, is_kotlin_file};

/// The Java liveness diagnostics: a local nothing reads, and a write nothing
/// reads.
const JAVA_LIVENESS: &[DiagnosticKind] = &[
    DiagnosticKind::UnusedLocalVariable,
    DiagnosticKind::DeadStore,
];

/// The Kotlin liveness diagnostics, as kotlinc's `-Wextra` tells their
/// conditions apart.
const KOTLIN_LIVENESS: &[DiagnosticKind] = &[
    DiagnosticKind::KUnusedVariable,
    DiagnosticKind::KVariableNeverRead,
    DiagnosticKind::KAssignedValueIsNeverRead,
    DiagnosticKind::KVariableInitializerIsRedundant,
];

/// J50002, J50003 and K29001–K29004: the locals liveness finds no read of,
/// and the writes it finds no read observes, over the body's graph `cfg` and
/// its lambdas'. Each diagnostic is configurable, and liveness doesn't run
/// when configuration turns every one of the language's off (REQ-3915,
/// REQ-8587).
pub(crate) fn collect<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    cfg: &Cfg<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let is_kotlin = is_kotlin_file(db, func);
    let codes = if is_kotlin {
        KOTLIN_LIVENESS
    } else {
        JAVA_LIVENESS
    };
    let enabled: Vec<DiagnosticKind> = codes
        .iter()
        .copied()
        .filter(|&kind| vlie_salsa::check_enabled(db, func.file(db), kind))
        .collect();
    if enabled.is_empty() {
        return;
    }
    for &kind in &enabled {
        vlie_runtime::counters::record_check(kind);
    }
    let on = |kind: DiagnosticKind| enabled.contains(&kind);
    let declarations: &[SyntaxKind] = if is_kotlin {
        &[
            SyntaxKind::KT_PROPERTY_DECL,
            SyntaxKind::KT_DESTRUCTURING_COMPONENT,
        ]
    } else {
        &[SyntaxKind::DECLARATOR, SyntaxKind::LOCAL_VAR_DECL]
    };
    let declared = plain_local_declarations(&bwsm.body, &bwsm.source_map, declarations);
    if declared.is_empty() {
        return;
    }
    let result = crate::liveness(cfg, |binding| {
        let name = &bwsm.body.bindings[binding].name;
        // `_` names a value nobody reads, and Java code marks one with a
        // leading underscore too; kotlinc reports every other name.
        let ignored = if is_kotlin {
            name == "_"
        } else {
            name.starts_with('_')
        };
        declared.contains(&binding)
            && !ignored
            && !bwsm.scopes.is_try_resource(binding)
            && !bwsm.source_map.may_capture_name(name)
    });
    let source_map = &bwsm.source_map;
    let name_of = |binding: BindingId<'db>| bwsm.body.bindings[binding].name.clone();
    let mut report = |kind: DiagnosticKind, range: Option<TextRange>, binding| {
        if on(kind)
            && let Some(range) = range
        {
            out.push(Diagnostic::with_args(kind, range, [name_of(binding)]));
        }
    };
    for unread in &result.unread_locals {
        let name_range = source_map.binding_name_range_in_body(unread.binding);
        if !is_kotlin {
            report(
                DiagnosticKind::UnusedLocalVariable,
                name_range,
                unread.binding,
            );
        } else if unread.assignments.is_empty() {
            report(DiagnosticKind::KUnusedVariable, name_range, unread.binding);
        } else {
            report(
                DiagnosticKind::KVariableNeverRead,
                name_range,
                unread.binding,
            );
            for &write in &unread.assignments {
                let range = write_site(&bwsm.body, source_map, write);
                report(
                    DiagnosticKind::KAssignedValueIsNeverRead,
                    range,
                    unread.binding,
                );
            }
        }
    }
    for store in &result.dead_stores {
        let kind = match (is_kotlin, store.initializer) {
            (false, _) => DiagnosticKind::DeadStore,
            (true, true) => DiagnosticKind::KVariableInitializerIsRedundant,
            (true, false) => DiagnosticKind::KAssignedValueIsNeverRead,
        };
        let range = if store.initializer {
            expr_range(source_map, store.write_expr).filter(|range| !range.is_empty())
        } else {
            write_site(&bwsm.body, source_map, store.write_expr)
        };
        report(kind, range, store.binding);
    }
}

/// The locals a plain local variable declaration declares, one name each,
/// with no delegate, where `kinds` are the syntax kinds of such a
/// declaration: a Java local variable declarator, or a Kotlin local
/// `val`/`var` or destructuring component, a `for` loop's included. A
/// parameter, a catch parameter, a loop's single variable, a pattern's
/// binding, a local function and a synthetic local are no such local.
fn plain_local_declarations<'db>(
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    kinds: &[SyntaxKind],
) -> FxHashSet<BindingId<'db>> {
    body.stmts
        .iter()
        .filter_map(|(id, stmt)| match stmt {
            Stmt::Let {
                pat,
                delegate: None,
                ..
            } => match &body.pats[*pat] {
                Pat::Bind {
                    binding,
                    subpat: None,
                } => source_map
                    .stmt_source(id)
                    .and_then(|ptr| ptr.as_ref())
                    .filter(|ptr| kinds.contains(&ptr.kind()))
                    .map(|_| *binding),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Where a finding about the write `write` is reported: an assignment's,
/// increment's or compound assignment's target, as kotlinc reports
/// `ASSIGNED_VALUE_IS_NEVER_READ`, or a declaration's initializer.
fn write_site<'db>(
    body: &Body<'db>,
    source_map: &BodySourceMap<'db>,
    write: ExprId<'db>,
) -> Option<TextRange> {
    let site = match &body.exprs[write] {
        Expr::Assign { target, .. }
        | Expr::CompoundAssign { target, .. }
        | Expr::PreIncrement { target }
        | Expr::PreDecrement { target }
        | Expr::PostIncrement { target }
        | Expr::PostDecrement { target } => *target,
        _ => write,
    };
    expr_range(source_map, site).filter(|range| !range.is_empty())
}
