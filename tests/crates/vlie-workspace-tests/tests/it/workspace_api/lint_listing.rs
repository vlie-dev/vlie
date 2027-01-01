// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_diagnostics::{DiagnosticGroup, DiagnosticKind, Severity};
use vlie_project_model::{Config, RuleSetting};
use vlie_workspace::{ListedSet, lint_listing};

fn state(listing: &[ListedSet], set: &str, kind: DiagnosticKind) -> (&'static str, String) {
    let code = listing
        .iter()
        .find(|listed| listed.name == set)
        .and_then(|listed| listed.members.iter().find(|code| code.code == kind.code()))
        .unwrap_or_else(|| panic!("{} is in {set}", kind.code()));
    (code.level, code.setting.clone())
}

/// REQ-6227: the settings of some paths leave the listing as it is, because
/// it shows the state of a file none of them selects.
#[test]
fn a_listing_leaves_out_the_settings_by_path() {
    let config = vlie_project_model::parse(
        "[lint]\nexclude = [\"**\"]\n\n[[lint.overrides]]\nfiles = [\"**\"]\n\
         [lint.overrides.groups]\nunused = \"error\"\n",
        Path::new(".vlie.toml"),
    )
    .unwrap();
    assert!(!config.lint.exclude.is_empty() && config.lint.overrides.len() == 1);
    assert_eq!(lint_listing(&config), lint_listing(&Config::default()));
}

/// REQ-6227: each tier that can decide a code is named, and a code off by
/// default stays off under a theme level.
#[test]
fn a_listing_names_the_deciding_setting() {
    let unused = DiagnosticKind::UnusedImport;
    let off_by_default = DiagnosticKind::UnusedLocalVariable;
    let kotlin = DiagnosticKind::KUnusedImport;
    let theme = unused.category().slug().unwrap();

    let mut config = Config::default();
    let listing = lint_listing(&config);
    assert_eq!(
        state(&listing.groups, "unused", off_by_default),
        ("off", "default".to_owned())
    );

    config.lint.categories.insert(
        off_by_default.category(),
        RuleSetting::Severity(Severity::Hint),
    );
    let listing = lint_listing(&config);
    assert_eq!(
        state(&listing.groups, "unused", off_by_default),
        ("off", "default".to_owned())
    );
    config.lint.categories.clear();

    let group = DiagnosticGroup::parse("kotlin/unused").unwrap();
    config.lint.groups.insert(group, RuleSetting::Off);
    config.lint.severity = Some(Severity::Hint);
    let listing = lint_listing(&config);
    assert_eq!(
        state(&listing.groups, "unused", kotlin),
        (
            "off",
            "[lint.groups] \"kotlin/unused\" = \"off\"".to_owned()
        )
    );
    assert_eq!(
        state(&listing.categories, theme, unused),
        ("hint", "[lint] severity = \"hint\"".to_owned())
    );

    config
        .lint
        .categories
        .insert(unused.category(), RuleSetting::Off);
    let listing = lint_listing(&config);
    assert_eq!(
        state(&listing.categories, theme, unused),
        ("off", format!("[lint.categories] {theme} = \"off\""))
    );

    config
        .lint
        .rules
        .insert(unused.code().to_owned(), RuleSetting::Off);
    let listing = lint_listing(&config);
    assert_eq!(
        state(&listing.groups, "unused", unused),
        ("off", "[lint.rules] \"J50001\" = \"off\"".to_owned())
    );

    let mut config = Config::default();
    config.lint.enabled = Some(false);
    let listing = lint_listing(&config);
    assert_eq!(
        state(&listing.groups, "unused", unused),
        ("off", "[lint] enabled = false".to_owned())
    );
}
