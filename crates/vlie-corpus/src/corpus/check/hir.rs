// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_common::{Diagnostic, Language, SyntaxKind};

use super::report::{DiagnosticRecord, DiagnosticStage, FilePanic};
use super::structural::panic_to_string;
use crate::corpus::check_common::CorpusProject;

type FunctionSpec = (String, u32, u32);

pub(crate) struct HirCheckResult {
    pub(crate) panics: Vec<FilePanic>,
    /// Per-unit HIR lowering diagnostics: `(unit_name, records)`.
    pub(crate) diagnostics: Vec<(String, Vec<DiagnosticRecord>)>,
    pub(crate) function_count: usize,
    pub(crate) unexpected_missing: usize,
    pub(crate) arena_violations: usize,
    /// `(func_label, message)` pairs for HIR unexpected-missing failures.
    pub(crate) hir_unexpected_missing_failures: Vec<(String, String)>,
    /// `(func_label, message)` pairs for HIR arena violations.
    pub(crate) hir_arena_violation_failures: Vec<(String, String)>,
}

/// Run HIR checks for all units in a corpus project using a single shared `TestDb`.
///
/// All Kotlin units are registered first, then Java units, in document order.
/// This allows cross-unit name resolution and type inference to work for
/// multi-file bundles.
pub(crate) fn check_hir(project: &CorpusProject) -> HirCheckResult {
    let mut db = vlie_salsa::TestDb::new();
    let mut source_files: Vec<(
        String,
        vlie_salsa::SourceFile,
        vlie_common::FileId,
        Language,
    )> = Vec::new();

    for unit in &project.units {
        let (sf, file_id) = match unit.language {
            Language::Kotlin => db.add_kotlin(&unit.source),
            Language::Java => db.add_java(&unit.source),
            _ => continue,
        };
        source_files.push((unit.name.clone(), sf, file_id, unit.language));
    }
    db.seal_workspace();

    let mut all_diagnostics: Vec<(String, Vec<DiagnosticRecord>)> = Vec::new();
    let mut panics = Vec::new();
    let mut function_count = 0;
    let mut unexpected_missing = 0;
    let mut arena_violations = 0;
    let mut hir_unexpected_missing_failures = Vec::new();
    let mut hir_arena_violation_failures = Vec::new();

    for (unit_name, sf, file_id, language) in &source_files {
        let specs = match catch_salsa_panic(|| collect_function_specs(&db, *sf, *language)) {
            Ok(specs) => specs,
            Err(reason) => {
                panics.push(FilePanic {
                    path: project.path.clone(),
                    unit: unit_name.clone(),
                    stage: "hir",
                    reason,
                });
                continue;
            }
        };
        function_count += specs.len();
        let mut unit_diagnostics = Vec::new();

        for (label, top_idx, member_idx) in &specs {
            let item_loc = vlie_hir::ItemLoc::top_level(*top_idx);
            let func_label = format!("{unit_name}/{label}");
            match catch_salsa_panic(|| {
                let func = vlie_hir::FunctionLoc::of_member(&*db, *file_id, item_loc, *member_idx);
                let result = vlie_hir::function_body(&*db, func);
                let missing = count_unwrapped_hir_missing(&result.body, &result.source_map);
                let diags: Vec<Diagnostic> = result.source_map.diagnostics.clone();
                let violations = vlie_hir::validate_body(&result.body);
                (missing, diags, violations)
            }) {
                Ok((missing, diags, violations)) => {
                    if !violations.is_empty() {
                        arena_violations += violations.len();
                        hir_arena_violation_failures
                            .push((func_label.clone(), violations.join("; ")));
                    }
                    unit_diagnostics.extend(diags.iter().map(|diagnostic| {
                        DiagnosticRecord::from_diagnostic(diagnostic, DiagnosticStage::HirLowering)
                    }));
                    if missing > 0 {
                        unexpected_missing += missing;
                        hir_unexpected_missing_failures.push((
                            func_label,
                            format!(
                                "{missing} Expr::Missing node(s) not mapped to a CST ERROR node"
                            ),
                        ));
                    }
                }
                Err(reason) => {
                    panics.push(FilePanic {
                        path: project.path.clone(),
                        unit: func_label,
                        stage: "hir",
                        reason,
                    });
                }
            }
        }

        if !unit_diagnostics.is_empty() {
            all_diagnostics.push((unit_name.clone(), unit_diagnostics));
        }
    }

    HirCheckResult {
        panics,
        diagnostics: all_diagnostics,
        function_count,
        unexpected_missing,
        arena_violations,
        hir_unexpected_missing_failures,
        hir_arena_violation_failures,
    }
}

