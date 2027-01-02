// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_diagnostics::*;

use crate::severity::Overrides;

/// One `[[lint.overrides]]` entry's settings.
fn entry(
    rules: &[(DiagnosticKind, Option<Severity>)],
    categories: &[(Category, Option<Severity>)],
    groups: &[(&str, Option<Severity>)],
) -> Arc<LevelTable> {
    Arc::new(LevelTable {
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
    let with = |entries: Vec<Arc<LevelTable>>| Overrides {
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

/// The tiers below a path: each is named when no more specific one applies.
#[test]
fn the_deciding_tier_names_each_project_setting() {
    let kind = DiagnosticKind::UnusedImport;
    let decide = |configure: fn(&mut Overrides)| {
        let mut overrides = Overrides::default();
        configure(&mut overrides);
        let decision = overrides.decide_at(kind, Severity::Information);
        (decision.tier, decision.level)
    };
    let code = || DiagnosticKind::UnusedImport.code().to_owned();
    assert_eq!(code(), "J50001");
    for (configure, tier, level) in [
        (
            (|_| {}) as fn(&mut Overrides),
            DecidingTier::Default,
            Some(Severity::Information),
        ),
        (
            |o| o.lint_default_severity = Some(Severity::Hint),
            DecidingTier::LintSeverity,
            Some(Severity::Hint),
        ),
        (
            |o| {
                o.lint_enabled = false;
                o.lint_default_severity = Some(Severity::Hint);
            },
            DecidingTier::LintDisabled,
            None,
        ),
        (
            |o| {
                o.category_overrides
                    .insert(Category::UnusedCode, Severity::Error);
            },
            DecidingTier::Category,
            Some(Severity::Error),
        ),
        (
            |o| {
                o.category_overrides
                    .insert(Category::UnusedCode, Severity::Error);
                o.disabled_categories.insert(Category::UnusedCode);
            },
            DecidingTier::Category,
            None,
        ),
        (
            |o| {
                o.severity_overrides
                    .insert("J50001".to_owned(), Severity::Hint);
                o.disabled_rules.insert("J50001".to_owned());
            },
            DecidingTier::Rule,
            None,
        ),
        (
            |o| o.origin = SourceOrigin::Generated,
            DecidingTier::Generated,
            None,
        ),
    ] {
        assert_eq!(decide(configure), (tier, level));
    }
    let fixed = Overrides::default().decide_at(DiagnosticKind::TypeMismatch, Severity::Error);
    assert_eq!(fixed.tier, DecidingTier::Fixed);
}

/// Two groups of one specificity that both say `"off"` leave it off, by the
/// first of them, and a broader group's level doesn't turn it on.
#[test]
fn groups_that_agree_on_off_leave_a_code_off() {
    let group = |name| DiagnosticGroup::parse(name).unwrap();
    let mut overrides = Overrides::default();
    for (name, setting) in [
        ("java/unused", None),
        ("java/advisories", None),
        ("unused", Some(Severity::Error)),
    ] {
        overrides.group_overrides.insert(group(name), setting);
    }
    let kind = DiagnosticKind::UnusedImport;
    let decision = overrides.decide_at(kind, Severity::Warning);
    assert_eq!(decision.level, None);
    assert_eq!(decision.tier, DecidingTier::Group(group("java/unused")));
    assert!(!overrides.turns_on(kind));
}

/// A code that is off by default runs once a rule or a group gives it a level.
/// A theme's level, and a setting that says `"off"`, don't turn it on.
#[test]
fn a_rule_or_a_group_turns_on_a_code_that_is_off_by_default() {
    let kind = DiagnosticKind::UnusedLocalVariable;
    assert!(!kind.enabled_by_default());
    let hint = Some(Severity::Hint);
    let group = |name: &str| DiagnosticGroup::parse(name).unwrap();
    let on = |overrides: &Overrides| overrides.turns_on(kind);
    assert!(!on(&Overrides::default()));

    let mut rule = Overrides::default();
    rule.severity_overrides
        .insert(kind.code().to_owned(), Severity::Hint);
    assert!(on(&rule));
    assert!(!rule.turns_on(DiagnosticKind::DeadStore));

    let mut themed = Overrides::default();
    themed
        .category_overrides
        .insert(kind.category(), Severity::Error);
    themed.lint_default_severity = Some(Severity::Error);
    assert!(!on(&themed));

    let mut grouped = Overrides::default();
    grouped.group_overrides.insert(group("unused"), hint);
    assert!(on(&grouped));
    grouped.group_overrides.insert(group("java/unused"), None);
    assert!(!on(&grouped), "the narrower group is off");

    let by_path = |entries: Vec<Arc<LevelTable>>, project: &[(&str, Option<Severity>)]| {
        let mut overrides = Overrides {
            path: PathSettings::Overridden(entries.into()),
            ..Overrides::default()
        };
        for &(name, setting) in project {
            overrides.group_overrides.insert(group(name), setting);
        }
        overrides
    };
    assert!(on(&by_path(vec![entry(&[(kind, hint)], &[], &[])], &[])));
    assert!(on(&by_path(
        vec![entry(&[], &[], &[("unused", hint)])],
        &[]
    )));
    assert!(!on(&by_path(
        vec![entry(&[(kind, None)], &[(kind.category(), hint)], &[])],
        &[]
    )));
    // A path's group setting stands in for the project's.
    let off = entry(&[], &[], &[("unused", None)]);
    assert!(!on(&by_path(vec![off], &[("java/unused", hint)])));
    let other = entry(&[], &[], &[("style", None)]);
    assert!(on(&by_path(vec![other], &[("java/unused", hint)])));
    assert!(!on(&Overrides {
        path: PathSettings::Excluded,
        ..Overrides::default()
    }));
}

/// With no configuration a written file has every diagnostic and a generated
/// one its compiler errors.
#[test]
fn a_generated_file_without_configuration_has_only_compiler_errors() {
    use SourceOrigin::{Generated, Written};

    assert_eq!(SourceOrigin::default(), Written);
    let warning = DiagnosticKind::KNullableTypeMultiple;
    let error = DiagnosticKind::TypeMismatch;
    for (origin, kind, base, level) in [
        (Written, warning, Severity::Warning, Some(Severity::Warning)),
        (Written, error, Severity::Error, Some(Severity::Error)),
        (Generated, warning, Severity::Warning, None),
        (Generated, warning, Severity::Error, Some(Severity::Error)),
        (Generated, error, Severity::Error, Some(Severity::Error)),
    ] {
        assert_eq!(origin.unconfigured_level(kind, base), level);
        let resolved = Overrides {
            origin,
            ..Overrides::default()
        };
        assert_eq!(resolved.resolve_at(kind, base), level);
    }
}

/// An entry raises something to an error when any of its three tables does.
#[test]
fn an_entry_sets_an_error_in_any_of_its_tables() {
    let kind = DiagnosticKind::UnusedImport;
    for (setting, expected) in [
        (Some(Severity::Error), true),
        (Some(Severity::Warning), false),
        (None, false),
    ] {
        for table in [
            entry(&[(kind, setting)], &[], &[]),
            entry(&[], &[(kind.category(), setting)], &[]),
            entry(&[], &[], &[("unused", setting)]),
        ] {
            assert_eq!(table.sets_error(), expected, "{table:?}");
        }
    }
    assert!(!LevelTable::default().sets_error());
}
