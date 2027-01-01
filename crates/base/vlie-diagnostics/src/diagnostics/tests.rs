// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::*;

#[test]
fn category_derived_from_code_mm_digits() {
    assert_eq!(
        DiagnosticKind::JUnexpectedChar.category(),
        Category::Lexical
    );
    assert_eq!(
        DiagnosticKind::KUnterminatedString.category(),
        Category::Lexical
    );
    assert_eq!(
        DiagnosticKind::JUndefinedLabel.category(),
        Category::Resolution
    );
    assert_eq!(
        DiagnosticKind::UnresolvedImport.category(),
        Category::ImportsAndPackages
    );
    assert_eq!(
        DiagnosticKind::TypeMismatch.category(),
        Category::TypeCompatibility
    );
}

#[test]
fn default_severity_is_error_for_most_codes() {
    assert_eq!(
        DiagnosticKind::JUnexpectedChar.default_severity(),
        Severity::Error
    );
    assert_eq!(
        DiagnosticKind::UnresolvedImport.default_severity(),
        Severity::Error
    );
}

#[test]
fn liveness_warnings_preserve_the_compiler_keys_and_require_opt_in() {
    use DiagnosticKind::*;

    for (kind, code, counterpart) in [
        (UnusedLocalVariable, "J50002", Counterpart::VlieOnly),
        (DeadStore, "J50003", Counterpart::VlieOnly),
        (
            KUnreachableCode,
            "K20003",
            Counterpart::Kotlinc(&["UNREACHABLE_CODE"]),
        ),
        (
            KUnusedVariable,
            "K29001",
            Counterpart::Kotlinc(&["UNUSED_VARIABLE"]),
        ),
        (
            KVariableNeverRead,
            "K29002",
            Counterpart::Kotlinc(&["VARIABLE_NEVER_READ"]),
        ),
        (
            KAssignedValueIsNeverRead,
            "K29003",
            Counterpart::Kotlinc(&["ASSIGNED_VALUE_IS_NEVER_READ"]),
        ),
        (
            KVariableInitializerIsRedundant,
            "K29004",
            Counterpart::Kotlinc(&["VARIABLE_INITIALIZER_IS_REDUNDANT"]),
        ),
        (
            KRedundantReturnUnitType,
            "K29005",
            Counterpart::Kotlinc(&["REDUNDANT_RETURN_UNIT_TYPE"]),
        ),
        (
            KRedundantSetterParameterType,
            "K29006",
            Counterpart::Kotlinc(&["REDUNDANT_SETTER_PARAMETER_TYPE"]),
        ),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.counterpart(), counterpart, "{code}");
        assert_eq!(kind.default_severity(), Severity::Warning, "{code}");
        assert_eq!(kind.tag(), Some(DiagnosticTag::Unnecessary), "{code}");
        assert!(kind.configurable() && !kind.enabled_by_default(), "{code}");
        assert_eq!(
            kind.kotlinc_extra_warning(),
            code.starts_with('K'),
            "{code}"
        );
    }
}

#[test]
fn kotlin_literal_warnings_keep_their_compiler_keys_and_defaults() {
    use DiagnosticKind::*;

    for (kind, code, counterpart, on_by_default) in [
        (
            KDivisionByZero,
            "K32001",
            Counterpart::Kotlinc(&["DIVISION_BY_ZERO"]),
            true,
        ),
        (
            KEmptyRange,
            "K32002",
            Counterpart::Kotlinc(&["EMPTY_RANGE"]),
            false,
        ),
        (
            KTrimMarginBlankPrefix,
            "K32003",
            Counterpart::Kotlinc(&["TRIM_MARGIN_BLANK_PREFIX"]),
            true,
        ),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.counterpart(), counterpart, "{code}");
        assert_eq!(kind.default_severity(), Severity::Warning, "{code}");
        assert_eq!(kind.category(), Category::SuspiciousConstructWarnings);
        assert!(kind.configurable(), "{code}");
        assert_eq!(kind.enabled_by_default(), on_by_default, "{code}");
        // `-Wextra` turns on none of them, and the flag kotlinc's experimental
        // checkers need turns on the row they alone report.
        assert!(!kind.kotlinc_extra_warning(), "{code}");
        assert_eq!(
            kind.kotlinc_experimental_checker(),
            !on_by_default,
            "{code}"
        );
    }
}

#[test]
fn kotlin_warnings_keep_their_language_and_sequence() {
    assert_eq!(DiagnosticKind::KNullableTypeMultiple.code(), "K12012");
    assert_eq!(
        DiagnosticKind::KNullableTypeMultiple.default_severity(),
        Severity::Warning
    );
    for (kind, code, counterpart) in [
        (
            DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations,
            "K12013",
            "TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS",
        ),
        (
            DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations,
            "K12014",
            "RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS",
        ),
        (
            DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
            "K12015",
            "RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS",
        ),
        (
            DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava,
            "K12016",
            "NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA",
        ),
        (
            DiagnosticKind::KTypeMismatchWhenFlexibilityChanges,
            "K12017",
            "TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES",
        ),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.default_severity(), Severity::Warning, "{code}");
        assert_eq!(kind.category(), Category::Nullability, "{code}");
        assert!(kind.configurable(), "{code}");
        assert!(kind.enabled_by_default(), "{code}");
        assert!(
            kind.suppressed_by_kotlinc_or_code(counterpart, Severity::Warning),
            "{code} should suppress by {counterpart}"
        );
        assert!(
            kind.suppressed_by_kotlinc_or_code(code, Severity::Warning),
            "{code} should suppress by code"
        );
    }
    assert_eq!(DiagnosticKind::KDuplicateLabel.code(), "K19008");
    assert_eq!(
        DiagnosticKind::KDuplicateLabel.default_severity(),
        Severity::Warning
    );
}

/// A hard compiler error ignores every
/// override — `.vlie.toml` cannot disable or downgrade a diagnostic for code
/// that did not compile. `TypeMismatch` (`J08001`) stays `Some(Error)` even
/// though every override mechanism below is set to suppress or downgrade it.
#[test]
fn non_configurable_code_ignores_every_override() {
    assert!(!DiagnosticKind::TypeMismatch.configurable());

    let mut disabled_rules = BTreeSet::new();
    disabled_rules.insert(DiagnosticKind::TypeMismatch.code().to_string());
    let mut disabled_categories = BTreeSet::new();
    disabled_categories.insert(Category::TypeCompatibility);
    let mut severity_overrides = BTreeMap::new();
    severity_overrides.insert(
        DiagnosticKind::TypeMismatch.code().to_string(),
        Severity::Hint,
    );
    let mut category_overrides = BTreeMap::new();
    category_overrides.insert(Category::TypeCompatibility, Severity::Hint);
    let group_overrides = BTreeMap::from([
        (DiagnosticGroup::parse("compiler-warnings").unwrap(), None),
        (DiagnosticGroup::parse("all-advisories").unwrap(), None),
    ]);

    assert_eq!(
        SeverityOverrides {
            disabled_rules: &disabled_rules,
            disabled_categories: &disabled_categories,
            severity_overrides: &severity_overrides,
            category_overrides: &category_overrides,
            group_overrides: &group_overrides,
            lint_enabled: true,
            lint_default_severity: None,
            lint_generated: false,
            path: &PathSettings::Excluded,
        }
        .resolve(DiagnosticKind::TypeMismatch, Severity::Error),
        Some(Severity::Error),
        "a hard compiler error must ignore disable/override even when every mechanism targets it"
    );
}

/// REQ-1132: the stale-model notice stays an information diagnostic whatever
/// the lint settings say, because the requirement says it MUST be reported.
#[test]
fn the_stale_model_notice_ignores_lint_settings() {
    let kind = DiagnosticKind::ProjectModelStale;
    assert!(!kind.configurable());
    let disabled_rules = BTreeSet::from([kind.code().to_string()]);
    let disabled_categories = BTreeSet::from([kind.category()]);
    let severity_overrides = BTreeMap::from([(kind.code().to_string(), Severity::Error)]);
    let category_overrides = BTreeMap::from([(kind.category(), Severity::Hint)]);
    let group_overrides = BTreeMap::new();
    let overrides = SeverityOverrides {
        disabled_rules: &disabled_rules,
        disabled_categories: &disabled_categories,
        severity_overrides: &severity_overrides,
        category_overrides: &category_overrides,
        group_overrides: &group_overrides,
        lint_enabled: false,
        lint_default_severity: Some(Severity::Warning),
        lint_generated: false,
        path: &PathSettings::Unmatched,
    };
    assert_eq!(
        overrides.resolve(kind, kind.default_severity()),
        Some(Severity::Information)
    );
}

/// A warning takes its configured level.
#[test]
fn configurable_code_honors_overrides() {
    assert!(DiagnosticKind::KNullableTypeMultiple.configurable());

    let empty_rules = BTreeSet::new();
    let empty_categories = BTreeSet::new();
    let empty_severity = BTreeMap::new();
    let empty_category = BTreeMap::new();
    let empty_groups = BTreeMap::new();
    let overrides = SeverityOverrides {
        disabled_rules: &empty_rules,
        disabled_categories: &empty_categories,
        severity_overrides: &empty_severity,
        category_overrides: &empty_category,
        group_overrides: &empty_groups,
        lint_enabled: true,
        lint_default_severity: None,
        lint_generated: false,
        path: &PathSettings::Unmatched,
    };
    let kind = DiagnosticKind::KNullableTypeMultiple;
    assert_eq!(
        overrides.resolve(kind, kind.default_severity()),
        Some(Severity::Warning)
    );

    let mut disabled_rules = BTreeSet::new();
    disabled_rules.insert(kind.code().to_string());
    assert_eq!(
        SeverityOverrides {
            disabled_rules: &disabled_rules,
            ..overrides
        }
        .resolve(kind, kind.default_severity()),
        None,
        "a configurable code must still be disable-able"
    );
}

/// Resolve with all override maps empty and the global lint tier enabled at
/// its own default, except the fields a test populates.
struct Overrides {
    disabled_rules: BTreeSet<String>,
    disabled_categories: BTreeSet<Category>,
    severity_overrides: BTreeMap<String, Severity>,
    category_overrides: BTreeMap<Category, Severity>,
    group_overrides: BTreeMap<DiagnosticGroup, Option<Severity>>,
    lint_enabled: bool,
    lint_default_severity: Option<Severity>,
    lint_generated: bool,
    path: PathSettings,
    origin: SourceOrigin,
}

impl Default for Overrides {
    fn default() -> Self {
        Self {
            disabled_rules: BTreeSet::new(),
            disabled_categories: BTreeSet::new(),
            severity_overrides: BTreeMap::new(),
            category_overrides: BTreeMap::new(),
            group_overrides: BTreeMap::new(),
            lint_enabled: true,
            lint_default_severity: None,
            lint_generated: false,
            path: PathSettings::Unmatched,
            origin: SourceOrigin::Written,
        }
    }
}

impl Overrides {
    fn resolve(&self, kind: DiagnosticKind) -> Option<Severity> {
        self.resolve_at(kind, kind.default_severity())
    }

    fn resolve_at(&self, kind: DiagnosticKind, base: Severity) -> Option<Severity> {
        self.decide_at(kind, base).level
    }

