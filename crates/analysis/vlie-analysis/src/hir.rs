// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR analysis entry point wiring Java and Kotlin HIR checks into the
//! memoized [`hir_diagnostics`] Salsa query.

use std::sync::{Arc, OnceLock};

use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{Db, SourceFile};

pub use vlie_analysis_hir_context::{HirCheck, HirContext, HirFileCheck, HirVisitor};

/// The built-in HIR checks that apply to `language`.
pub fn builtin_hir_checks(language: Language) -> &'static [&'static dyn HirCheck] {
    match language {
        Language::Java => vlie_analysis_hir_java::java_body_checks(),
        Language::Kotlin | Language::KotlinScript => vlie_analysis_hir_kotlin::hir::body_checks(),
        _ => &[],
    }
}

/// The built-in file-level HIR checks that apply to `language`.
pub fn builtin_hir_file_checks(language: Language) -> &'static [&'static dyn HirFileCheck] {
    match language {
        Language::Java => vlie_analysis_hir_java::java_file_checks(),
        Language::Kotlin | Language::KotlinScript => {
            static KOTLIN: OnceLock<Vec<&'static dyn HirFileCheck>> = OnceLock::new();
            KOTLIN.get_or_init(|| {
                vlie_analysis_hir_kotlin::hir::file_checks()
                    .iter()
                    .copied()
                    .chain(
                        vlie_analysis_inheritance_kotlin::hir::file_checks()
                            .iter()
                            .copied(),
                    )
                    .collect()
            })
        }
        _ => &[],
    }
}

/// HIR analysis diagnostics for a whole file.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn hir_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let language = file.language(db);
    vlie_analysis_hir_context::run_hir_checks(
        db,
        file,
        builtin_hir_checks(language),
        builtin_hir_file_checks(language),
    )
}

/// Set this module's memo capacity.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    hir_diagnostics::set_lru_capacity(db, cap);
}
