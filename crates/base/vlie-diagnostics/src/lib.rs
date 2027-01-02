// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic model, diagnostics! descriptor registry, severity rules,
//! globs, compiler key map, and baselines.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every descriptor states every field, and names compiler keys of its own language alone. | pure data structure or algorithm | REQ-3415 | `tests/crates/vlie-diagnostics-tests/tests/it/catalog.rs::every_descriptor_states_every_field` |
//! | No two descriptors share a code. | pure data structure or algorithm | REQ-3402 | `tests/crates/vlie-diagnostics-tests/tests/it/catalog.rs::all_kinds_have_distinct_codes` |
//! | A code's digits name its assigned theme, and a theme reassignment preserves the code. | pure data structure or algorithm | REQ-3416, REQ-9202 | `tests/crates/vlie-diagnostics-tests/tests/it/catalog.rs::changing_a_theme_preserves_the_assigned_code` |
//! | Each theme's slug identifies that theme alone. | pure data structure or algorithm | REQ-9202 | `tests/crates/vlie-diagnostics-tests/tests/it/category.rs::a_slug_names_its_theme_alone` |
//! | Theme numbers preserve gaps and ordering. | pure data structure or algorithm | REQ-9202 | `tests/crates/vlie-diagnostics-tests/tests/it/category.rs::themes_are_listed_in_number_order_with_none_in_the_gaps` |
//! | Java feature gates report their dedicated code or the shared feature code. | pure data structure or algorithm | REQ-6224 | `tests/crates/vlie-diagnostics-tests/tests/it/defaults.rs::each_java_feature_has_its_language_level_diagnostic` |
//! | A diagnostic that mirrors a compiler sits in a compiler-rule theme and any other in an advisory one. | pure data structure or algorithm | REQ-3415 | `tests/crates/vlie-diagnostics-tests/tests/it/catalog.rs::the_counterpart_decides_the_theme_kind` |
//! | A descriptor’s default state agrees with the lint categories javac turns on by default. | pure data structure or algorithm | REQ-3417 | `tests/crates/vlie-diagnostics-tests/tests/it/defaults.rs::enabled_by_default_follows_the_lint_category` |
//! | A descriptor is mandatory exactly where javac’s handlers report its warning so. | pure data structure or algorithm | REQ-3417 | `tests/crates/vlie-diagnostics-tests/tests/it/defaults.rs::mandatory_warnings_follow_javacs_handlers` |
//! | A diagnostic is configurable unless the compiler fails on its condition or it reports incomplete analysis. | pure data structure or algorithm | REQ-3425 | `tests/crates/vlie-diagnostics-tests/tests/it/defaults.rs::a_diagnostic_is_configurable_unless_the_compiler_fails_on_it` |
//! | A level a language feature decides follows the file’s features. | pure data structure or algorithm | REQ-3418 | `tests/crates/vlie-diagnostics-tests/tests/it/defaults.rs::a_feature_gated_level_follows_the_files_features` |
//! | A suppression name is valid, collides with no code, lint category or kotlinc name, and silences its own diagnostic. | pure data structure or algorithm | REQ-7140 | `tests/crates/vlie-diagnostics-tests/tests/it/suppression.rs::declared_suppression_names_are_valid_and_disjoint_and_silence_their_kind` |
//! | Declared suppression vocabularies preserve keyed and tool-specific spellings and near misses. | pure data structure or algorithm | REQ-7140 | `tests/crates/vlie-diagnostics-tests/tests/it/suppression.rs::declared_vocabulary_matches_keyed_names_and_tool_forms` |
//! | A suppression name takes the spellings of its tool and no other. | pure data structure or algorithm | REQ-7140 | `tests/crates/vlie-diagnostics-tests/tests/it/suppression.rs::a_declared_name_takes_its_tool_s_annotation_spellings` |
//! | No name silences a diagnostic that isn’t configurable. | pure data structure or algorithm | REQ-3412 | `tests/crates/vlie-diagnostics-tests/tests/it/suppression.rs::non_configurable_diagnostics_ignore_all_suppression_names` |
//! | The most specific setting that names a diagnostic decides its level. | configuration, project-model or command-line parsing | REQ-1282 | `tests/crates/vlie-diagnostics-tests/tests/it/severity_by_file.rs::the_deciding_tier_names_each_project_setting` |
//! | Configuration can silence warnings but cannot silence compiler errors. | configuration, project-model or command-line parsing | REQ-3425 | `tests/crates/vlie-diagnostics-tests/tests/it/severity.rs::configuration_silences_warnings_and_never_compiler_errors` |
//! | Settings by path outrank the project’s, and the last entry wins within one tier. | configuration, project-model or command-line parsing | REQ-6227 | `tests/crates/vlie-diagnostics-tests/tests/it/severity_by_file.rs::path_settings_outrank_the_project_and_later_entries_win` |
//! | A rule or a group turns on a diagnostic that is off by default, and a theme doesn’t. | configuration, project-model or command-line parsing | REQ-1282 | `tests/crates/vlie-diagnostics-tests/tests/it/severity_by_file.rs::a_rule_or_a_group_turns_on_a_code_that_is_off_by_default` |
//! | A glob that can match nothing is an error that names it. | configuration, project-model or command-line parsing | REQ-3304 | `tests/crates/vlie-diagnostics-tests/tests/it/path_lints.rs::a_pattern_that_can_match_nothing_is_rejected` |
//! | Every advisory theme is in exactly one diagnostic tier, and no other theme is in one. | pure data structure or algorithm | REQ-6227 | `tests/crates/vlie-diagnostics-tests/tests/it/groups.rs::every_advisory_theme_has_exactly_one_tier` |
//! | A diagnostic tier holds exactly the codes of its decided themes, per language. | pure data structure or algorithm | REQ-6227 | `tests/crates/vlie-diagnostics-tests/tests/it/groups.rs::a_tier_holds_the_codes_of_its_decided_themes` |
//! | A message fills each placeholder once and shows every argument as written. | property over generated input | REQ-3423 | `tests/crates/vlie-diagnostics-tests/tests/it/diagnostic.rs::prop_arguments_appear_as_written` |
//! | Every descriptor’s compiler counterpart maps back to its code. | pure data structure or algorithm | REQ-9428 | `tests/crates/vlie-diagnostics-tests/tests/it/keymap.rs::every_descriptor_with_a_compiler_counterpart_is_in_the_map` |
//! | A fragment or a symbol kind narrows a javac key that several codes share. | pure data structure or algorithm | REQ-9428 | `tests/crates/vlie-diagnostics-tests/tests/it/keymap.rs::a_fragment_narrows_a_shared_javac_key` |
//! | Only a registered diagnostic with no compiler counterpart is Vlie-only. | pure data structure or algorithm | REQ-9428 | `tests/crates/vlie-diagnostics-tests/tests/it/keymap.rs::a_code_with_a_counterpart_is_not_vlie_only` |
//! | Baseline matching normalizes paths, tracks per-file counts, and stabilizes volatile sync/workspace messages. | pure data structure or algorithm | — | `tests/crates/vlie-diagnostics-tests/tests/it/baseline.rs::baseline_counts_normalize_paths_and_stabilize_volatile_messages` |
//! | A baseline takes each finding as often as it was recorded, however its path is spelled. | property over generated input | — | `tests/crates/vlie-diagnostics-tests/tests/it/baseline.rs::prop_each_occurrence_is_taken_as_often_as_it_was_recorded` |
//!
//! Left out are the entries of the descriptor table themselves, which are data:
//! the tests hold every rule over the whole table, and the gold fixtures the
//! text and the trigger of each code. A code whose digits name no theme and an
//! entry without a counterpart don't compile, so no test states them.

mod baseline;
/// Diagnostic catalog and compiler key mapping.
pub mod diagnostics;

pub use baseline::{Baseline, FileBaseline};
pub use diagnostics::{
    Category, CompilerKeyMap, Counterpart, DecidingTier, Diagnostic, DiagnosticContext,
    DiagnosticGroup, DiagnosticIdentity, DiagnosticKind, DiagnosticReport, DiagnosticTag,
    GroupLanguage, InvalidGlob, JavacStage, LevelRule, LevelTable, PathGlobs, PathLints,
    PathOverride, PathSettings, RelatedInformation, RuleParamSpec, RuleParamType, RuleParamValue,
    Severity, SeverityDecision, SeverityOverrides, SourceOrigin, SuppressionName,
    SuppressionSpelling, SuppressionTool, TextReplacement, Tier, TypeName, UnknownGroup,
    XlintCategory, debug_assert_declared_codes, javac_default_lint,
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