    fn decide_at(&self, kind: DiagnosticKind, base: Severity) -> SeverityDecision {
        SeverityOverrides {
            disabled_rules: &self.disabled_rules,
            disabled_categories: &self.disabled_categories,
            severity_overrides: &self.severity_overrides,
            category_overrides: &self.category_overrides,
            group_overrides: &self.group_overrides,
            lint_enabled: self.lint_enabled,
            lint_default_severity: self.lint_default_severity,
            lint_generated: self.lint_generated,
            path: &self.path,
        }
        .decide_in(kind, base, self.origin)
    }
}

#[test]
fn resolve_severity_falls_back_to_default() {
    assert_eq!(
        Overrides::default().resolve(DiagnosticKind::KNullableTypeMultiple),
        Some(Severity::Warning)
    );
}

#[test]
fn resolve_severity_per_code_disable_wins() {
    let mut o = Overrides::default();
    o.disabled_rules
        .insert(DiagnosticKind::KNullableTypeMultiple.code().to_string());
    assert_eq!(o.resolve(DiagnosticKind::KNullableTypeMultiple), None);
}

#[test]
fn resolve_severity_per_category_disable_wins_over_default() {
    let mut o = Overrides::default();
    o.disabled_categories.insert(Category::Nullability);
    assert_eq!(o.resolve(DiagnosticKind::KNullableTypeMultiple), None);
}

#[test]
fn resolve_severity_per_code_level_wins_over_disabled_category() {
    let mut o = Overrides::default();
    o.disabled_categories.insert(Category::Nullability);
    o.severity_overrides.insert(
        DiagnosticKind::KNullableTypeMultiple.code().to_string(),
        Severity::Warning,
    );
    assert_eq!(
        o.resolve(DiagnosticKind::KNullableTypeMultiple),
        Some(Severity::Warning)
    );
}

#[test]
fn resolve_severity_per_code_off_wins_over_category_level() {
    let mut o = Overrides::default();
    o.category_overrides
        .insert(Category::Nullability, Severity::Information);
    o.disabled_rules
        .insert(DiagnosticKind::KNullableTypeMultiple.code().to_string());
    assert_eq!(o.resolve(DiagnosticKind::KNullableTypeMultiple), None);
}

#[test]
fn resolve_severity_per_code_override_wins_over_category() {
    let mut o = Overrides::default();
    o.severity_overrides.insert(
        DiagnosticKind::KNullableTypeMultiple.code().to_string(),
        Severity::Hint,
    );
    o.category_overrides
        .insert(Category::Nullability, Severity::Information);
    assert_eq!(
        o.resolve(DiagnosticKind::KNullableTypeMultiple),
        Some(Severity::Hint)
    );
}

#[test]
fn resolve_severity_category_override_applies_when_no_code_override() {
    let mut o = Overrides::default();
    o.category_overrides
        .insert(Category::Nullability, Severity::Information);
    assert_eq!(
        o.resolve(DiagnosticKind::KNullableTypeMultiple),
        Some(Severity::Information)
    );
}

#[test]
fn resolve_severity_global_disable_applies_with_no_more_specific_match() {
    let o = Overrides {
        lint_enabled: false,
        ..Overrides::default()
    };
    assert_eq!(o.resolve(DiagnosticKind::KPlatformTypeCoercion), None);
}

#[test]
fn resolve_severity_group_precedence_and_overlap() {
    let group = |name: &str| DiagnosticGroup::parse(name).unwrap();
    let java_unused = DiagnosticKind::UnusedImport; // J50001: java/unused, unused, java/advisories, all-advisories
    let kotlin_unused = DiagnosticKind::KUnusedImport; // K50001: kotlin/unused, unused, kotlin/advisories, all-advisories
    let unchecked = DiagnosticKind::UncheckedAssignment; // J09011: xlint:unchecked, compiler-warnings

    // Broad group outranks `[lint].enabled = false` and `[lint].severity`.
    let mut o = Overrides {
        lint_enabled: false,
        lint_default_severity: Some(Severity::Hint),
        ..Overrides::default()
    };
    o.group_overrides
        .insert(group("all-advisories"), Some(Severity::Information));
    assert_eq!(o.resolve(java_unused), Some(Severity::Information));
    assert_eq!(o.resolve(kotlin_unused), Some(Severity::Information));

    // Tier group outranks broad group (including turning it off).
    o.group_overrides.insert(group("unused"), None);
    assert_eq!(o.resolve(java_unused), None);
    assert_eq!(o.resolve(kotlin_unused), None);
    // Unrelated advisory code still inherits broad group.
    assert_eq!(
        o.resolve(DiagnosticKind::KPlatformTypeCoercion),
        Some(Severity::Information)
    );

    // Language-scoped group outranks tier group.
    o.group_overrides
        .insert(group("java/unused"), Some(Severity::Warning));
    assert_eq!(o.resolve(java_unused), Some(Severity::Warning));
    assert_eq!(o.resolve(kotlin_unused), None);

    // `[lint.categories]` outranks language-scoped group.
    o.category_overrides
        .insert(Category::UnusedCode, Severity::Error);
    assert_eq!(o.resolve(java_unused), Some(Severity::Error));
    assert_eq!(o.resolve(kotlin_unused), Some(Severity::Error));

    // `[lint.rules]` outranks `[lint.categories]` and a disabled group.
    let mut rule_over_group = Overrides::default();
    rule_over_group
        .group_overrides
        .insert(group("java/unused"), None);
    rule_over_group
        .severity_overrides
        .insert(java_unused.code().to_string(), Severity::Warning);
    assert_eq!(
        rule_over_group.resolve(java_unused),
        Some(Severity::Warning)
    );
    assert_eq!(
        rule_over_group.resolve(DiagnosticKind::UnusedLocalVariable),
        None
    );

    // `xlint:` group outranks broad `compiler-warnings`.
    let mut xlint_overrides = Overrides::default();
    xlint_overrides
        .group_overrides
        .insert(group("compiler-warnings"), Some(Severity::Hint));
    xlint_overrides
        .group_overrides
        .insert(group("xlint:unchecked"), Some(Severity::Error));
    assert_eq!(xlint_overrides.resolve(unchecked), Some(Severity::Error));
    assert_eq!(
        xlint_overrides.resolve(DiagnosticKind::RawTypeUse),
        Some(Severity::Hint)
    );
    xlint_overrides
        .group_overrides
        .insert(group("xlint:unchecked"), None);
    assert_eq!(xlint_overrides.resolve(unchecked), None);

    // Same-tier overlap (`java/unused` and `java/advisories` are both
    // language-scoped): more severe level wins, and `off` loses to any level.
    let mut overlap = Overrides::default();
    overlap
        .group_overrides
        .insert(group("java/advisories"), Some(Severity::Hint));
    overlap
        .group_overrides
        .insert(group("java/unused"), Some(Severity::Error));
    assert_eq!(overlap.resolve(java_unused), Some(Severity::Error));

    overlap.group_overrides.insert(group("java/unused"), None);
    assert_eq!(overlap.resolve(java_unused), Some(Severity::Hint));

    overlap
        .group_overrides
        .insert(group("java/advisories"), None);
    overlap
        .group_overrides
        .insert(group("java/unused"), Some(Severity::Warning));
    assert_eq!(overlap.resolve(java_unused), Some(Severity::Warning));

    // Generated source with `[lint].generated = false` still suppresses a
    // code enabled by a group.
    overlap.origin = SourceOrigin::Generated;
    assert_eq!(overlap.resolve(java_unused), None);
    overlap.lint_generated = true;
    assert_eq!(overlap.resolve(java_unused), Some(Severity::Warning));
}

/// One `[[lint.overrides]]` entry's settings.
fn entry(
    rules: &[(DiagnosticKind, Option<Severity>)],
    categories: &[(Category, Option<Severity>)],
    groups: &[(&str, Option<Severity>)],
) -> std::sync::Arc<LevelTable> {
    std::sync::Arc::new(LevelTable {
        rules: rules
            .iter()
            .map(|&(kind, setting)| (kind.code().to_string(), setting))
            .collect(),
        categories: categories.iter().cloned().collect(),
        groups: groups
            .iter()
            .map(|&(name, setting)| (DiagnosticGroup::parse(name).unwrap(), setting))
            .collect(),
    })
}

/// REQ-6227: a path rule outranks a path theme, a path theme a path group,
/// a specific path group a broad one, and each of them every project setting,
/// whichever matching entry holds it. Within one tier the last entry wins.
#[test]
fn path_settings_outrank_the_project_and_later_entries_win() {
    let kind = DiagnosticKind::UnusedImport;
    let theme = kind.category();
    let (hint, info) = (Some(Severity::Hint), Some(Severity::Information));
    let (warning, error) = (Some(Severity::Warning), Some(Severity::Error));
    let with = |entries: Vec<std::sync::Arc<LevelTable>>| Overrides {
        severity_overrides: BTreeMap::from([(kind.code().to_string(), Severity::Error)]),
        path: PathSettings::Overridden(entries.into()),
        ..Overrides::default()
    };
    let broad = entry(&[], &[], &[("all-advisories", hint)]);
    let tier = entry(&[], &[], &[("unused", info)]);
    let specific = entry(&[], &[], &[("java/unused", warning)]);
    let themed = entry(&[], &[(theme, None)], &[]);
    let ruled = entry(&[(kind, info)], &[], &[]);

    let mut entries = Vec::new();
    for (entry, expected) in [
        (&broad, hint),
        (&tier, info),
        (&specific, warning),
        (&themed, None),
        (&ruled, info),
    ] {
        // The more specific entry wins on either side of the others.
        entries.insert(0, entry.clone());
        assert_eq!(with(entries.clone()).resolve(kind), expected);
        entries.reverse();
        assert_eq!(with(entries.clone()).resolve(kind), expected);
        entries.reverse();
    }

    // A later entry of one tier wins even where it is the less severe, which
    // two groups of one table don't do.
    let loud = entry(&[], &[], &[("java/advisories", error)]);
    let quiet = entry(&[], &[], &[("java/unused", None)]);
    assert_eq!(with(vec![loud.clone(), quiet.clone()]).resolve(kind), None);
    assert_eq!(with(vec![quiet, loud]).resolve(kind), error);

    // An entry that names something else leaves the project settings.
    let other = entry(&[(DiagnosticKind::KUnusedImport, None)], &[], &[]);
    assert_eq!(with(vec![other]).resolve(kind), error);
    // Nothing a path says touches a compiler error.
    let hard = DiagnosticKind::TypeMismatch;
    let off = entry(&[(hard, None)], &[(hard.category(), None)], &[]);
    assert_eq!(with(vec![off]).resolve(hard), error);
}

/// An excluded file has no configurable diagnostic, whatever names it, and
/// keeps its compiler errors.
#[test]
fn an_excluded_file_keeps_only_what_is_not_configurable() {
    let kind = DiagnosticKind::UnusedImport;
    let excluded = Overrides {
        severity_overrides: BTreeMap::from([(kind.code().to_string(), Severity::Error)]),
        lint_generated: true,
        path: PathSettings::Excluded,
        ..Overrides::default()
    };
    assert_eq!(excluded.resolve(kind), None);
    assert_eq!(excluded.resolve_at(kind, Severity::Warning), None);
    assert_eq!(
        excluded.resolve(DiagnosticKind::TypeMismatch),
        Some(Severity::Error)
    );
}

