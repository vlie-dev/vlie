// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{ContentHash, FileId, Language};
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile, VlieDatabase, Workspace};
use vlie_syntax_kind::SyntaxKind;

use super::report::{DiagnosticRecord, DiagnosticStage, FilePanic};
use super::structural::panic_to_string;
use crate::corpus::check_common::{CorpusProject, SourceUnit};

/// A function to lower: its label, its item and its index among the members.
type FunctionSpec = (String, vlie_hir_queries::ItemLoc, u32);

pub(crate) struct HirCheckResult {
    pub(crate) panics: Vec<FilePanic>,
    /// Per-unit HIR lowering diagnostics: `(unit_name, records)`.
    pub(crate) diagnostics: Vec<(String, Vec<DiagnosticRecord>)>,
    pub(crate) function_count: usize,
    pub(crate) unexpected_missing: usize,
    pub(crate) arena_violations: usize,
    /// `(unit_name, message)` pairs for HIR unexpected-missing failures.
    pub(crate) hir_unexpected_missing_failures: Vec<(String, String)>,
    /// `(unit_name, message)` pairs for HIR arena violations.
    pub(crate) hir_arena_violation_failures: Vec<(String, String)>,
}

/// Register the source units of a project in document order on an empty
/// production database, with one synthetic source root and unique paths.
fn project_database(units: &[SourceUnit]) -> (VlieDatabase, Vec<(&SourceUnit, SourceFile)>) {
    let mut db = VlieDatabase::new();
    let mut source_files = Vec::new();
    for unit in units {
        let ext = match unit.language {
            Language::Kotlin => "kt",
            Language::Java => "java",
            _ => continue,
        };
        let index = source_files.len();
        let file_id = FileId::new(index as u32);
        let file = SourceFile::new(
            &db,
            file_id,
            unit.source.as_str().into(),
            ContentHash::of(&unit.source),
            unit.language,
            format!("src/File{index}.{ext}").into(),
        );
        db.insert_file(file_id, file);
        source_files.push((unit, file));
    }
    let workspace = Workspace::new(
        &db,
        source_files
            .iter()
            .map(|(_, file)| file.file_id(&db))
            .collect(),
    );
    db.set_workspace(workspace);
    db.set_availability(AvailabilityLevel::FullSemantic);
    (db, source_files)
}