/// Runs a per-unit or per-function Salsa HIR step, isolating ordinary panics
/// while re-raising real Salsa cancellations (`REQ-3700`, `SPC-0800`).
///
/// The `TestDb` is owned exclusively by this project check and is read-only
/// after `seal_workspace`, so `AssertUnwindSafe` observes no partially mutated
/// shared state if a single unit unwinds.
fn catch_salsa_panic<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => Ok(value),
        Err(payload) => {
            if let Some(cancelled) = payload.downcast_ref::<vlie_salsa::Cancelled>()
                && !matches!(cancelled, vlie_salsa::Cancelled::PropagatedPanic)
            {
                std::panic::resume_unwind(payload);
            }
            Err(panic_to_string(&*payload))
        }
    }
}

fn collect_function_specs(
    db: &vlie_salsa::TestDb,
    sf: vlie_salsa::SourceFile,
    language: Language,
) -> Vec<FunctionSpec> {
    let item_tree = vlie_def::queries::item_tree(&**db, sf);
    let tree = item_tree.as_ref();
    let mut specs = Vec::new();

    for (top_idx, item) in tree.items.iter().enumerate() {
        match item {
            vlie_def::Item::Class(c) => {
                let class_name = c.name.as_ref().map(|n| n.as_str().to_string());
                for (member_idx, member) in c.members.iter().enumerate() {
                    let Some(name) = member.type_param_owner_name() else {
                        continue;
                    };
                    let label = match &class_name {
                        Some(cn) => format!("{cn}.{name}"),
                        None => name.to_string(),
                    };
                    specs.push((label, top_idx as u32, member_idx as u32));
                }
            }
            vlie_def::Item::Function(f) => {
                if matches!(language, Language::Kotlin) {
                    specs.push((f.name.as_str().to_string(), top_idx as u32, 0));
                }
            }
            vlie_def::Item::Property(_) => {}
            _ => {}
        }
    }

    specs
}

fn count_unwrapped_hir_missing(
    body: &vlie_hir::Body<'_>,
    source_map: &vlie_hir::BodySourceMap<'_>,
) -> usize {
    body.exprs
        .iter()
        .filter(|(id, expr)| {
            is_unwrapped_missing(
                expr,
                source_map.expr_map_back.get(*id).and_then(Option::as_ref),
            )
        })
        .count()
}

pub(crate) fn is_unwrapped_missing(
    expr: &vlie_hir::Expr<'_>,
    ptr: Option<&vlie_hir::CstPtr>,
) -> bool {
    matches!(expr, vlie_hir::Expr::Missing)
        && !matches!(ptr, Some(ptr) if ptr.kind == SyntaxKind::ERROR)
}

#[cfg(test)]
mod tests {
    use super::{catch_salsa_panic, check_hir, is_unwrapped_missing};
    use crate::corpus::check_common::{CorpusProject, SourceUnit};
    use vlie_common::{Language, SyntaxKind};

    fn ptr(kind: SyntaxKind) -> vlie_hir::CstPtr {
        vlie_hir::CstPtr::new(rowan::TextRange::new(0.into(), 1.into()), kind)
    }

    #[test]
    fn missing_mapped_to_error_is_tolerated() {
        let error = ptr(SyntaxKind::ERROR);
        assert!(!is_unwrapped_missing(
            &vlie_hir::Expr::Missing,
            Some(&error)
        ));
    }

    #[test]
    fn missing_without_source_is_a_failure() {
        assert!(is_unwrapped_missing(&vlie_hir::Expr::Missing, None));
    }

