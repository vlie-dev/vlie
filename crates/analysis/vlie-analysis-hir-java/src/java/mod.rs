// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java's file-level HIR checks, one module per diagnostic theme: the rules
//! that read an expression's inferred type or a body's call and name
//! resolutions, which the semantic tier never does.

use vlie_analysis_hir_context::HirFileCheck;

mod annotation_values;
mod anonymous_deprecation;
mod construction;
/// Jdk methods analysis.
pub mod jdk_methods;
/// Library calls analysis.
pub mod library_calls;
pub(crate) use library_calls::SimplifiableLibraryCalls;
mod pattern_redeclaration;
mod preview_use;
/// String limits analysis.
pub mod string_limits;
mod synthetic_names;
mod this_escape;
mod varargs;
/// Version gates analysis.
pub mod version_gates;

/// Every Java file-level HIR check, in the order the driver runs them.
pub(crate) fn file_checks() -> &'static [&'static dyn HirFileCheck] {
    &[
        &version_gates::JavaUnconditionalInstanceofPatternCheck,
        &version_gates::JavaReifiableInstanceofTypeCheck,
        &version_gates::JavaPatternSwitchSelectorCheck,
        &version_gates::JavaPrimitivePatternsGateCheck,
        &annotation_values::LocalAnnotationValueCheck,
        &anonymous_deprecation::AnonymousConstructorDeprecationCheck,
        &construction::NonDenotableEnclosingTypeCheck,
        &construction::IllegalFieldReferenceCheck,
        &construction::IllegalEnumStaticReferenceCheck,
        &construction::EarlyInstanceMemberUseCheck,
        &construction::RecursiveConstructorCheck,
        &synthetic_names::SyntheticNameConflictCheck,
        &preview_use::PreviewFeatureUseCheck,
        &varargs::AnonymousConstructorVarargsCheck,
        &this_escape::ThisEscapeCheck,
        &pattern_redeclaration::PatternRedeclarationCheck,
        &string_limits::StringConstantLimitsCheck,
    ]
}