/// REQ-3431: turning off the diagnostics with no compiler counterpart leaves a
/// warning that mirrors a compiler warning reported.
#[test]
fn global_disable_keeps_compiler_mirror_warnings() {
    let o = Overrides {
        lint_enabled: false,
        ..Overrides::default()
    };
    assert_eq!(
        o.resolve(DiagnosticKind::KNullableTypeMultiple),
        Some(Severity::Warning)
    );
}

/// REQ-3417: a descriptor names its compiler counterpart, or says it has none.
#[test]
fn descriptor_names_its_compiler_counterpart() {
    assert_eq!(
        DiagnosticKind::KPlatformTypeCoercion.counterpart(),
        Counterpart::VlieOnly
    );
    assert_eq!(
        DiagnosticKind::KNullableTypeMultiple.counterpart(),
        Counterpart::Kotlinc(&["REDUNDANT_NULLABLE"])
    );
}

/// REQ-3425: a diagnostic the compiler doesn't report as an error can be
/// silenced, and a compiler error can't.
#[test]
fn only_compiler_errors_are_fixed() {
    assert!(!DiagnosticKind::TypeMismatch.configurable());
    assert!(DiagnosticKind::KPlatformTypeCoercion.configurable());
    assert!(DiagnosticKind::KNullableTypeMultiple.configurable());
}

/// REQ-3418: a level may depend on a language feature of the file.
#[test]
fn level_rule_follows_the_language_feature() {
    let rule = LevelRule::Gated {
        feature: "ProhibitSomething",
        before: Severity::Warning,
        after: Severity::Error,
    };
    assert_eq!(rule.resolve(|f| f == "ProhibitSomething"), Severity::Error);
    assert_eq!(rule.resolve(|_| false), Severity::Warning);
    assert_eq!(
        LevelRule::Fixed(Severity::Hint).resolve(|_| true),
        Severity::Hint
    );
}

/// REQ-3424: the four levels are the Language Server Protocol's.
#[test]
fn levels_are_error_warning_information_hint() {
    assert!(Severity::Error < Severity::Warning);
    assert!(Severity::Warning < Severity::Information);
    assert!(Severity::Information < Severity::Hint);
}

#[test]
fn resolve_severity_global_default_severity_applies_with_no_more_specific_match() {
    let o = Overrides {
        lint_default_severity: Some(Severity::Hint),
        ..Overrides::default()
    };
    assert_eq!(
        o.resolve(DiagnosticKind::KNullableTypeMultiple),
        Some(Severity::Hint)
    );
}

#[test]
fn resolve_severity_category_override_wins_over_global_disable() {
    let mut o = Overrides {
        lint_enabled: false,
        ..Overrides::default()
    };
    o.category_overrides
        .insert(Category::Nullability, Severity::Information);
    assert_eq!(
        o.resolve(DiagnosticKind::KNullableTypeMultiple),
        Some(Severity::Information)
    );
}

#[test]
fn resolve_severity_global_disable_never_touches_non_configurable_codes() {
    let o = Overrides {
        lint_enabled: false,
        ..Overrides::default()
    };
    assert_eq!(
        o.resolve(DiagnosticKind::TypeMismatch),
        Some(Severity::Error)
    );
}

/// Every kind maps to a distinct code, so a copy-pasted descriptor shows up as
/// a duplicate code.
#[test]
fn all_kinds_have_distinct_codes() {
    let codes: BTreeSet<&str> = DiagnosticKind::ALL.iter().map(|k| k.code()).collect();
    assert_eq!(
        codes.len(),
        DiagnosticKind::ALL.len(),
        "two descriptors share a code"
    );
}

/// The list is the catalog's denominator, so an empty or truncated one would
/// quietly overstate corpus coverage.
#[test]
fn all_is_populated() {
    assert!(
        DiagnosticKind::ALL.len() > 500,
        "the catalog has hundreds of codes; ALL has {}",
        DiagnosticKind::ALL.len()
    );
}

fn language_of(kind: DiagnosticKind) -> vlie_core::Language {
    match &kind.code()[..1] {
        "J" => vlie_core::Language::Java,
        "K" => vlie_core::Language::Kotlin,
        other => unreachable!("code {} has language letter {other}", kind.code()),
    }
}

/// ADR-0399: a number one language lacks stays unused in it.
#[test]
fn every_descriptor_sits_in_a_theme_of_its_language() {
    // The internal band reports Vlie's own failures and belongs to no theme.
    for &kind in DiagnosticKind::ALL
        .iter()
        .filter(|k| k.category() != Category::Internal)
    {
        assert!(
            kind.category().languages().contains(&language_of(kind)),
            "{} sits in {:?}, which has no {:?} diagnostics",
            kind.code(),
            kind.category(),
            language_of(kind)
        );
    }
}

/// The counterpart decides the theme kind: a compiler mirror sits below
/// theme 40 and a diagnostic no compiler reports sits at 40 or above. The
/// exceptions are the compilation advisories: extension failure and missing
/// classpath or platform configuration (REQ-1448, REQ-7514), and the stale
/// project-model notice (REQ-1132).
#[test]
fn the_counterpart_decides_the_theme_kind() {
    for &kind in DiagnosticKind::ALL
        .iter()
        .filter(|k| k.category() != Category::Internal)
        .filter(|&&k| {
            !matches!(
                k,
                DiagnosticKind::ExtensionFailed
                    | DiagnosticKind::IncompleteClasspath
                    | DiagnosticKind::MissingPlatformLibrary
                    | DiagnosticKind::ProjectModelStale
            )
        })
    {
        let expected = match kind.counterpart() {
            Counterpart::Javac(_) | Counterpart::Kotlinc(_) => ThemeKind::CompilerRule,
            Counterpart::VlieOnly => ThemeKind::Advisory,
        };
        assert_eq!(
            kind.category().kind(),
            Some(expected),
            "{} has counterpart {:?} but sits in {:?}",
            kind.code(),
            kind.counterpart(),
            kind.category()
        );
    }
}

/// ADR-0399 outcome 3: turning off one advisory theme never silences a
/// diagnostic that mirrors a compiler: each one resolves as it does with no
/// switch, on unless javac keeps it off by default (ADR-0394).
#[test]
fn an_advisory_theme_switch_keeps_every_compiler_mirror() {
    let advisory = Category::ALL
        .iter()
        .filter(|c| c.kind() == Some(ThemeKind::Advisory));
    for theme in advisory {
        let mut o = Overrides::default();
        o.disabled_categories.insert(theme.clone());
        for &kind in DiagnosticKind::ALL {
            if matches!(
                kind.counterpart(),
                Counterpart::Javac(_) | Counterpart::Kotlinc(_)
            ) {
                assert_eq!(
                    o.resolve(kind),
                    Overrides::default().resolve(kind),
                    "turning off {theme:?} changed {}",
                    kind.code()
                );
            }
        }
    }
}

/// ADR-0399 plan step 3: a theme holds at most 999 codes per language, and an
/// advisory theme past about 60 is reported as a candidate to split.
#[test]
fn theme_sizes_stay_within_bounds() {
    let mut sizes: BTreeMap<(&str, u8), usize> = BTreeMap::new();
    for &kind in DiagnosticKind::ALL
        .iter()
        .filter(|k| k.category() != Category::Internal)
    {
        let mm = kind.category().as_mm().unwrap();
        *sizes.entry((&kind.code()[..1], mm)).or_default() += 1;
    }
    for ((lang, mm), size) in sizes {
        assert!(size <= 999, "{lang}{mm:02} holds {size} codes");
        let advisory = Category::from_mm(mm).and_then(|c| c.kind()) == Some(ThemeKind::Advisory);
        if advisory && size > 60 {
            eprintln!("{lang}{mm:02} holds {size} codes; ADR-0399 says split it");
        }
    }
}

/// REQ-9205: a message template states its condition itself, so the codes of
/// distinct conditions stay distinct. A placeholder after a colon would carry
/// the condition as free text, which only a template that forwards the detail
/// of an underlying failure (a class file javac can't read, a rejected
/// compiler option, a generated class file, an annotation-processor service
/// file, a failed extension, an internal failure) may do.
#[test]
fn no_message_template_selects_its_condition_with_free_text() {
    const FORWARDS_FAILURE_DETAIL: [&str; 7] = [
        "J06009", "J33010", "J33047", "J33053", "J33058", "J90001", "K90001",
    ];
    let mut offenders = Vec::new();
    for kind in DiagnosticKind::ALL {
        let template = kind.message();
        let after_colon = (0..10).any(|n| template.contains(&format!(": {{{n}}}")));
        if after_colon && !FORWARDS_FAILURE_DETAIL.contains(&kind.code()) {
            offenders.push(format!("{} {template:?}", kind.code()));
        }
    }
    assert!(
        offenders.is_empty(),
        "these codes carry their condition in a placeholder:\n{}",
        offenders.join("\n")
    );
}

/// ADR-0384 outcome 4: an argument's own text is never substituted again, so
/// a name containing `{1}` renders as written.
#[test]
fn message_substitutes_each_placeholder_once() {
    let d = Diagnostic::with_args(
        DiagnosticKind::InaccessibleMember,
        text_size::TextRange::new(0.into(), 1.into()),
        ["a{1}b".into(), "private".into(), "Owner".into()],
    );
    assert!(
        d.message()
            .starts_with("'a{1}b' has private access in 'Owner'"),
        "{}",
        d.message()
    );
}

/// REQ-3421: a diagnostic marking code a user can delete fades it, and one
/// about a live construct carries no tag.
#[test]
fn unnecessary_code_is_tagged() {
    assert_eq!(
        DiagnosticKind::UnreachableStatement.tag(),
        Some(DiagnosticTag::Unnecessary)
    );
    assert_eq!(
        DiagnosticKind::KRedundantProjection.tag(),
        Some(DiagnosticTag::Unnecessary)
    );
    assert_eq!(DiagnosticKind::TypeMismatch.tag(), None);
}

/// REQ-1267, REQ-3412: a configurable diagnostic answers to its code, and a
/// compiler error to nothing, because silencing it would let code that can't
/// build pass.
#[test]
fn suppression_matches_configurable_codes_only() {
    let warning = DiagnosticKind::KRedundantProjection;
    assert!(warning.suppressed_by_comment("K09018", warning.default_severity()));
    assert!(!warning.suppressed_by_comment("K09019", warning.default_severity()));
    let error = DiagnosticKind::TypeMismatch;
    assert!(!error.suppressed_by_comment("J08001", error.default_severity()));
    assert!(!error.suppressed_by_lint_or_code("J08001", error.default_severity()));
}

/// REQ-1268, REQ-3434: a comment names codes alone, because javac reads no
/// comment, and an annotation also names javac lint categories.
#[test]
fn only_an_annotation_suppresses_by_lint_category() {
    let removal = DiagnosticKind::ForRemovalApiUse;
    let base = removal.default_severity();
    assert!(removal.suppressed_by_lint_or_code("removal", base));
    assert!(!removal.suppressed_by_comment("removal", base));
    assert!(removal.suppressed_by_comment(removal.code(), base));
}