    #[test]
    fn missing_mapped_to_non_error_is_a_failure() {
        let expression = ptr(SyntaxKind::KT_NAME_EXPR);
        assert!(is_unwrapped_missing(
            &vlie_hir::Expr::Missing,
            Some(&expression)
        ));
    }

    #[test]
    fn catch_salsa_panic_isolates_unit_panic_and_propagates_cancellation() {
        let mut panics = Vec::new();
        let mut completed = Vec::new();
        for (idx, name) in ["First.java", "Second.java"].into_iter().enumerate() {
            match catch_salsa_panic(|| {
                if idx == 0 {
                    panic!("parse boom");
                }
                name
            }) {
                Ok(done) => completed.push(done),
                Err(reason) => panics.push((name, reason)),
            }
        }
        assert_eq!(panics, [("First.java", "parse boom".to_string())]);
        assert_eq!(completed, ["Second.java"]);

        let cancelled = std::panic::catch_unwind(|| {
            let _ = catch_salsa_panic(|| -> () {
                std::panic::resume_unwind(Box::new(vlie_salsa::Cancelled::PendingWrite));
            });
        });
        assert!(cancelled.unwrap_err().is::<vlie_salsa::Cancelled>());
    }

    #[test]
    fn primitive_in_value_position_maps_missing_to_cst_error() {
        let mut db = vlie_salsa::TestDb::new();
        let (sf, file_id) = db.add_java("class C { void m() { Object c = int; } }");
        db.seal_workspace();
        let specs = super::collect_function_specs(&db, sf, Language::Java);
        assert_eq!(specs.len(), 1);
        let (_, top_idx, member_idx) = specs[0];
        let func = vlie_hir::FunctionLoc::of_member(
            &*db,
            file_id,
            vlie_hir::ItemLoc::top_level(top_idx),
            member_idx,
        );
        let result = vlie_hir::function_body(&*db, func);
        let missing_ptrs: Vec<_> = result
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, vlie_hir::Expr::Missing))
            .map(|(id, _)| {
                result
                    .source_map
                    .expr_map_back
                    .get(id)
                    .and_then(Option::as_ref)
            })
            .collect();
        assert_eq!(missing_ptrs.len(), 1);
        assert_eq!(missing_ptrs[0].map(|p| p.kind), Some(SyntaxKind::ERROR));
    }

    #[test]
    fn java_recovery_forms_produce_no_unexpected_hir_missing() {
        let cases = [
            (
                "AnnotatedClassExpr.java",
                "class C { static void m() { Object o = @A int.class; o = @A int[].class; o = int @A [].class; o = int[] @A [].class; o = C @A [].class; o = @A C.class; } }",
                1,
            ),
            (
                "StaticFields.java",
                "class C { static int f; static int f() { return @A C.f; } public static void m() { int a = @A C.f; } }",
                2,
            ),
            (
                "MethodRefIntNew.java",
                "class C { void m() { Object s = consume(int::new); } }",
                1,
            ),
            (
                "UnnamedErrors.java",
                "class C { void m(Object o) { if (o instanceof _) {} if (o instanceof _(int x)) {} switch (o) { case _: default: } for (String s : _) {} } }",
                1,
            ),
            (
                "ParserRecovery.java",
                "class C { void t1(int e) { int i = switch (e) { case any; }; } void t2(int e) { switch (e) { case any; } } }",
                2,
            ),
        ];
        for (name, src, expected_functions) in cases {
            let project = CorpusProject {
                path: format!("java/{name}"),
                language: Language::Java,
                units: vec![SourceUnit {
                    name: name.to_string(),
                    source: src.to_string(),
                    language: Language::Java,
                }],
                skipped_reason: None,
            };
            let result = check_hir(&project);
            assert_eq!(
                result.function_count, expected_functions,
                "{name}: expected {expected_functions} lowered functions"
            );
            assert!(
                result.panics.is_empty(),
                "{name}: panics {:?}",
                result.panics
            );
            assert_eq!(
                result.unexpected_missing, 0,
                "{name}: {:?}",
                result.hir_unexpected_missing_failures
            );
            assert_eq!(
                result.arena_violations, 0,
                "{name}: {:?}",
                result.hir_arena_violation_failures
            );
        }
    }
}
