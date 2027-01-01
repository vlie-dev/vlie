// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Syntax analysis facade re-exporting the shared framework and built-in Java
//! and Kotlin syntax checks.

use vlie_core::Language;

pub use vlie_syntax::analysis::*;
pub use vlie_syntax_check_java as java;
pub use vlie_syntax_check_kotlin as kotlin;

/// Return the built-in check set for `language`.
pub fn builtin_syntax_checks(language: Language) -> &'static [Box<dyn SyntaxCheck>] {
    match language {
        Language::Java => java::all_checks(),
        Language::Kotlin | Language::KotlinScript => kotlin::all_checks(),
        _ => &[],
    }
}
