// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::{Category, DiagnosticGroup, DiagnosticKind, Severity, ThemeKind, Tier};

use std::collections::BTreeSet;


/// The decided theme numbers of each tier, stated apart from the table
/// under test.
const TIERS: &[(&str, &[u8])] = &[
    ("correctness", &[40, 41, 42, 43, 45]),
    ("suspicious", &[44, 47, 48, 49]),
    ("nullness", &[46]),
    ("unused", &[50, 51, 52, 53, 54]),
    ("style", &[60, 61, 62, 63, 64]),
    ("performance", &[70]),
    ("concurrency", &[71]),
    ("resources", &[72]),
    ("serialization", &[73]),
    ("security", &[74]),
    ("migration", &[80, 81]),
    ("javadoc", &[82]),
    ("design", &[83]),
];

/// The `javac_lint()` values that are no `-Xlint` category.
const NOT_XLINT: &[&str] = &[
    "always",
    "-Xdoclint",
    "-XDfind=diamond",
    "-XDfind=lambda",
    "-XDfind=local",
    "-XDfind=method",
    "-XDuseBeforeDeclarationWarning",
    "-XDwarnOnAccessToMembers",
];

/// Each group prefix and the code letters it admits.
const LANGUAGES: [(&str, &[char]); 3] =
    [("", &['J', 'K']), ("java/", &['J']), ("kotlin/", &['K'])];

fn group(name: &str) -> DiagnosticGroup {
    DiagnosticGroup::parse(name).unwrap()
}

/// Checks that `name` holds exactly the configurable codes `wanted` picks.
fn assert_members(name: &str, wanted: impl Fn(DiagnosticKind) -> bool) {
    let expected: Vec<_> = DiagnosticKind::ALL
        .iter()
        .copied()
        .filter(|&kind| kind.configurable() && wanted(kind))
        .collect();
    assert_eq!(
        group(name).members().collect::<Vec<_>>(),
        expected,
        "{name}"
    );
}

fn speaks(kind: DiagnosticKind, letters: &[char]) -> bool {
    kind.code().starts_with(letters)
}

fn xlint_categories() -> BTreeSet<&'static str> {
    DiagnosticKind::ALL
        .iter()
        .filter(|kind| kind.configurable())
        .filter_map(|kind| kind.javac_lint())
        .filter(|lint| !NOT_XLINT.contains(lint))
        .collect()
}

/// Covers the themes with no configurable code too, which member lists
/// can't see.
#[test]
fn every_advisory_theme_has_exactly_one_tier() {
    for theme in Category::ALL {
        let tiers = Tier::ALL
            .iter()
            .flat_map(|tier| tier.themes())
            .filter(|&listed| listed == theme)
            .count();
        let expected = usize::from(theme.kind() == Some(ThemeKind::Advisory));
        assert_eq!(tiers, expected, "{theme:?}");
    }
}

#[test]
fn a_tier_holds_the_codes_of_its_decided_themes() {
    for (prefix, letters) in LANGUAGES {
        for &(tier, themes) in TIERS {
            assert_members(&format!("{prefix}{tier}"), |kind| {
                let theme = kind.category().as_mm();
                theme.is_some_and(|mm| themes.contains(&mm)) && speaks(kind, letters)
            });
        }
    }
}

#[test]
fn an_advisory_group_holds_every_advisory_code_of_its_language() {
    for (name, (_, letters)) in ["all-advisories", "java/advisories", "kotlin/advisories"]
        .into_iter()
        .zip(LANGUAGES)
    {
        assert_members(name, |kind| {
            kind.category().as_mm().is_some_and(|mm| mm >= 40) && speaks(kind, letters)
        });
        assert!(group(name).members().next().is_some(), "{name}");
    }
}

#[test]
fn compiler_warnings_holds_every_configurable_compiler_warning() {
    assert_members("compiler-warnings", |kind| {
        kind.category().as_mm().is_some_and(|mm| mm < 40)
            && kind.default_severity() == Severity::Warning
    });
    assert!(group("compiler-warnings").members().next().is_some());
}

#[test]
fn an_xlint_group_holds_every_code_of_its_category() {
    let listed: BTreeSet<String> = DiagnosticGroup::all()
        .map(|group| group.to_string())
        .filter(|name| name.starts_with("xlint:"))
        .collect();
    let expected: BTreeSet<String> = xlint_categories()
        .iter()
        .map(|lint| format!("xlint:{lint}"))
        .collect();
    assert_eq!(listed, expected);
    for lint in xlint_categories() {
        assert_members(&format!("xlint:{lint}"), |kind| {
            kind.javac_lint() == Some(lint)
        });
    }
}

#[test]
fn no_fixed_or_internal_code_is_in_any_group() {
    for group in DiagnosticGroup::all() {
        for kind in group.members() {
            assert!(kind.configurable(), "{group}: {}", kind.code());
            assert!(
                kind.category().as_mm().is_some(),
                "{group}: {}",
                kind.code()
            );
        }
    }
}

#[test]
fn the_built_in_spellings_are_exactly_the_specified_ones() {
    let mut expected: BTreeSet<String> = [
        "all-advisories",
        "java/advisories",
        "kotlin/advisories",
        "compiler-warnings",
    ]
    .map(str::to_owned)
    .into();
    for (prefix, _) in LANGUAGES {
        expected.extend(TIERS.iter().map(|(tier, _)| format!("{prefix}{tier}")));
    }
    expected.extend(
        xlint_categories()
            .iter()
            .map(|lint| format!("xlint:{lint}")),
    );
    let all: Vec<String> = DiagnosticGroup::all().map(|g| g.to_string()).collect();
    assert_eq!(all.len(), expected.len(), "a spelling is listed twice");
    assert_eq!(all.into_iter().collect::<BTreeSet<_>>(), expected);
    for each in DiagnosticGroup::all() {
        assert_eq!(each.to_string().parse(), Ok(each));
    }
}

#[test]
fn a_name_outside_the_built_in_set_is_rejected() {
    for name in [
        "theme:style",
        "theme:nullness",
        "pack:spring",
        "plugin:spring",
        "advisories",
        "java/all-advisories",
        "java/compiler-warnings",
        "java/xlint:unchecked",
        "xlint:always",
        "xlint:-Xdoclint",
    ] {
        assert!(DiagnosticGroup::parse(name).is_err(), "{name}");
    }
}

#[test]
fn an_unknown_name_suggests_the_closest_one() {
    let error = DiagnosticGroup::parse("perfomance").unwrap_err();
    assert_eq!(error.suggestion, "performance");
    assert_eq!(
        error.to_string(),
        "unknown diagnostic group `perfomance`; did you mean `performance`?"
    );
    for (name, suggestion) in [
        ("Style", "style"),
        ("kotlin/nulness", "kotlin/nullness"),
        ("xlint:uncheked", "xlint:unchecked"),
    ] {
        let error = DiagnosticGroup::parse(name).unwrap_err();
        assert_eq!(error.suggestion, suggestion, "{name}");
    }
}
