// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a configuration makes of every diagnostic group and theme, for
//! `vlie check --list-groups` (`SPC-0250`). It reads no source.

use rustc_hash::FxHashMap;
use serde::Serialize;
use vlie_diagnostics::{Category, DecidingTier, DiagnosticGroup, DiagnosticKind, Severity};
use vlie_project_model::{Config, RuleSetting};
use vlie_salsa::VlieDatabase;

/// The built-in groups and the themes of `[lint.categories]`, each with the
/// state of its configurable codes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LintListing {
    pub groups: Vec<ListedSet>,
    pub categories: Vec<ListedSet>,
}

/// One group or theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedSet {
    pub name: String,
    /// The level or `"off"` the set's own `.vlie.toml` entry gives, if it
    /// has one. It shows for a set with no member too.
    pub configured: Option<&'static str>,
    pub members: Vec<ListedCode>,
}

/// The state one code resolves to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedCode {
    pub code: &'static str,
    /// `"off"`, or the level the code reports at.
    pub level: &'static str,
    /// The `.vlie.toml` setting that decided `level`, or `default`.
    pub setting: String,
}

/// Lists every built-in group and theme as `config` resolves it for a written
/// file that no path glob selects, of a build that passes no compiler option.
#[must_use]
pub fn lint_listing(config: &Config) -> LintListing {
    let mut db = VlieDatabase::new();
    crate::apply_language_versions(&mut db, config);
    let versions = db
        .language_versions()
        .map(|versions| versions.default(&db))
        .unwrap_or_default();
    // No path glob selects the listed file, so skip `path_lints` construction.
    let diagnostics = crate::config::diagnostics_config_without_paths(&db, config);

    let mut by_kind: FxHashMap<&'static str, ListedCode> = FxHashMap::default();
    let mut by_category: FxHashMap<Category, Vec<ListedCode>> = FxHashMap::default();
    for &kind in DiagnosticKind::ALL {
        if !kind.configurable() {
            continue;
        }
        let decision = vlie_salsa::configured_state(&db, diagnostics, kind, &versions);
        let level = decision.level.map_or("off", level_name);
        let setting = match decision.tier {
            DecidingTier::Fixed => "compile error".to_owned(),
            DecidingTier::Generated => "[lint] generated".to_owned(),
            DecidingTier::Excluded => "[lint] exclude".to_owned(),
            DecidingTier::PathOverride => "[[lint.overrides]]".to_owned(),
            DecidingTier::Rule => format!("[lint.rules] \"{}\" = \"{level}\"", kind.code()),
            DecidingTier::Category => format!(
                "[lint.categories] {} = \"{level}\"",
                kind.category().slug().unwrap_or_default()
            ),
            DecidingTier::Group(group) => format!("[lint.groups] \"{group}\" = \"{level}\""),
            DecidingTier::LintDisabled => "[lint] enabled = false".to_owned(),
            DecidingTier::LintSeverity => format!("[lint] severity = \"{level}\""),
            DecidingTier::Default => "default".to_owned(),
        };
        let code = ListedCode {
            code: kind.code(),
            level,
            setting,
        };
        by_category
            .entry(kind.category())
            .or_default()
            .push(code.clone());
        by_kind.insert(kind.code(), code);
    }

    let groups = DiagnosticGroup::all()
        .map(|group| ListedSet {
            name: group.to_string(),
            configured: config.lint.groups.get(&group).copied().map(setting_name),
            members: group
                .members()
                .filter_map(|kind| by_kind.get(kind.code()).cloned())
                .collect(),
        })
        .collect();
    let categories = Category::ALL
        .iter()
        .filter_map(|category| Some((category, category.slug()?)))
        .map(|(category, slug)| ListedSet {
            name: slug.to_owned(),
            configured: config
                .lint
                .categories
                .get(category)
                .copied()
                .map(setting_name),
            members: by_category.remove(category).unwrap_or_default(),
        })
        .collect();
    LintListing { groups, categories }
}

fn setting_name(setting: RuleSetting) -> &'static str {
    match setting {
        RuleSetting::Off => "off",
        RuleSetting::Severity(severity) => level_name(severity),
    }
}

fn level_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "information",
        Severity::Hint => "hint",
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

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
}
