// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic model, diagnostics! descriptor registry, severity rules,
//! globs, compiler key map, and baselines.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every advisory theme is in exactly one diagnostic tier, and no other theme is in one. | a pure data structure or algorithm | REQ-6227 | `tests/crates/vlie-diagnostics-tests/tests/it/groups.rs::every_advisory_theme_has_exactly_one_tier` |
//! | A diagnostic tier holds exactly the codes of its decided themes, per language. | a pure data structure or algorithm | REQ-6227 | `tests/crates/vlie-diagnostics-tests/tests/it/groups.rs::a_tier_holds_the_codes_of_its_decided_themes` |
//! | Every descriptor's compiler counterpart maps back to its code. | a pure data structure or algorithm | REQ-9428 | `tests/crates/vlie-diagnostics-tests/tests/it/keymap.rs::every_descriptor_with_a_compiler_counterpart_is_in_the_map` |
//! | Baseline matching normalizes paths, tracks per-file counts, and stabilizes volatile sync/workspace messages. | pure data structure or algorithm | — | `tests/crates/vlie-diagnostics-tests/tests/it/baseline.rs::baseline_counts_normalize_paths_and_stabilize_volatile_messages` |

mod baseline;
/// Diagnostic catalog and compiler key mapping.
pub mod diagnostics;

pub use baseline::{Baseline, FileBaseline};
pub use diagnostics::{
    Category, CompilerKeyMap, Counterpart, DecidingTier, Diagnostic, DiagnosticContext,
    DiagnosticGroup, DiagnosticKind, DiagnosticReport, DiagnosticTag, GroupLanguage, InvalidGlob,
    JavacStage, LevelRule, LevelTable, PathGlobs, PathLints, PathOverride, PathSettings,
    RelatedInformation, RuleParamSpec, RuleParamType, RuleParamValue, Severity, SeverityDecision,
    SeverityOverrides, SourceOrigin, SuppressionIndex, SuppressionName, SuppressionTool,
    TextReplacement, ThemeKind, Tier, TypeName, UnknownGroup, XlintCategory,
    debug_assert_declared_codes, javac_default_lint,
};

/// The diagnostic code reported when `feature` is used below the release that
/// supports it.
pub const fn java_feature_code(feature: vlie_core::JavaFeature) -> DiagnosticKind {
    use vlie_core::JavaFeature as F;
    match feature {
        F::SwitchExpressions => DiagnosticKind::JSwitchExpressionBelowMinVersion,
        F::TextBlocks => DiagnosticKind::JTextBlockBelowMinVersion,
        F::PatternMatchingInstanceof => DiagnosticKind::JPatternMatchingInstanceofBelowMinVersion,
        F::Records => DiagnosticKind::JRecordBelowMinVersion,
        F::SealedClasses => DiagnosticKind::JSealedClassBelowMinVersion,
        F::PatternMatchingSwitch => DiagnosticKind::JPatternMatchingSwitchBelowMinVersion,
        F::RecordPatterns => DiagnosticKind::JRecordPatternsBelowMinVersion,
        F::UnnamedVariables => DiagnosticKind::JUnderscoreAsIdentifier,
        F::ModuleImports => DiagnosticKind::JModuleImportsBelowMinVersion,
        F::CompactSourceFiles => DiagnosticKind::JCompactSourceFileBelowMinVersion,
        F::PrimitivePatterns => DiagnosticKind::JPrimitivePatternsUnsupported,
        F::PrivateInterfaceMethods
        | F::PrivateSafeVarargs
        | F::DiamondWithAnonymousClass
        | F::TryResourceVariables
        | F::Modules
        | F::ImportDeprecationElided
        | F::VarLambdaParameters
        | F::SwitchRules
        | F::SwitchMultipleCaseLabels
        | F::LocalTypeDeclarations
        | F::StaticMembersOfInnerClasses
        | F::ReifiableTypesInstanceof
        | F::CaseNull
        | F::UnconditionalInstanceofPattern
        | F::FlexibleConstructorBodies
        | F::JavaBaseTransitive => DiagnosticKind::JFeatureBelowMinVersion,
    }
}

pub use diagnostics::assigned_category;