#[test]
fn java_annotation_suppression_respects_lint_alias_and_exceptions() {
    let identity = DiagnosticKind::SynchronizedOnValueBasedClass;
    for name in ["identity", "synchronization"] {
        assert!(identity.suppressed_by_lint_or_code(name, identity.default_severity()));
    }

    for (kind, category) in [
        (
            DiagnosticKind::InconsistentTextBlockIndentation,
            "text-blocks",
        ),
        (DiagnosticKind::InternalProprietaryApiUse, "always"),
    ] {
        let base = kind.default_severity();
        assert!(!kind.suppressed_by_lint_or_code(category, base));
        assert!(kind.suppressed_by_lint_or_code(kind.code(), base));
    }
}

#[test]
fn kotlin_annotation_suppression_uses_descriptor_names_and_codes() {
    let warning = DiagnosticKind::KRedundantProjection;
    let base = warning.default_severity();
    assert!(warning.suppressed_by_kotlinc_or_code("REDUNDANT_PROJECTION", base));
    assert!(warning.suppressed_by_kotlinc_or_code("redundant_projection", base));
    assert!(warning.suppressed_by_kotlinc_or_code("Redundant_Projection", base));
    assert!(warning.suppressed_by_kotlinc_or_code("K09018", base));
    assert!(!warning.suppressed_by_kotlinc_or_code("k09018", base));
    assert!(!warning.suppressed_by_kotlinc_or_code("UNUSED_VARIABLE", base));
    assert!(!warning.suppressed_by_lint_or_code("REDUNDANT_PROJECTION", base));

    assert!(warning.suppressed_by_kotlinc_or_code("warnings", Severity::Warning));
    assert!(!warning.suppressed_by_kotlinc_or_code("WARNINGS", Severity::Warning));
    assert!(!warning.suppressed_by_kotlinc_or_code("infos", Severity::Warning));
    assert!(warning.suppressed_by_kotlinc_or_code("infos", Severity::Information));
    assert!(!warning.suppressed_by_kotlinc_or_code("warnings", Severity::Information));

    let java = DiagnosticKind::ForRemovalApiUse;
    assert!(!java.suppressed_by_kotlinc_or_code("removal", java.default_severity()));

    let advisory = DiagnosticKind::KPlatformTypeCoercion;
    let base = advisory.default_severity();
    assert!(advisory.suppressed_by_kotlinc_or_code("K46001", base));
    assert!(!advisory.suppressed_by_kotlinc_or_code("warnings", base));
    assert!(!advisory.suppressed_by_kotlinc_or_code("k46001", base));
    assert!(!advisory.suppressed_by_kotlinc_or_code("PLATFORM_TYPE_COERCION", base));

    let internal = DiagnosticKind::KInternalError;
    assert!(!internal.suppressed_by_kotlinc_or_code(internal.code(), internal.default_severity()));
}

#[test]
fn kotlin_counterpart_names_suppress_configurable_and_invisible_access() {
    for &kind in DiagnosticKind::ALL {
        let Counterpart::Kotlinc(names) = kind.counterpart() else {
            continue;
        };
        let base = kind.default_severity();
        let kotlinc_suppressible_error = matches!(
            kind,
            DiagnosticKind::KInvisibleReference
                | DiagnosticKind::KInvisibleSetter
                | DiagnosticKind::KInaccessibleType
                | DiagnosticKind::KAbstractMemberNotImplemented
                | DiagnosticKind::KOptInUsageError
        );
        for &name in names {
            assert_eq!(
                kind.suppressed_by_kotlinc_or_code(name, base),
                kotlinc_suppressible_error || kind.configurable_at(base),
                "{} ({name})",
                kind.code()
            );
        }
    }

    let gated = DiagnosticKind::KWrappedLhsInAssignment;
    for name in [
        gated.code(),
        "WRAPPED_LHS_IN_ASSIGNMENT_WARNING",
        "WRAPPED_LHS_IN_ASSIGNMENT_ERROR",
    ] {
        assert!(gated.suppressed_by_kotlinc_or_code(name, gated.level(|_| false)));
        assert!(!gated.suppressed_by_kotlinc_or_code(name, gated.level(|_| true)));
    }
}

#[test]
fn an_invisible_access_error_is_suppressed_by_its_kotlinc_name_alone() {
    for (kind, name) in [
        (DiagnosticKind::KInvisibleReference, "INVISIBLE_REFERENCE"),
        (DiagnosticKind::KInvisibleSetter, "INVISIBLE_SETTER"),
        (DiagnosticKind::KInaccessibleType, "INVISIBLE_REFERENCE"),
        (
            DiagnosticKind::KAbstractMemberNotImplemented,
            "ABSTRACT_MEMBER_NOT_IMPLEMENTED",
        ),
        (DiagnosticKind::KOptInUsageError, "OPT_IN_USAGE_ERROR"),
    ] {
        let base = kind.default_severity();
        assert!(kind.suppressed_by_kotlinc_or_code(name, base));
        assert!(kind.suppressed_by_kotlinc_or_code(&name.to_ascii_lowercase(), base));
        for other in [kind.code(), "all", "INVISIBLE_MEMBER"] {
            assert!(!kind.suppressed_by_kotlinc_or_code(other, base), "{other}");
        }
        assert!(!kind.configurable_at(base));
        assert!(!kind.suppressed_by_lint_or_code(name, base));
    }
}

#[test]
fn from_code_round_trips_every_builtin_kind() {
    for &kind in DiagnosticKind::ALL {
        assert_eq!(DiagnosticKind::from_code(kind.code()), Some(kind));
    }
    assert_eq!(DiagnosticKind::from_code("EXT001"), None);
    assert_eq!(DiagnosticKind::from_code("my-ext/rule"), None);
    assert_eq!(DiagnosticKind::from_code(""), None);
}

#[test]
fn builtin_param_schemas_have_unique_non_reserved_names() {
    for &kind in DiagnosticKind::ALL {
        let mut seen = BTreeSet::new();
        for spec in kind.params() {
            assert!(
                !spec.name.is_empty(),
                "{} has empty param name",
                kind.code()
            );
            assert_ne!(
                spec.name,
                "level",
                "{} declares reserved param name 'level'",
                kind.code()
            );
            assert!(
                seen.insert(spec.name),
                "{} declares duplicate param {:?}",
                kind.code(),
                spec.name
            );
        }
    }
}

mod params_probe {
    use crate::diagnostics::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
    use crate::diagnostics::kind::diagnostics;
    use crate::diagnostics::severity::Severity;

    diagnostics! {
        Plain = "J60998" => vlie_only, "plain", level = Warning, default = off;
        Parameterized = "J60999" => vlie_only, "parameterized", level = Warning, default = off,
            params = ["pattern": String, "max": Int, "strict": Bool, "order": List];
    }
}

#[test]
fn descriptor_declares_typed_parameter_schema() {
    let plain = params_probe::DiagnosticKind::Plain;
    let parameterized = params_probe::DiagnosticKind::Parameterized;
    assert_eq!(params_probe::DiagnosticKind::ALL, &[plain, parameterized]);
    assert_eq!(plain.code(), "J60998");
    assert_eq!(parameterized.code(), "J60999");
    assert_eq!(parameterized.category(), Category::NamingConventions);
    assert_eq!(parameterized.name(), "Parameterized");
    assert_eq!(parameterized.message(), "parameterized");
    assert_eq!(
        parameterized.level_rule(),
        LevelRule::Fixed(Severity::Warning)
    );
    assert_eq!(parameterized.counterpart(), Counterpart::VlieOnly);
    assert!(!parameterized.enabled_by_default());
    assert!(!parameterized.mandatory_javac_warning());
    assert_eq!(parameterized.doclint_group(), None);
    assert_eq!(parameterized.tag(), None);
    assert_eq!(parameterized.javac_lint(), None);
    assert_eq!(parameterized.javac_stage(), None);
    assert!(plain.params().is_empty());
    assert!(parameterized.suppression_names().is_empty());
    assert_eq!(
        parameterized.params(),
        &[
            RuleParamSpec {
                name: "pattern",
                param_type: RuleParamType::String,
            },
            RuleParamSpec {
                name: "max",
                param_type: RuleParamType::Int,
            },
            RuleParamSpec {
                name: "strict",
                param_type: RuleParamType::Bool,
            },
            RuleParamSpec {
                name: "order",
                param_type: RuleParamType::List,
            },
        ]
    );
    assert_eq!(
        params_probe::DiagnosticKind::from_code("J60999"),
        Some(parameterized)
    );
    assert_eq!(params_probe::DiagnosticKind::from_code("J00000"), None);
}

#[test]
fn rule_param_value_accessors() {
    let b = RuleParamValue::Bool(true);
    let i = RuleParamValue::Int(120);
    let s = RuleParamValue::String("^[A-Z]+$".into());
    let l = RuleParamValue::List(vec!["public".into(), "static".into()].into_boxed_slice());

    assert_eq!(b.param_type(), RuleParamType::Bool);
    assert_eq!(b.as_bool(), Some(true));
    assert_eq!(b.as_int(), None);

    assert_eq!(i.param_type(), RuleParamType::Int);
    assert_eq!(i.as_int(), Some(120));
    assert_eq!(i.as_str(), None);

    assert_eq!(s.param_type(), RuleParamType::String);
    assert_eq!(s.as_str(), Some("^[A-Z]+$"));
    assert_eq!(s.as_list(), None);

    assert_eq!(l.param_type(), RuleParamType::List);
    assert_eq!(l.as_list().map(|v| v.len()), Some(2));
    assert_eq!(l.as_bool(), None);

    assert_eq!(RuleParamType::Bool.to_string(), "boolean");
    assert_eq!(RuleParamType::Int.to_string(), "integer");
    assert_eq!(RuleParamType::String.to_string(), "string");
    assert_eq!(RuleParamType::List.to_string(), "list of strings");
}

/// ADR-0394: javac 25 reports these lint categories with no `-Xlint` option,
/// and Vlie gives `always` to a warning key javac prints with no category.
/// `Lint`'s constructor turns on all but `options` with no `-Xlint`; javac's
/// `Arguments.validate` and `Modules` report the `options` warnings unless
/// `Options.isLintDisabled` says the category is off. A change to the list
/// is a change to Vlie's default output.
#[test]
fn javac_default_lints_are_javac_25s() {
    let defaults: BTreeSet<_> = DiagnosticKind::ALL
        .iter()
        .filter_map(|kind| kind.javac_lint())
        .chain(["incubating"])
        .filter(|lint| javac_default_lint(lint, vlie_core::JavaVersion::LATEST, false))
        .collect();
    assert_eq!(
        defaults.into_iter().collect::<Vec<_>>(),
        [
            "always",
            "dep-ann",
            "identity",
            "incubating",
            "module",
            "opens",
            "options",
            "preview",
            "removal",
            "requires-transitive-automatic",
            "strictfp",
        ]
    );
}

