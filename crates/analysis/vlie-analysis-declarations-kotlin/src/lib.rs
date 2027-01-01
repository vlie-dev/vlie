// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin declaration, generic, type resolution, receiver,
//! redeclaration, delegation, and visibility diagnostics.

#[cfg(test)]
use vlie_test_support as _;

pub mod semantic;

/// Test-only Kotlin diagnostic pipeline combining syntax, resolution, typing,
/// flow, Kotlin semantic, and Kotlin HIR checks with shared range trimming
/// and source suppression.
#[cfg(test)]
pub(crate) fn all_diagnostics(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> std::sync::Arc<[vlie_diagnostics::Diagnostic]> {
    let mut out = Vec::new();
    out.extend(
        vlie_parse_queries::queries::syntax_diagnostics(db, file)
            .iter()
            .cloned(),
    );
    let syntax_len = out.len();
    out.extend(
        vlie_name_resolution::resolution_diagnostics(db, file)
            .iter()
            .cloned(),
    );
    out.extend(
        vlie_inference_bodies::type_diagnostics(db, file)
            .iter()
            .cloned(),
    );
    out.extend(
        vlie_cfg_queries::file_flow_diagnostics(db, file)
            .iter()
            .cloned(),
    );
    out.extend(
        vlie_analysis_semantic_context::semantic::run_semantic_checks(db, file, semantic::checks())
            .iter()
            .cloned(),
    );
    out.extend(
        vlie_analysis_hir_context::run_hir_checks(
            db,
            file,
            vlie_analysis_hir_kotlin::hir::body_checks(),
            vlie_analysis_hir_kotlin::hir::file_checks(),
        )
        .iter()
        .cloned(),
    );
    vlie_analysis_symbols::trim_ranges(db, file, &mut out, syntax_len);
    let suppressions = vlie_analysis_suppression::suppression::suppressions(db, file);
    out.retain(|d| {
        !vlie_analysis_suppression::suppression::is_suppressed(
            &suppressions,
            d,
            d.kind.default_severity(),
        )
    });
    out.sort_by_key(|d| (d.range.start(), d.range.end()));
    std::sync::Arc::from(out)
}
