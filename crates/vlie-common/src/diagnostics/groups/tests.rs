// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{DiagnosticGroup, GroupLanguage, Tier, XlintCategory};
use crate::{Category, DiagnosticKind, Language, Severity, ThemeKind};

fn group(name: &str) -> DiagnosticGroup {
    DiagnosticGroup::parse(name).unwrap()
}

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
fn no_fixed_or_internal_code_is_in_any_group() {
    for group in DiagnosticGroup::all() {
        for kind in group.members() {
            assert!(kind.configurable(), "{group}: {}", kind.code());
            assert_ne!(kind.category(), Category::Internal, "{group}");
        }
    }
}

#[test]
fn every_xlint_group_matches_the_table() {
    let categories = XlintCategory::all();
    assert!(!categories.is_empty());
    for category in categories {
        let group = DiagnosticGroup::Xlint(category);
        assert!(group.members().next().is_some(), "{group}");
        for kind in group.members() {
            assert_eq!(kind.javac_lint(), Some(category.name()), "{group}");
        }
    }
    for kind in DiagnosticKind::ALL.iter().filter(|k| k.configurable()) {
        if let Some(category) = XlintCategory::of(*kind) {
            assert!(group(&format!("xlint:{}", category.name())).contains(*kind));
        }
    }
    for name in ["xlint:always", "xlint:-Xdoclint"] {
        assert!(DiagnosticGroup::parse(name).is_err(), "{name}");
    }
}

#[test]
fn every_name_parses_back_to_its_group() {
    let all: Vec<DiagnosticGroup> = DiagnosticGroup::all().collect();
    for &each in &all {
        assert_eq!(each.to_string().parse(), Ok(each));
    }
    let names: std::collections::BTreeSet<String> = all.iter().map(ToString::to_string).collect();
    assert_eq!(names.len(), all.len());
    for name in [
        "correctness",
        "java/style",
        "kotlin/advisories",
        "all-advisories",
        "compiler-warnings",
        "xlint:unchecked",
    ] {
        assert!(names.contains(name), "{name}");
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

#[test]
fn a_language_group_is_the_intersection() {
    for &tier in Tier::ALL {
        let both = DiagnosticGroup::Tier {
            tier,
            language: None,
        };
        for (language, of_kind) in [
            (GroupLanguage::Java, Language::Java),
            (GroupLanguage::Kotlin, Language::Kotlin),
        ] {
            let narrowed = DiagnosticGroup::Tier {
                tier,
                language: Some(language),
            };
            let expected: Vec<_> = both.members().filter(|k| k.language() == of_kind).collect();
            assert_eq!(
                narrowed.members().collect::<Vec<_>>(),
                expected,
                "{narrowed}"
            );
        }
    }
}

#[test]
fn compiler_warnings_and_advisories_are_disjoint() {
    let warnings = group("compiler-warnings");
    assert!(warnings.members().next().is_some());
    for kind in warnings.members() {
        assert_eq!(
            kind.default_severity(),
            Severity::Warning,
            "{}",
            kind.code()
        );
        assert!(!group("all-advisories").contains(kind), "{}", kind.code());
    }
    assert!(group("all-advisories").members().next().is_some());
}