/// ADR-0394: every Java warning that mirrors a javac warning names the javac
/// lint category that switches it, `always` or `hidden`, and a diagnostic
/// that names one is never an error, because javac's warnings never stop a
/// build (REQ-9200). The exception is a category naming a javac option of
/// its own, such as `-Xdoclint`, under which javac reports errors too.
#[test]
fn java_compiler_warnings_name_a_lint_category_and_are_never_errors() {
    for kind in DiagnosticKind::ALL.iter().copied() {
        let java = kind.code().starts_with('J');
        let mirrors_javac = matches!(kind.counterpart(), Counterpart::Javac(_));
        if java && mirrors_javac && kind.default_severity() == Severity::Warning {
            assert!(
                kind.javac_lint().is_some(),
                "{} is a javac warning with no lint category",
                kind.code()
            );
        }
        if kind.javac_lint().is_some_and(|lint| !lint.starts_with('-')) {
            assert_ne!(
                kind.default_severity(),
                Severity::Error,
                "{} names a javac lint category but is an error",
                kind.code()
            );
        }
    }
}

/// A javac warning javac keeps off with no `-Xlint` option is off with no
/// configuration, and one it reports is on: each descriptor's `default = off`
/// agrees with javac 25's default lint categories. A warning of the `preview`
/// category may still be off, because it arises only with preview on, where
/// javac enables that category only while preview is off.
#[test]
fn enabled_by_default_follows_the_lint_category() {
    for kind in DiagnosticKind::ALL.iter().copied() {
        let Some(lint) = kind.javac_lint() else {
            continue;
        };
        let javac_on = javac_default_lint(lint, vlie_core::JavaVersion::LATEST, false);
        if kind.enabled_by_default() {
            assert!(
                javac_on,
                "{} is on, but javac keeps {lint} off",
                kind.code()
            );
        } else {
            assert!(
                !javac_on || lint == "preview",
                "{} is off, but javac reports {lint}",
                kind.code()
            );
        }
    }
    assert!(!DiagnosticKind::PreviewFeatureUse.enabled_by_default());
    assert!(!DiagnosticKind::PreviewClassFileUse.enabled_by_default());
    assert!(DiagnosticKind::PreviewApiReflectiveUse.enabled_by_default());
}

/// A descriptor marks a javac warning mandatory exactly when javac's
/// `MandatoryWarningHandler` reports its category (`deprecation`, `removal`,
/// `unchecked` and `preview`), or `Check.checkSunAPI` logs it as mandatory.
/// `Check.checkDeprecatedAnnotation` logs the ineffective `@Deprecated`
/// warning, of the `deprecation` category, as an ordinary one.
#[test]
fn mandatory_warnings_follow_javacs_handlers() {
    for kind in DiagnosticKind::ALL.iter().copied() {
        let expected = match kind {
            DiagnosticKind::InternalProprietaryApiUse => true,
            DiagnosticKind::IneffectiveDeprecatedAnnotation => false,
            _ => kind.javac_lint().is_some_and(|lint| {
                matches!(lint, "deprecation" | "removal" | "unchecked" | "preview")
            }),
        };
        assert_eq!(kind.mandatory_javac_warning(), expected, "{}", kind.code());
    }
}

/// Exactly the diagnostics javac reports only under `-Xdoclint` name a doclint
/// group, `syntax` for an error its comment parser reports, `missing` for a
/// warning about a missing comment or tag and `reference` for a tag or a
/// reference that doesn't fit the code.
#[test]
fn doclint_groups_belong_to_doclint_diagnostics() {
    for kind in DiagnosticKind::ALL.iter().copied() {
        let doclint = kind.javac_lint() == Some("-Xdoclint");
        assert_eq!(kind.doclint_group().is_some(), doclint, "{}", kind.code());
        match kind.doclint_group() {
            Some("syntax") => assert_eq!(kind.default_severity(), Severity::Error),
            Some("missing") => assert_eq!(kind.default_severity(), Severity::Warning),
            Some("reference") => {}
            Some(other) => panic!("{} names the unknown doclint group {other}", kind.code()),
            None => {}
        }
    }
}

/// A kind's name is its variant identifier, which the descriptor table derives
/// rather than stores.
#[test]
fn name_is_the_variant_identifier() {
    assert_eq!(DiagnosticKind::JUnexpectedChar.name(), "JUnexpectedChar");
    assert_eq!(
        DiagnosticKind::KReturnNotAllowed.name(),
        "KReturnNotAllowed"
    );
}

/// A check may emit only the codes it declares.
#[test]
fn a_check_emitting_its_declared_codes_passes() {
    let emitted = [Diagnostic::new(
        DiagnosticKind::JUnexpectedChar,
        text_size::TextRange::new(0.into(), 1.into()),
    )];
    debug_assert_declared_codes("check", &[DiagnosticKind::JUnexpectedChar], &emitted);
}

/// A check emitting a code its `codes()` leave out fails a debug build.
#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "which its codes() leave out")
)]
fn a_check_emitting_an_undeclared_code_panics() {
    let emitted = [Diagnostic::new(
        DiagnosticKind::KReturnNotAllowed,
        text_size::TextRange::new(0.into(), 1.into()),
    )];
    debug_assert_declared_codes("check", &[DiagnosticKind::JUnexpectedChar], &emitted);
}

/// Criterion 1, REQ-3415, REQ-3417: every descriptor states its code, name,
/// message, theme, level, default state, configurability, language and
/// compiler counterpart in its one entry. A counterpart names at least one
/// compiler key, bare of javac's `compiler.err.`/`compiler.warn.` prefixes, or
/// says the compiler has none, and a Java descriptor names only javac keys and
/// a Kotlin one only kotlinc names.
#[test]
fn every_descriptor_states_every_field() {
    let code_shape = |code: &str| {
        code.len() == 6
            && matches!(&code[..1], "J" | "K")
            && code[1..].bytes().all(|b| b.is_ascii_digit())
    };
    for &kind in DiagnosticKind::ALL {
        assert!(
            code_shape(kind.code()),
            "{} is no [JK]NNNNN code",
            kind.code()
        );
        assert!(!kind.name().is_empty(), "{} has no name", kind.code());
        assert!(!kind.message().is_empty(), "{} has no message", kind.code());
        let _theme = kind.category();
        let _level = kind.level_rule();
        let _default = kind.enabled_by_default();
        let _configurable = kind.configurable();
        match (kind.language(), kind.counterpart()) {
            (_, Counterpart::VlieOnly) => {}
            (vlie_core::Language::Java, Counterpart::Javac(keys)) => {
                assert!(!keys.is_empty(), "{} names no javac key", kind.code());
                for key in keys {
                    assert!(
                        !key.is_empty() && !key.starts_with("compiler."),
                        "{} names the javac key {key:?}",
                        kind.code()
                    );
                }
            }
            (vlie_core::Language::Kotlin, Counterpart::Kotlinc(names)) => {
                assert!(!names.is_empty(), "{} names no kotlinc name", kind.code());
                for name in names {
                    assert!(
                        !name.is_empty()
                            && name
                                .bytes()
                                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'),
                        "{} names the kotlinc diagnostic {name:?}",
                        kind.code()
                    );
                }
            }
            (language, counterpart) => panic!(
                "{} is a {language:?} diagnostic with counterpart {counterpart:?}",
                kind.code()
            ),
        }
    }
}

/// REQ-7710: a Kotlin descriptor names K2's diagnostics, never the K1 names
/// K2 retired or folded into others.
#[test]
fn kotlin_counterparts_name_no_retired_k1_diagnostic() {
    const RETIRED: &[&str] = &[
        "IMPORT_FROM_SINGLETON",
        "PACKAGE_OR_CLASSIFIER_REDECLARATION",
        "STAR_PROJECTION_NOT_ALLOWED",
        "CONSTANT_EXPECTED_TYPE_MISMATCH",
        "NON_EXHAUSTIVE_WHEN_STATEMENT",
    ];
    for &kind in DiagnosticKind::ALL {
        if let Counterpart::Kotlinc(names) = kind.counterpart() {
            for name in names {
                assert!(
                    !RETIRED.contains(name) && !name.starts_with("TYPE_INFERENCE_"),
                    "{} names the retired K1 diagnostic {name}",
                    kind.code()
                );
            }
        }
    }
}

mod error_level {
    use crate::diagnostics::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
    use crate::diagnostics::kind::diagnostics;
    use crate::diagnostics::severity::Severity;

    diagnostics! {
        Probe = "J01999" => javac["probe"], "probe";
    }
}

mod warning_level {
    use crate::diagnostics::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
    use crate::diagnostics::kind::diagnostics;
    use crate::diagnostics::severity::Severity;

    diagnostics! {
        Probe = "J01999" => javac["probe"], "probe", level = Warning;
    }
}

mod default_off_probe {
    use crate::diagnostics::descriptor::{Counterpart, DiagnosticTag, JavacStage, LevelRule};
    use crate::diagnostics::kind::diagnostics;
    use crate::diagnostics::severity::Severity;

    diagnostics! {
        OffAdvisory = "K46999" => vlie_only, "off advisory", theme = UnusedCode, level = Hint, default = off;
    }
}

/// REQ-3415, REQ-3417: `diagnostics!` supports `default = off` on any
/// descriptor independently of `javac_lint` (advisories and Kotlin warnings).
#[test]
fn non_javac_lint_descriptor_can_declare_default_off() {
    let off = default_off_probe::DiagnosticKind::OffAdvisory;
    assert_eq!(default_off_probe::DiagnosticKind::ALL, &[off]);
    assert_eq!(off.code(), "K46999");
    // REQ-3416. Moving the rule leaves the original theme digits intact.
    assert_eq!(off.category(), Category::UnusedCode);
    assert_eq!(Category::from_mm(46), Some(Category::Nullness));
    assert_eq!(off.name(), "OffAdvisory");
    assert_eq!(off.message(), "off advisory");
    assert_eq!(off.counterpart(), Counterpart::VlieOnly);
    assert_eq!(off.javac_lint(), None);
    assert_eq!(off.level_rule(), LevelRule::Fixed(Severity::Hint));
    assert!(!off.enabled_by_default());
    assert!(!off.mandatory_javac_warning());
    assert_eq!(off.doclint_group(), None);
    assert_eq!(off.tag(), None);
    assert_eq!(off.javac_stage(), None);
    assert_eq!(off.suppression_names(), &[]);
    assert_eq!(
        default_off_probe::DiagnosticKind::from_code("K46999"),
        Some(off)
    );
    assert!(off.params().is_empty());
}

