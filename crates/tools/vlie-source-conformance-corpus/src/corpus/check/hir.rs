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
pub type FunctionSpec = (String, vlie_hir_queries::ItemLoc, u32);

pub struct HirCheckResult {
    pub panics: Vec<FilePanic>,
    /// Per-unit HIR lowering diagnostics: `(unit_name, records)`.
    pub diagnostics: Vec<(String, Vec<DiagnosticRecord>)>,
    pub function_count: usize,
    pub unexpected_missing: usize,
    pub arena_violations: usize,
    /// `(unit_name, message)` pairs for HIR unexpected-missing failures.
    pub hir_unexpected_missing_failures: Vec<(String, String)>,
    /// `(unit_name, message)` pairs for HIR arena violations.
    pub hir_arena_violation_failures: Vec<(String, String)>,
}

/// Register the source units of a project in document order on an empty
/// production database, with one synthetic source root and unique paths.
pub fn project_database(units: &[SourceUnit]) -> (VlieDatabase, Vec<(&SourceUnit, SourceFile)>) {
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
pub fn check_hir(project: &CorpusProject) -> HirCheckResult {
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
pub fn catch_salsa_panic<T>(f: impl FnOnce() -> T) -> Result<T, String> {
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
pub fn collect_function_specs(
    db: &dyn Db,
    sf: SourceFile,
    language: Language,
) -> Vec<FunctionSpec> {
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

pub fn is_unwrapped_missing(
    expr: &vlie_hir_queries::Expr<'_>,
    ptr: Option<&vlie_hir_queries::CstPtr>,
) -> bool {
    matches!(expr, vlie_hir_queries::Expr::Missing)
        && !matches!(ptr, Some(ptr) if ptr.kind() == SyntaxKind::ERROR)
}