/// Run HIR checks for all units in a corpus project using a shared database.
///
/// Every Java and Kotlin unit is registered first, in document order.
/// This allows cross-unit name resolution and type inference to work for
/// multi-file bundles.
pub(crate) fn check_hir(project: &CorpusProject) -> HirCheckResult {
    let (db, source_files) = project_database(&project.units);

    let mut all_diagnostics: Vec<(String, Vec<DiagnosticRecord>)> = Vec::new();
    let mut panics = Vec::new();
    let mut function_count = 0;
    let mut unexpected_missing = 0;
    let mut arena_violations = 0;
    let mut hir_unexpected_missing_failures = Vec::new();
    let mut hir_arena_violation_failures = Vec::new();

    for (unit, sf) in source_files {
        let unit_name = &unit.name;
        let file_id = sf.file_id(&db);
        let specs = match catch_salsa_panic(|| collect_function_specs(&db, sf, unit.language)) {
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

        for (label, item_loc, member_idx) in specs {
            match catch_salsa_panic(|| {
                let func =
                    vlie_hir_queries::FunctionLoc::of_member(&db, file_id, item_loc, member_idx);
                let result = vlie_hir_queries::function_body(&db, func);
                let missing = count_unwrapped_hir_missing(&result.body, &result.source_map);
                let diags: Vec<Diagnostic> = result
                    .source_map
                    .diagnostics_at(vlie_hir_queries::body_base_offset(&db, func))
                    .collect();
                let violations = vlie_hir_queries::validate_body(&result.body);
                (missing, diags, violations)
            }) {
                Ok((missing, diags, violations)) => {
                    if !violations.is_empty() {
                        arena_violations += violations.len();
                        hir_arena_violation_failures.push((
                            unit_name.clone(),
                            format!("{label}: {}", violations.join("; ")),
                        ));
                    }
                    unit_diagnostics.extend(diags.iter().map(|diagnostic| {
                        DiagnosticRecord::from_diagnostic(diagnostic, DiagnosticStage::HirLowering)
                    }));
                    if missing > 0 {
                        unexpected_missing += missing;
                        hir_unexpected_missing_failures.push((
                            unit_name.clone(),
                            format!(
                                "{label}: {missing} Expr::Missing node(s) not mapped to a CST \
                                 ERROR node"
                            ),
                        ));
                    }
                }
                Err(reason) => {
                    panics.push(FilePanic {
                        path: project.path.clone(),
                        unit: format!("{unit_name}/{label}"),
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
/// The database is owned exclusively by this project check and is read-only
/// after creating the workspace, so `AssertUnwindSafe` observes no partially
/// mutated shared state if a single unit unwinds.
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

/// Every method and constructor of every class of the file, nested ones
/// included, and every top-level Kotlin function, in document order.
fn collect_function_specs(db: &dyn Db, sf: SourceFile, language: Language) -> Vec<FunctionSpec> {
    let mut specs = Vec::new();
    for (index, item) in vlie_item_tree::queries::item_tree(db, sf)
        .items
        .iter()
        .enumerate()
    {
        let item_loc = vlie_hir_queries::ItemLoc::top_level(index as u32);
        match item {
            vlie_item_tree::Item::Class(class) => {
                collect_class_specs(class, "", &item_loc, &mut specs);
            }
            vlie_item_tree::Item::Function(f) if language == Language::Kotlin => {
                specs.push((f.name.as_str().to_string(), item_loc, 0));
            }
            _ => {}
        }
    }
    specs
}

/// Adds the functions of `class`, which `outer` (empty, or ending in `.`)
/// qualifies in their labels.
fn collect_class_specs(
    class: &vlie_item_tree::ClassItem,
    outer: &str,
    item_loc: &vlie_hir_queries::ItemLoc,
    specs: &mut Vec<FunctionSpec>,
) {
    let qualifier = match &class.name {
        Some(name) => format!("{outer}{}.", name.as_str()),
        None => outer.to_string(),
    };
    for (index, member) in class.members.iter().enumerate() {
        let index = index as u32;
        if let vlie_item_tree::MemberItem::Nested(nested) = member {
            let nested_loc = item_loc.clone().nested(index);
            collect_class_specs(nested, &qualifier, &nested_loc, specs);
        } else if let Some(name) = member.type_param_owner_name() {
            specs.push((format!("{qualifier}{name}"), item_loc.clone(), index));
        }
    }
}

fn count_unwrapped_hir_missing(
    body: &vlie_hir_queries::Body<'_>,
    source_map: &vlie_hir_queries::BodySourceMap<'_>,
) -> usize {
    body.exprs
        .iter()
        .filter(|(id, expr)| {
            is_unwrapped_missing(expr, source_map.expr_source(*id).and_then(Option::as_ref))
        })
        .count()
}

pub(crate) fn is_unwrapped_missing(
    expr: &vlie_hir_queries::Expr<'_>,
    ptr: Option<&vlie_hir_queries::CstPtr>,
) -> bool {
    matches!(expr, vlie_hir_queries::Expr::Missing)
        && !matches!(ptr, Some(ptr) if ptr.kind() == SyntaxKind::ERROR)
}

#[cfg(test)]
mod tests {
    use super::{catch_salsa_panic, check_hir, is_unwrapped_missing, project_database};
    use crate::corpus::check_common::{CorpusProject, SourceUnit};
    use vlie_core::Language;
    use vlie_salsa::Db as _;
    use vlie_syntax_kind::SyntaxKind;

    fn ptr(kind: SyntaxKind) -> vlie_hir_queries::CstPtr {
        vlie_hir_queries::CstPtr::from_file_range(
            text_size::TextRange::new(0.into(), 1.into()),
            kind,
            0.into(),
        )
    }

    #[test]
    fn missing_mapped_to_error_is_tolerated() {
        let error = ptr(SyntaxKind::ERROR);
        assert!(!is_unwrapped_missing(
            &vlie_hir_queries::Expr::Missing,
            Some(&error)
        ));
    }

    #[test]
    fn missing_without_source_is_a_failure() {
        assert!(is_unwrapped_missing(&vlie_hir_queries::Expr::Missing, None));
    }

    #[test]
    fn missing_mapped_to_non_error_is_a_failure() {
        let expression = ptr(SyntaxKind::KT_NAME_EXPR);
        assert!(is_unwrapped_missing(
            &vlie_hir_queries::Expr::Missing,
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
        let units = [SourceUnit {
            name: "C.java".into(),
            source: "class C { void m() { Object c = int; } }".into(),
            language: Language::Java,
        }];
        let (db, files) = project_database(&units);
        let sf = files[0].1;
        let file_id = sf.file_id(&db);
        let specs = super::collect_function_specs(&db, sf, Language::Java);
        assert_eq!(specs.len(), 1);
        let (_, item_loc, member_idx) = specs[0].clone();
        let func = vlie_hir_queries::FunctionLoc::of_member(&db, file_id, item_loc, member_idx);
        let result = vlie_hir_queries::function_body(&db, func);
        let missing_ptrs: Vec<_> = result
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Missing))
            .map(|(id, _)| result.source_map.expr_source(id).and_then(Option::as_ref))
            .collect();
        assert_eq!(missing_ptrs.len(), 1);
        assert_eq!(missing_ptrs[0].map(|p| p.kind()), Some(SyntaxKind::ERROR));
    }

    #[test]
    fn members_of_nested_classes_are_lowered() {
        for (language, source) in [
            (
                Language::Java,
                "class A { void a() {} class B { B() {} void b() {} interface C { default void c() {} } } }",
            ),
            (
                Language::Kotlin,
                "class A { fun a() {} class B { fun b() {} companion object { fun c() {} } } }\nfun d() {}",
            ),
        ] {
            let project = CorpusProject {
                path: "java/A.java".to_string(),
                language,
                units: vec![SourceUnit {
                    name: "A.java".to_string(),
                    source: source.to_string(),
                    language,
                }],
                skipped_reason: None,
            };
            let result = check_hir(&project);
            assert_eq!(result.function_count, 4, "{language:?}");
            assert!(result.panics.is_empty(), "{:?}", result.panics);
        }

        let project = CorpusProject {
            path: "kotlin/bundle.kt".into(),
            language: Language::Kotlin,
            units: vec![
                SourceUnit {
                    name: "A.java".into(),
                    source: "class A { B b() { return new B(); } }".into(),
                    language: Language::Java,
                },
                SourceUnit {
                    name: "ignored.kts".into(),
                    source: "fun skipped() {}".into(),
                    language: Language::KotlinScript,
                },
                SourceUnit {
                    name: "B.kt".into(),
                    source: "class B { fun a() = A() }".into(),
                    language: Language::Kotlin,
                },
            ],
            skipped_reason: None,
        };
        let (db, files) = project_database(&project.units);
        let members = db.workspace().unwrap().files(&db);
        assert_eq!(
            db.availability(),
            vlie_salsa::AvailabilityLevel::FullSemantic
        );
        assert_eq!(
            members.as_ref(),
            [vlie_core::FileId::new(0), vlie_core::FileId::new(1)]
        );
        assert_eq!(files.len(), 2);
        for ((unit, file), (index, path)) in files
            .iter()
            .zip([(0, "src/File0.java"), (2, "src/File1.kt")])
        {
            assert_eq!(unit.name, project.units[index].name);
            assert_eq!(file.path(&db).as_str(), path);
            assert_eq!(file.language(&db), unit.language);
            assert_eq!(file.content(&db).as_ref(), unit.source);
            assert_eq!(
                file.content_hash(&db),
                vlie_core::ContentHash::of(&unit.source)
            );
            assert!(db.lookup_file(file.file_id(&db)) == Some(*file));
        }
        let result = check_hir(&project);
        assert_eq!(result.function_count, 2);
        assert!(result.panics.is_empty(), "{:?}", result.panics);
        assert_eq!(result.unexpected_missing, 0);
        assert_eq!(result.arena_violations, 0);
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