/// Criterion 3, REQ-3400: a descriptor's level is a field of its own, so
/// changing it from error to warning leaves the code, and every other field,
/// as it was.
#[test]
fn changing_a_level_changes_no_code() {
    let error = error_level::DiagnosticKind::Probe;
    let warning = warning_level::DiagnosticKind::Probe;
    assert_eq!(error.level_rule().base(), Severity::Error);
    assert_eq!(warning.level_rule().base(), Severity::Warning);
    assert_eq!(error_level::DiagnosticKind::ALL, &[error]);
    assert_eq!(warning_level::DiagnosticKind::ALL, &[warning]);
    assert_eq!(error.code(), warning.code());
    assert_eq!(error.category(), Category::Syntax);
    assert_eq!(warning.category(), error.category());
    assert_eq!(error.name(), warning.name());
    assert_eq!(error.message(), warning.message());
    assert_eq!(error.counterpart(), warning.counterpart());
    assert_eq!(error.enabled_by_default(), warning.enabled_by_default());
    assert_eq!(
        error.mandatory_javac_warning(),
        warning.mandatory_javac_warning()
    );
    assert_eq!(error.suppression_names(), warning.suppression_names());
    assert_eq!(error.doclint_group(), warning.doclint_group());
    assert_eq!(error.tag(), warning.tag());
    assert_eq!(error.javac_lint(), warning.javac_lint());
    assert_eq!(error.javac_stage(), warning.javac_stage());
    assert_eq!(
        error_level::DiagnosticKind::from_code("J01999"),
        Some(error)
    );
    assert_eq!(
        warning_level::DiagnosticKind::from_code("J01999"),
        Some(warning)
    );
    assert_eq!(error.params(), warning.params());
}

/// Criterion 4, REQ-3418: `K01066` mirrors kotlinc's
/// `WRAPPED_LHS_IN_ASSIGNMENT`, a warning until the file enables
/// `ForbidParenthesizedLhsInAssignments` and an error once it does.
#[test]
fn a_feature_gated_level_follows_the_files_features() {
    let kind = DiagnosticKind::KWrappedLhsInAssignment;
    assert_eq!(
        kind.level_rule(),
        LevelRule::Gated {
            feature: "ForbidParenthesizedLhsInAssignments",
            before: Severity::Warning,
            after: Severity::Error,
        }
    );
    assert_eq!(kind.default_severity(), Severity::Warning);
    assert_eq!(kind.level(|_| false), Severity::Warning);
    assert_eq!(
        kind.level(|f| f == "ForbidParenthesizedLhsInAssignments"),
        Severity::Error
    );
    assert_eq!(kind.level(|f| f == "SomethingElse"), Severity::Warning);
}

/// A feature-gated descriptor names a Kotlin feature the project model can
/// turn on, so a file's arguments can reach its level, and only a Kotlin
/// descriptor depends on a Kotlin feature.
#[test]
fn every_gated_level_names_a_known_kotlin_feature() {
    for &kind in DiagnosticKind::ALL {
        if let LevelRule::Gated { feature, .. } = kind.level_rule() {
            assert_eq!(
                kind.language(),
                vlie_core::Language::Kotlin,
                "{}",
                kind.code()
            );
            assert!(
                vlie_core::kotlin_feature(feature).is_some(),
                "{} depends on {feature}, which KOTLIN_FEATURES doesn't list",
                kind.code()
            );
        }
    }
}

/// Criterion 5, REQ-3425: configuration silences a warning, and can't silence
/// an error whose compiler counterpart is an error. A feature-gated
/// diagnostic is silenced in a file where it is a warning and kept in one
/// where it is a compiler error.
#[test]
fn configuration_silences_warnings_and_never_compiler_errors() {
    let mut o = Overrides::default();
    for kind in [
        DiagnosticKind::KWrappedLhsInAssignment,
        DiagnosticKind::KOperatorRenamedOnImport,
        DiagnosticKind::KTailRecursionInTry,
        DiagnosticKind::TypeMismatch,
    ] {
        o.disabled_rules.insert(kind.code().to_string());
    }
    assert_eq!(o.resolve(DiagnosticKind::KOperatorRenamedOnImport), None);
    assert_eq!(o.resolve(DiagnosticKind::KTailRecursionInTry), None);
    assert_eq!(
        o.resolve(DiagnosticKind::TypeMismatch),
        Some(Severity::Error)
    );

    let gated = DiagnosticKind::KWrappedLhsInAssignment;
    let off = gated.level(|_| false);
    let on = gated.level(|f| f == "ForbidParenthesizedLhsInAssignments");
    assert!(gated.configurable_at(off));
    assert!(!gated.configurable_at(on));
    assert_eq!(o.resolve_at(gated, off), None);
    assert_eq!(o.resolve_at(gated, on), Some(Severity::Error));
    assert!(gated.suppressed_by_comment(gated.code(), off));
    assert!(!gated.suppressed_by_comment(gated.code(), on));
}

/// REQ-9200: a Kotlin diagnostic that mirrors a kotlinc warning is a warning,
/// because kotlinc's warnings never stop a build.
#[test]
fn kotlin_compiler_warnings_are_warnings() {
    for kind in [
        DiagnosticKind::KOperatorRenamedOnImport,
        DiagnosticKind::KTailRecursionInTry,
    ] {
        assert_eq!(
            kind.default_severity(),
            Severity::Warning,
            "{}",
            kind.code()
        );
        assert!(kind.configurable(), "{}", kind.code());
    }
}

/// REQ-8962 to REQ-8967: the declared-type advice for `Optional` and
/// collections is theme 43 advice with no javac counterpart, and every code
/// is off by default.
#[test]
fn declared_type_advice_is_default_off_theme_43() {
    use DiagnosticKind::*;

    for (kind, code, severity) in [
        (OptionalAsFieldOrParameterType, "J43001", Severity::Warning),
        (ReturnsNullInsteadOfEmpty, "J43002", Severity::Warning),
        (OptionalOfCollection, "J43003", Severity::Warning),
        (NestedOptionalType, "J43004", Severity::Warning),
        (OptionalAsCollectionElement, "J43005", Severity::Warning),
        (MutableStaticFinalCollection, "J43006", Severity::Hint),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.category(), Category::CollectionsArraysAndOptionals);
        assert_eq!(kind.counterpart(), Counterpart::VlieOnly);
        assert_eq!(kind.level_rule(), LevelRule::Fixed(severity), "{code}");
        assert!(!kind.enabled_by_default(), "{code}");
        assert!(kind.configurable(), "{code}");
    }
}

/// REQ-8975 to REQ-8980: the library-call advice is theme 54 advice with no
/// javac counterpart, and every code is off by default.
#[test]
fn library_call_advice_is_default_off_theme_54() {
    use DiagnosticKind::*;

    for (kind, code, severity) in [
        (TemporaryObjectOnStringParse, "J54001", Severity::Warning),
        (TemporaryObjectOnToString, "J54002", Severity::Warning),
        (ManualPrimitiveHashCode, "J54003", Severity::Warning),
        (HashOfHashCode, "J54004", Severity::Warning),
        (DoubleDateComparison, "J54005", Severity::Warning),
        (ManualHashCombination, "J54006", Severity::Hint),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.category(), Category::SimplifiableLibraryCalls);
        assert_eq!(kind.counterpart(), Counterpart::VlieOnly);
        assert_eq!(kind.level_rule(), LevelRule::Fixed(severity), "{code}");
        assert!(!kind.enabled_by_default(), "{code}");
        assert!(kind.configurable(), "{code}");
    }
}

/// A diagnostic carries the rewrite its quick fix applies without making it
/// part of the message.
#[test]
fn a_replacement_is_carried_beside_the_message() {
    let range = text_size::TextRange::new(4.into(), 9.into());
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::TemporaryObjectOnStringParse,
        range,
        ["Integer".into(), "intValue".into()],
    );
    assert_eq!(diagnostic.replacement(), None);
    let replacement = TextReplacement {
        range,
        text: "Integer.parseInt(s)".into(),
        title: "Call 'Integer.parseInt'".into(),
        names: Box::default(),
    };
    let fixed = diagnostic.clone().with_replacement(replacement.clone());
    assert_eq!(fixed.replacement(), Some(&replacement));
    assert_eq!(fixed.message(), diagnostic.message());
}

/// REQ-3433: each language uses the four levels. Information and hint
/// diagnostics are still few, so this records which (language, level) pairs
/// some default level fills, and a new pair has to be added here; the pair
/// no descriptor fills yet is Kotlin hints.
#[test]
fn default_levels_cover_the_recorded_pairs() {
    let filled: BTreeSet<(&str, Severity)> = DiagnosticKind::ALL
        .iter()
        .filter(|k| k.category() != Category::Internal)
        .map(|k| (&k.code()[..1], k.default_severity()))
        .collect();
    let expected: BTreeSet<(&str, Severity)> = [
        ("J", Severity::Error),
        ("J", Severity::Warning),
        ("J", Severity::Information),
        ("J", Severity::Hint),
        ("K", Severity::Error),
        ("K", Severity::Warning),
        ("K", Severity::Information),
    ]
    .into_iter()
    .collect();
    assert_eq!(filled, expected);
}

#[test]
fn j14006_is_named_record_instance_field() {
    let kind = DiagnosticKind::RecordInstanceField;
    assert_eq!(kind.code(), "J14006");
    assert_eq!(kind.name(), "RecordInstanceField");
    assert_eq!(kind.default_severity(), Severity::Error);
    assert_eq!(
        kind.message(),
        "field declarations in records cannot declare instance fields"
    );
}

/// A configurable diagnostic is off in a generated file by default, whatever
/// a more specific tier says, and a hard error is reported there anyway.
#[test]
fn generated_file_turns_configurable_diagnostics_off_by_default() {
    let lint = DiagnosticKind::KNullableTypeMultiple;
    let mut o = Overrides {
        origin: SourceOrigin::Generated,
        ..Overrides::default()
    };
    assert_eq!(o.resolve(lint), None);
    o.severity_overrides
        .insert(lint.code().to_string(), Severity::Error);
    assert_eq!(o.resolve(lint), None, "a per-rule level does not undo it");
    assert_eq!(
        o.resolve(DiagnosticKind::TypeMismatch),
        Some(Severity::Error),
        "a hard error is reported in a generated file"
    );
    o.disabled_rules
        .insert(DiagnosticKind::TypeMismatch.code().to_string());
    assert_eq!(
        o.resolve(DiagnosticKind::TypeMismatch),
        Some(Severity::Error),
        "configuration can't turn a hard error off in a generated file"
    );
}

/// With `[lint].generated` on, a generated file resolves as a written one.
#[test]
fn generated_file_resolves_as_a_written_one_when_the_setting_is_on() {
    let lint = DiagnosticKind::KNullableTypeMultiple;
    for configure in [
        |o: &mut Overrides| {
            o.severity_overrides.insert(
                DiagnosticKind::KNullableTypeMultiple.code().to_string(),
                Severity::Hint,
            );
        },
        |o: &mut Overrides| {
            o.disabled_rules
                .insert(DiagnosticKind::KNullableTypeMultiple.code().to_string());
        },
        |o: &mut Overrides| o.lint_default_severity = Some(Severity::Information),
        |_: &mut Overrides| {},
    ] {
        let mut written = Overrides::default();
        configure(&mut written);
        let mut generated = Overrides {
            origin: SourceOrigin::Generated,
            lint_generated: true,
            ..Overrides::default()
        };
        configure(&mut generated);
        assert_eq!(generated.resolve(lint), written.resolve(lint));
    }
}

/// A diagnostic whose level depends on a language feature is configurable in
/// a file where it is a warning and fixed in one where it is an error.
#[test]
fn generated_file_keeps_a_feature_dependent_diagnostic_that_is_an_error() {
    let kind = DiagnosticKind::KNullableTypeMultiple;
    let o = Overrides {
        origin: SourceOrigin::Generated,
        ..Overrides::default()
    };
    assert_eq!(o.resolve_at(kind, Severity::Error), Some(Severity::Error));
    assert_eq!(o.resolve_at(kind, Severity::Warning), None);
}

