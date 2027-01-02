// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use vlie_diagnostics::*;

use crate::mm;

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
        .decide_in(
            DiagnosticKind::TypeMismatch,
            Severity::Error,
            SourceOrigin::Written
        )
        .level,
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
        overrides
            .decide_in(kind, kind.default_severity(), SourceOrigin::Written)
            .level,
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
        overrides
            .decide_in(kind, kind.default_severity(), SourceOrigin::Written)
            .level,
        Some(Severity::Warning)
    );

    let mut disabled_rules = BTreeSet::new();
    disabled_rules.insert(kind.code().to_string());
    assert_eq!(
        SeverityOverrides {
            disabled_rules: &disabled_rules,
            ..overrides
        }
        .decide_in(kind, kind.default_severity(), SourceOrigin::Written)
        .level,
        None,
        "a configurable code must still be disable-able"
    );
}

/// Resolve with all override maps empty and the global lint tier enabled at
/// its own default, except the fields a test populates.
pub(crate) struct Overrides {
    pub(crate) disabled_rules: BTreeSet<String>,
    pub(crate) disabled_categories: BTreeSet<Category>,
    pub(crate) severity_overrides: BTreeMap<String, Severity>,
    pub(crate) category_overrides: BTreeMap<Category, Severity>,
    pub(crate) group_overrides: BTreeMap<DiagnosticGroup, Option<Severity>>,
    pub(crate) lint_enabled: bool,
    pub(crate) lint_default_severity: Option<Severity>,
    pub(crate) lint_generated: bool,
    pub(crate) path: PathSettings,
    pub(crate) origin: SourceOrigin,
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
    pub(crate) fn resolve(&self, kind: DiagnosticKind) -> Option<Severity> {
        self.resolve_at(kind, kind.default_severity())
    }

    pub(crate) fn resolve_at(&self, kind: DiagnosticKind, base: Severity) -> Option<Severity> {
        self.decide_at(kind, base).level
    }

    pub(crate) fn decide_at(&self, kind: DiagnosticKind, base: Severity) -> SeverityDecision {
        self.settings().decide_in(kind, base, self.origin)
    }

    pub(crate) fn turns_on(&self, kind: DiagnosticKind) -> bool {
        self.settings().turns_on(kind)
    }

    fn settings(&self) -> SeverityOverrides<'_> {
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

/// ADR-0399 outcome 3: turning off one advisory theme never silences a
/// diagnostic that mirrors a compiler: each one resolves as it does with no
/// switch, on unless javac keeps it off by default (ADR-0394).
#[test]
fn an_advisory_theme_switch_keeps_every_compiler_mirror() {
    let advisory = Category::ALL
        .iter()
        .filter(|&theme| mm(theme).unwrap() >= 40);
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