/// REQ-3415, REQ-7140: every declared suppression name is valid, does not
/// collide with a Vlie code, any javac lint category, or any kotlinc name of a
/// different kind, and resolves through `SuppressionIndex` to its declaring
/// kinds. Every advisory in themes 40–83 declares a preferred `Vlie` name.
#[test]
fn declared_suppression_names_are_valid_disjoint_and_indexed() {
    let all_codes: BTreeMap<&str, DiagnosticKind> =
        DiagnosticKind::ALL.iter().map(|&k| (k.code(), k)).collect();
    let mut javac_lints: BTreeMap<&str, Vec<DiagnosticKind>> = BTreeMap::new();
    let mut kotlinc_names: BTreeMap<String, Vec<DiagnosticKind>> = BTreeMap::new();

    for &kind in DiagnosticKind::ALL {
        if let Some(lint) = kind.javac_lint() {
            javac_lints.entry(lint).or_default().push(kind);
            if lint == "identity" {
                javac_lints.entry("synchronization").or_default().push(kind);
            }
        }
        if let Counterpart::Kotlinc(names) = kind.counterpart() {
            for &name in names {
                kotlinc_names
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .push(kind);
            }
        }
    }

    let index = SuppressionIndex::global();
    let mut total_declared = 0usize;

    for &kind in DiagnosticKind::ALL {
        if kind.category().kind() == Some(ThemeKind::Advisory) {
            assert!(
                kind.suppression_names()
                    .iter()
                    .any(|entry| entry.tool == SuppressionTool::Vlie),
                "advisory {} must declare a Vlie suppression name",
                kind.code()
            );
        }

        for entry in kind.suppression_names() {
            total_declared += 1;
            let name = entry.name;
            assert!(
                !name.is_empty()
                    && name.is_ascii()
                    && !name.chars().any(|c| c.is_whitespace() || c == ','),
                "{} declares invalid suppression name {name:?}",
                kind.code()
            );
            if entry.tool == SuppressionTool::Sonar {
                assert!(
                    name.starts_with("java:")
                        || name.starts_with("kotlin:")
                        || name.starts_with("squid:")
                        || name.starts_with("javasecurity:")
                        || name.starts_with("javabugs:"),
                    "{} declares unexpected Sonar key {name:?}",
                    kind.code()
                );
            }
            let mut tokens = vec![name.to_string()];
            if entry.tool == SuppressionTool::Detekt {
                let rule = super::suppression_index::detekt_rule_name(name).unwrap_or_else(|| {
                    panic!(
                        "{} detekt name {name:?} must use canonical detekt:<ruleset>:<RuleName>",
                        kind.code()
                    )
                });
                tokens.push(rule.to_string());
                tokens.push(format!("detekt:{rule}"));
                tokens.push(format!("detekt.{rule}"));
            }
            for token in &tokens {
                assert!(
                    !all_codes.contains_key(token.as_str()),
                    "{} declares suppression token {token:?}, which equals a Vlie code",
                    kind.code()
                );
                if let Some(lint_kinds) = javac_lints.get(token.as_str()) {
                    assert!(
                        lint_kinds.iter().all(|&other| other == kind),
                        "{} declares suppression token {token:?}, which collides with javac lint category of {:?}",
                        kind.code(),
                        lint_kinds
                    );
                }
                if let Some(kt_kinds) = kotlinc_names.get(&token.to_ascii_lowercase()) {
                    assert!(
                        kt_kinds.iter().all(|&other| other == kind),
                        "{} declares suppression token {token:?}, which collides with kotlinc name of {:?}",
                        kind.code(),
                        kt_kinds
                    );
                }
                assert!(
                    index
                        .declared_entries(token)
                        .iter()
                        .any(|&(declared, _)| declared == kind),
                    "the entries declared under {token:?} must hold {}",
                    kind.code()
                );
            }
        }
    }

    assert!(
        total_declared > 0,
        "at least the existing advisories must declare suppression names"
    );
}

/// REQ-3412: a non-configurable diagnostic (including a feature-gated
/// diagnostic at its error level) stays visible under every declared name,
/// every tool form, and `"all"`.
#[test]
fn non_configurable_diagnostics_ignore_all_suppression_names() {
    let mut all_probe_names: BTreeSet<String> = BTreeSet::from([
        "all".to_string(),
        "PMD".to_string(),
        "diktat".to_string(),
        "nullness:assignment".to_string(),
    ]);
    for &kind in DiagnosticKind::ALL {
        for entry in kind.suppression_names() {
            all_probe_names.insert(entry.name.to_string());
            match entry.tool {
                SuppressionTool::Pmd => {
                    all_probe_names.insert(format!("PMD.{}", entry.name));
                }
                SuppressionTool::Sonar => {
                    if let Some(id) = entry.name.strip_prefix("java:") {
                        all_probe_names.insert(format!("squid:{id}"));
                    }
                }
                SuppressionTool::Detekt => {
                    if let Some(rule) = super::suppression_index::detekt_rule_name(entry.name) {
                        all_probe_names.insert(rule.to_string());
                        all_probe_names.insert(format!("detekt:{rule}"));
                        all_probe_names.insert(format!("detekt.{rule}"));
                    }
                }
                SuppressionTool::CheckerFramework => {
                    all_probe_names.insert(format!("{}:assignment", entry.name));
                }
                _ => {}
            }
        }
    }

    let fixed_cases = [
        (
            DiagnosticKind::TypeMismatch,
            DiagnosticKind::TypeMismatch.default_severity(),
        ),
        (
            DiagnosticKind::ProjectModelStale,
            DiagnosticKind::ProjectModelStale.default_severity(),
        ),
        (
            DiagnosticKind::JInternalError,
            DiagnosticKind::JInternalError.default_severity(),
        ),
        (
            DiagnosticKind::KInternalError,
            DiagnosticKind::KInternalError.default_severity(),
        ),
        (
            DiagnosticKind::KWrappedLhsInAssignment,
            DiagnosticKind::KWrappedLhsInAssignment.level(|_| true),
        ),
    ];

    for (kind, base) in fixed_cases {
        assert!(!kind.configurable_at(base), "{} must be fixed", kind.code());
        let marker_tools = [
            SuppressionTool::Vlie,
            SuppressionTool::Pmd,
            SuppressionTool::Sonar,
            SuppressionTool::Semgrep,
            SuppressionTool::DeepSource,
            SuppressionTool::Checkstyle,
        ];
        for tool in marker_tools {
            assert!(!kind.suppressed_by_marker(tool, None, base));
            assert!(!kind.suppressed_by_marker(tool, Some(kind.code()), base));
        }
        for name in &all_probe_names {
            for tool in marker_tools {
                assert!(!kind.suppressed_by_marker(tool, Some(name), base));
            }
            assert!(
                !kind.suppressed_by_lint_or_code(name, base),
                "{} must ignore {name:?} in Java annotation",
                kind.code()
            );
            assert!(
                !kind.suppressed_by_kotlinc_or_code(name, base),
                "{} must ignore {name:?} in Kotlin annotation",
                kind.code()
            );
            assert!(
                !kind.suppressed_by_comment(name, base),
                "{} must ignore {name:?} in comment",
                kind.code()
            );
            assert!(
                !kind.suppressed_by_android_lint(name, base),
                "{} must ignore {name:?} in AndroidLint",
                kind.code()
            );
        }
    }
}

/// REQ-7140, SPC-0240, SPC-0250: declared names, tool-specific forms, case
/// sensitivity, `"all"`, `// noinspection`, and `@SuppressLint`.
#[test]
fn foreign_suppression_vocabularies_and_forms() {
    let unused_local = DiagnosticKind::UnusedLocalVariable;
    let dead_store = DiagnosticKind::DeadStore;
    let platform = DiagnosticKind::KPlatformTypeCoercion;
    let kt_import = DiagnosticKind::KUnusedImport;
    let static_access = DiagnosticKind::StaticAccessThroughInstance;
    let raw_type = DiagnosticKind::RawTypeUse;
    let kt_redundant = DiagnosticKind::KRedundantProjection;

    // Java @SuppressWarnings: Vlie, ErrorProne, PMD, SpotBugs, Sonar (java: & squid:), Eclipse.
    assert!(unused_local.suppressed_by_lint_or_code("unused", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("UnusedVariable", Severity::Warning));
    assert!(!unused_local.suppressed_by_lint_or_code("unusedvariable", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("PMD", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("PMD.UnusedLocalVariable", Severity::Warning));
    assert!(!unused_local.suppressed_by_lint_or_code("PMD.UnusedAssignment", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("java:S1481", Severity::Warning));
    assert!(unused_local.suppressed_by_lint_or_code("squid:S1481", Severity::Warning));
    assert!(!unused_local.suppressed_by_lint_or_code("java:s1481", Severity::Warning));

    assert!(dead_store.suppressed_by_lint_or_code("DLS_DEAD_LOCAL_STORE", Severity::Warning));
    assert!(dead_store.suppressed_by_lint_or_code("DLS", Severity::Warning));
    assert!(dead_store.suppressed_by_lint_or_code("PMD.UnusedAssignment", Severity::Warning));
    assert!(dead_store.suppressed_by_lint_or_code("squid:S1854", Severity::Warning));

    // Eclipse warning tokens on javac mirrors.
    assert!(static_access.suppressed_by_lint_or_code("static-access", Severity::Warning));
    assert!(static_access.suppressed_by_lint_or_code("static", Severity::Warning));
    assert!(!static_access.suppressed_by_lint_or_code("Static-Access", Severity::Warning));
    assert!(!raw_type.suppressed_by_lint_or_code("static-access", Severity::Warning));
    assert!(
        DiagnosticKind::UnusedTryResource.suppressed_by_lint_or_code("resource", Severity::Warning)
    );
    assert!(!raw_type.suppressed_by_lint_or_code("resource", Severity::Warning));
    assert!(
        DiagnosticKind::InternalProprietaryApiUse
            .suppressed_by_lint_or_code("restriction", Severity::Warning)
    );
    assert!(
        DiagnosticKind::RestrictedMethodUse
            .suppressed_by_lint_or_code("restriction", Severity::Warning)
    );
    assert!(!raw_type.suppressed_by_lint_or_code("restriction", Severity::Warning));

    // Kotlin @Suppress: NullAway, Checker Framework (checker and checker:key),
    // detekt (1.x/2.x, detekt:, detekt., exact detekt:<ruleset>:, rejects invented ruleset),
    // ktlint, diktat, Sonar kotlin:.
    assert!(platform.suppressed_by_kotlinc_or_code("NullAway", Severity::Warning));
    assert!(!platform.suppressed_by_kotlinc_or_code("nullaway", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("nullness", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("nullness:assignment", Severity::Warning));
    assert!(!platform.suppressed_by_kotlinc_or_code("tainting:assignment", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("HasPlatformType", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("detekt:HasPlatformType", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("detekt.HasPlatformType", Severity::Warning));
    assert!(
        platform.suppressed_by_kotlinc_or_code(
            "detekt:potential-bugs:HasPlatformType",
            Severity::Warning
        )
    );
    assert!(
        !platform
            .suppressed_by_kotlinc_or_code("detekt:invented:HasPlatformType", Severity::Warning)
    );
    assert!(!platform.suppressed_by_kotlinc_or_code("PMD", Severity::Warning));

    assert!(kt_import.suppressed_by_kotlinc_or_code("UnusedImport", Severity::Information));
    assert!(kt_import.suppressed_by_kotlinc_or_code("UnusedImports", Severity::Information));
    assert!(
        kt_import.suppressed_by_kotlinc_or_code("detekt:style:UnusedImport", Severity::Information)
    );
    assert!(
        !kt_import
            .suppressed_by_kotlinc_or_code("detekt:invented:UnusedImport", Severity::Information)
    );
    assert!(
        kt_import.suppressed_by_kotlinc_or_code(
            "ktlint:standard:no-unused-imports",
            Severity::Information
        )
    );
    assert!(kt_import.suppressed_by_kotlinc_or_code("UNUSED_IMPORT", Severity::Information));
    assert!(kt_import.suppressed_by_kotlinc_or_code("diktat", Severity::Information));
    assert!(kt_import.suppressed_by_kotlinc_or_code("kotlin:S1128", Severity::Information));
    assert!(!platform.suppressed_by_kotlinc_or_code("diktat", Severity::Warning));

    let kt_unused_var = DiagnosticKind::KUnusedVariable;
    assert!(kt_unused_var.suppressed_by_kotlinc_or_code("UnusedVariable", Severity::Warning));
    assert!(kt_unused_var.suppressed_by_kotlinc_or_code("unused", Severity::Warning));
    assert!(kt_unused_var.suppressed_by_kotlinc_or_code("detekt:style:unused", Severity::Warning));
    assert!(
        kt_unused_var
            .suppressed_by_kotlinc_or_code("detekt:style:UnusedVariable", Severity::Warning)
    );
    assert!(
        !kt_unused_var
            .suppressed_by_kotlinc_or_code("detekt:invented:UnusedVariable", Severity::Warning)
    );
    assert!(
        !kt_unused_var.suppressed_by_kotlinc_or_code("detekt:invented:unused", Severity::Warning)
    );

    // // noinspection: Vlie names, AndroidLint IDs, and codes only.
    assert!(unused_local.suppressed_by_comment("unused", Severity::Warning));
    assert!(unused_local.suppressed_by_comment("J50002", Severity::Warning));
    assert!(!unused_local.suppressed_by_comment("UnusedVariable", Severity::Warning));
    assert!(!unused_local.suppressed_by_comment("PMD.UnusedLocalVariable", Severity::Warning));
    assert!(!unused_local.suppressed_by_comment("all", Severity::Warning));
    assert!(platform.suppressed_by_comment("UnknownNullness", Severity::Warning));
    assert!(platform.suppressed_by_comment("nullness", Severity::Warning));
    assert!(!platform.suppressed_by_comment("NullAway", Severity::Warning));

    // @SuppressLint: AndroidLint IDs and codes only.
    assert!(platform.suppressed_by_android_lint("UnknownNullness", Severity::Warning));
    assert!(platform.suppressed_by_android_lint("K46001", Severity::Warning));
    assert!(!platform.suppressed_by_android_lint("NullAway", Severity::Warning));
    assert!(!raw_type.suppressed_by_android_lint("rawtypes", Severity::Warning));

    // "all": silences configurable vlie_only diagnostics, leaves javac & kotlinc mirrors visible.
    assert!(unused_local.suppressed_by_lint_or_code("all", Severity::Warning));
    assert!(platform.suppressed_by_kotlinc_or_code("all", Severity::Warning));
    assert!(!unused_local.suppressed_by_lint_or_code("ALL", Severity::Warning));
    assert!(!platform.suppressed_by_kotlinc_or_code("ALL", Severity::Warning));
    assert!(!raw_type.suppressed_by_lint_or_code("all", Severity::Warning));
    assert!(!kt_redundant.suppressed_by_kotlinc_or_code("all", Severity::Warning));

    // Sonar javasecurity:S / javabugs:S and exact Checker Framework checker:key forms.
    const EXTRA_SONAR_AND_CF: &[SuppressionName] = &[
        SuppressionName {
            tool: SuppressionTool::Sonar,
            name: "javasecurity:S2083",
        },
        SuppressionName {
            tool: SuppressionTool::Sonar,
            name: "javabugs:S6417",
        },
        SuppressionName {
            tool: SuppressionTool::CheckerFramework,
            name: "nullness:assignment",
        },
    ];
    let custom = SuppressionIndex::build_from([(unused_local, EXTRA_SONAR_AND_CF)]);
    assert!(custom.matches_annotation(unused_local, "javasecurity:S2083"));
    assert!(!custom.matches_annotation(dead_store, "javasecurity:S2083"));
    assert!(custom.matches_annotation(unused_local, "javabugs:S6417"));
    assert!(!custom.matches_annotation(dead_store, "javabugs:S6417"));
    assert!(custom.matches_annotation(unused_local, "nullness:assignment"));
    assert!(custom.matches_annotation(unused_local, "nullness"));
    assert!(!custom.matches_annotation(unused_local, "nullness:dereference"));
    assert!(!custom.matches_annotation(dead_store, "nullness"));
}

/// REQ-6227: the deciding group is the one whose setting gave the level, over
/// groups of different and of the same specificity.
#[test]
fn the_deciding_tier_names_the_winning_group() {
    let group = |name| DiagnosticGroup::parse(name).unwrap();
    let cases = [
        // The narrower group wins, whatever the levels.
        (
            DiagnosticKind::UnusedImport,
            [("all-advisories", Some(Severity::Error)), ("unused", None)],
            ("unused", None),
        ),
        (
            DiagnosticKind::KUnusedImport,
            [("unused", Some(Severity::Error)), ("kotlin/unused", None)],
            ("kotlin/unused", None),
        ),
        (
            DiagnosticKind::UncheckedOverrideReturn,
            [
                ("compiler-warnings", Some(Severity::Error)),
                ("xlint:unchecked", Some(Severity::Hint)),
            ],
            ("xlint:unchecked", Some(Severity::Hint)),
        ),
        // Of one specificity, the more severe level wins and loses to none.
        (
            DiagnosticKind::UnusedImport,
            [
                ("java/unused", Some(Severity::Hint)),
                ("java/advisories", Some(Severity::Warning)),
            ],
            ("java/advisories", Some(Severity::Warning)),
        ),
        (
            DiagnosticKind::UnusedImport,
            [
                ("java/unused", None),
                ("java/advisories", Some(Severity::Hint)),
            ],
            ("java/advisories", Some(Severity::Hint)),
        ),
        // Groups that agree: the first in group order.
        (
            DiagnosticKind::UnusedImport,
            [
                ("java/advisories", Some(Severity::Hint)),
                ("java/unused", Some(Severity::Hint)),
            ],
            ("java/unused", Some(Severity::Hint)),
        ),
    ];
    for (kind, settings, (winner, level)) in cases {
        let mut overrides = Overrides::default();
        for (name, setting) in settings {
            overrides.group_overrides.insert(group(name), setting);
        }
        assert_eq!(
            overrides.decide_at(kind, kind.default_severity()),
            SeverityDecision {
                level,
                tier: DecidingTier::Group(group(winner)),
            },
            "{settings:?}"
        );
    }
}

/// REQ-6227: a setting the file has by path decides before every project
/// setting, and is named apart from it.
#[test]
fn the_deciding_tier_names_the_settings_by_path() {
    let kind = DiagnosticKind::UnusedImport;
    let decide = |path: PathSettings| {
        let mut overrides = Overrides {
            path,
            ..Overrides::default()
        };
        overrides
            .severity_overrides
            .insert(kind.code().to_owned(), Severity::Error);
        overrides.decide_at(kind, kind.default_severity())
    };
    let entry = |levels: LevelTable| PathSettings::Overridden(Arc::from([Arc::new(levels)]));
    let unused = DiagnosticGroup::parse("unused").unwrap();
    let cases = [
        (
            PathSettings::Unmatched,
            Some(Severity::Error),
            DecidingTier::Rule,
        ),
        (PathSettings::Excluded, None, DecidingTier::Excluded),
        (
            entry(LevelTable {
                rules: BTreeMap::from([(kind.code().to_owned(), Some(Severity::Hint))]),
                ..LevelTable::default()
            }),
            Some(Severity::Hint),
            DecidingTier::PathOverride,
        ),
        (
            entry(LevelTable {
                categories: BTreeMap::from([(kind.category(), Some(Severity::Warning))]),
                ..LevelTable::default()
            }),
            Some(Severity::Warning),
            DecidingTier::PathOverride,
        ),
        (
            entry(LevelTable {
                groups: BTreeMap::from([(unused, None)]),
                ..LevelTable::default()
            }),
            None,
            DecidingTier::PathOverride,
        ),
    ];
    for (path, level, tier) in cases {
        assert_eq!(
            decide(path.clone()),
            SeverityDecision { level, tier },
            "{path:?}"
        );
    }
}

/// Marker membership is isolated by tool, including tools whose rule names
/// are represented in the catalog only as their diagnostics are implemented.
#[test]
fn marker_suppression_membership_is_tool_scoped() {
    use super::{SuppressionIndex, SuppressionName, SuppressionTool};
    const NAMES: &[SuppressionName] = &[
        SuppressionName {
            tool: SuppressionTool::Semgrep,
            name: "example.rule",
        },
        SuppressionName {
            tool: SuppressionTool::DeepSource,
            name: "JAVA-E0000",
        },
        SuppressionName {
            tool: SuppressionTool::Checkstyle,
            name: "UnusedImports",
        },
    ];
    let kind = DiagnosticKind::UnusedImport;
    let other = DiagnosticKind::UnusedLocalVariable;
    let index = SuppressionIndex::build_from([(kind, NAMES)]);
    for entry in NAMES {
        assert!(index.matches_marker(kind, entry.tool, None));
        assert!(index.matches_marker(kind, entry.tool, Some(entry.name)));
        assert!(!index.matches_marker(other, entry.tool, None));
        assert!(!index.matches_marker(kind, entry.tool, Some("unrelated")));
        assert!(!index.matches_marker(kind, SuppressionTool::Pmd, Some(entry.name)));
    }
}

#[test]
fn marker_suppression_aliases_share_annotation_vocabulary() {
    let kind = DiagnosticKind::UnusedLocalVariable;
    for (tool, bare, alias) in [
        (
            SuppressionTool::Pmd,
            "UnusedLocalVariable",
            "PMD.UnusedLocalVariable",
        ),
        (SuppressionTool::Sonar, "java:S1481", "squid:S1481"),
    ] {
        for name in [bare, alias] {
            assert!(kind.suppressed_by_lint_or_code(name, Severity::Warning));
            assert!(kind.suppressed_by_marker(tool, Some(name), Severity::Warning));
            assert!(!DiagnosticKind::UnusedImport.suppressed_by_marker(
                tool,
                Some(name),
                Severity::Information
            ));
            assert!(!kind.suppressed_by_marker(
                SuppressionTool::Checkstyle,
                Some(name),
                Severity::Warning
            ));
        }
    }
}
