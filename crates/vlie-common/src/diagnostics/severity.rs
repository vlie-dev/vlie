// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use crate::diagnostics::path_lints::Setting;
use crate::diagnostics::{Category, Counterpart, DiagnosticGroup, DiagnosticKind, PathSettings};

/// The level of a diagnostic, in the Language Server Protocol's four levels
/// (REQ-3424). A configurable diagnostic's level can change at runtime through
/// [`SeverityOverrides::resolve`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
    Information,
    Hint,
}

/// Whether a person wrote a source file or the build generated it.
///
/// Generated source is indexed and its hard compilation errors are always
/// reported, but its configurable diagnostics are off unless `[lint].generated`
/// turns them on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SourceOrigin {
    /// A file a person edits.
    #[default]
    Written,
    /// A file a build step regenerates.
    Generated,
}

impl SourceOrigin {
    /// The level a file of this origin reports `kind` at with no configuration,
    /// where `base` is its level before any override, or `None` where it is
    /// off: `[lint].generated` is unset, so a generated file has no
    /// configurable diagnostic.
    pub fn unconfigured_level(self, kind: DiagnosticKind, base: Severity) -> Option<Severity> {
        (self == Self::Written || !kind.configurable_at(base)).then_some(base)
    }
}

/// The tier that decided a diagnostic's level in [`SeverityOverrides::decide_in`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecidingTier {
    /// The diagnostic isn't configurable at its level: a compiler error.
    Fixed,
    /// The file is generated and `[lint].generated` is unset.
    Generated,
    /// `[lint].exclude` selects the file.
    Excluded,
    /// A `[[lint.overrides]]` entry that selects the file.
    PathOverride,
    /// A `[lint.rules]` entry for the code.
    Rule,
    /// A `[lint.categories]` entry for the code's theme.
    Category,
    /// The `[lint.groups]` entry of this group.
    Group(DiagnosticGroup),
    /// `[lint].enabled = false`.
    LintDisabled,
    /// `[lint].severity`.
    LintSeverity,
    /// No configuration names the code.
    Default,
}

/// A diagnostic's level, `None` where it is off, and the tier that decided it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeverityDecision {
    pub level: Option<Severity>,
    pub tier: DecidingTier,
}

/// The configuration tiers a diagnostic's level resolves against, from the
/// most specific to the least: the settings `.vlie.toml` gives the file by
/// path, then the project's per-code disables and level overrides,
/// per-category disables and level overrides, `[lint.groups]` overrides (by
/// specificity: language-scoped/`xlint:` > tier > broad), and `.vlie.toml`'s
/// `[lint].enabled` and `[lint].severity`.
#[derive(Copy, Clone, Debug)]
pub struct SeverityOverrides<'a> {
    /// What `[lint].exclude` and `[[lint.overrides]]` say about the file.
    pub path: &'a PathSettings,
    /// Codes `[lint.rules]` turns off.
    pub disabled_rules: &'a BTreeSet<String>,
    /// Themes the configuration turns off as a whole.
    pub disabled_categories: &'a BTreeSet<Category>,
    /// Levels `[lint.rules]` gives single codes.
    pub severity_overrides: &'a BTreeMap<String, Severity>,
    /// Levels the configuration gives whole themes.
    pub category_overrides: &'a BTreeMap<Category, Severity>,
    /// `[lint.groups]` settings (`None` means `"off"`, `Some(level)` sets a
    /// severity).
    pub group_overrides: &'a BTreeMap<DiagnosticGroup, Option<Severity>>,
    /// `[lint].enabled`: `false` turns off every configurable diagnostic with
    /// no compiler counterpart that nothing more specific names.
    pub lint_enabled: bool,
    /// `[lint].severity`: the level of a configurable diagnostic nothing more
    /// specific names.
    pub lint_default_severity: Option<Severity>,
    /// `[lint].generated`: `true` leaves the configurable diagnostics of a
    /// generated file on, as they are in a written one.
    pub lint_generated: bool,
}

/// Combines two settings from groups of the same specificity tier: the more
/// severe level wins, and `None` (`"off"`) loses to any level.
fn more_severe(a: Option<Severity>, b: Option<Severity>) -> Option<Severity> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(severity), None) | (None, Some(severity)) => Some(severity),
        (None, None) => None,
    }
}

impl SeverityOverrides<'_> {
    /// Resolves the winning `[lint.groups]` setting for `kind`, or `None` if no
    /// configured group contains `kind`.
    ///
    /// A language-scoped or `xlint:` group outranks a tier group, which
    /// outranks a broad group. When two groups of the same tier both contain
    /// `kind`, the more severe level wins, and `"off"` (`None`) loses to any
    /// level.
    pub fn resolve_group_setting(
        group_overrides: &BTreeMap<DiagnosticGroup, Option<Severity>>,
        kind: DiagnosticKind,
    ) -> Option<Option<Severity>> {
        Self::winning_group(group_overrides, kind).map(|(_, setting)| setting)
    }

    /// [`resolve_group_setting`](Self::resolve_group_setting) with the group
    /// whose setting won. Of two groups that agree, the first is named.
    pub(super) fn winning_group(
        group_overrides: &BTreeMap<DiagnosticGroup, Option<Severity>>,
        kind: DiagnosticKind,
    ) -> Option<(DiagnosticGroup, Option<Severity>)> {
        if group_overrides.is_empty() {
            return None;
        }
        let mut best: Option<(DiagnosticGroup, Option<Severity>)> = None;
        for (&group, &setting) in group_overrides {
            if !group.contains(kind) {
                continue;
            }
            let rank = group.specificity_rank();
            best = match best {
                None => Some((group, setting)),
                Some((winner, current)) => {
                    let best_rank = winner.specificity_rank();
                    if rank < best_rank
                        || (rank == best_rank && more_severe(current, setting) != current)
                    {
                        Some((group, setting))
                    } else {
                        Some((winner, current))
                    }
                }
            };
        }
        best
    }

    /// The setting the file has by path for `kind`: a rule's, else its
    /// theme's, else its group's.
    fn path_override(&self, kind: DiagnosticKind) -> Option<Setting> {
        self.path
            .rule(kind)
            .or_else(|| self.path.category(&kind.category()))
            .or_else(|| self.path.group(kind))
    }

    /// Whether the configuration turns `kind` on where nothing else does, as
    /// for a code that is off by default: a rule entry gives it a level, or
    /// its winning group setting is one. A theme's level changes only the
    /// level of a diagnostic that is on.
    pub fn turns_on(&self, kind: DiagnosticKind) -> bool {
        let level = |setting: Option<Setting>| setting.flatten().is_some();
        let project_group = || Self::resolve_group_setting(self.group_overrides, kind);
        level(self.path.rule(kind))
            || self.severity_overrides.contains_key(kind.code())
            || level(self.path.group(kind).or_else(project_group))
    }

    /// Resolves the effective level of `kind` in a file where its level before
    /// any override is `base`, which the descriptor's level rule gives for the
    /// file's language features (REQ-3418). Returns `None` if the diagnostic
    /// is disabled.
    ///
    /// The settings the file has by path decide first: a file
    /// `[lint].exclude` selects has no configurable diagnostic, and then a
    /// `[[lint.overrides]]` rule, theme and group setting, in that order,
    /// each outranks every project setting. Within one of these tiers the
    /// last matching entry wins.
    ///
    /// The project tiers apply in order of specificity, and a per-code entry
    /// decides its code before any per-category entry: per-code disable, per-code
    /// override, per-category disable, per-category override, `[lint.groups]`
    /// (language-scoped/`xlint:` > tier > broad), the global
    /// `[lint].enabled`/`severity` fallback, then `base`.
    ///
    /// This is the level of a diagnostic a check reports. Whether a javac lint
    /// warning's check runs at all also depends on the compilation's `-Xlint`
    /// options, which `vlie_salsa::check_enabled` reads.
    ///
    /// A diagnostic that isn't [configurable](DiagnosticKind::configurable_at)
    /// at `base`, a compiler error, ignores every override and resolves to
    /// `base`: `.vlie.toml` cannot disable or downgrade a diagnostic for code
    /// that does not compile. A diagnostic whose level depends on a language
    /// feature is therefore configurable in a file where it is a warning and
    /// fixed in one where it is an error (REQ-3425).
    ///
    /// Category grouping lets a user toggle a whole user-facing theme (e.g.
    /// all nullability diagnostics) without naming every code. `[lint]` is the
    /// least specific tier, applied only when nothing more specific named or
    /// covered this code's category.
    pub fn resolve(&self, kind: DiagnosticKind, base: Severity) -> Option<Severity> {
        self.resolve_in(kind, base, SourceOrigin::Written)
    }

    /// [`resolve`](Self::resolve) in a file of `origin`.
    ///
    /// A configurable diagnostic in a generated file is off unless
    /// `[lint].generated` is on, whatever a more specific tier says: the user
    /// can't edit the code, so a warning about it is noise. A diagnostic that
    /// isn't configurable at `base` resolves to `base` in every file, and
    /// with `[lint].generated` on the file resolves as a written one does.
    pub fn resolve_in(
        &self,
        kind: DiagnosticKind,
        base: Severity,
        origin: SourceOrigin,
    ) -> Option<Severity> {
        self.decide_in(kind, base, origin).level
    }

    /// [`resolve_in`](Self::resolve_in) with the tier that decided the level.
    pub fn decide_in(
        &self,
        kind: DiagnosticKind,
        base: Severity,
        origin: SourceOrigin,
    ) -> SeverityDecision {
        let decided = |level, tier| SeverityDecision { level, tier };
        if !kind.configurable_at(base) {
            return decided(Some(base), DecidingTier::Fixed);
        }
        if origin == SourceOrigin::Generated && !self.lint_generated {
            return decided(None, DecidingTier::Generated);
        }

        if *self.path == PathSettings::Excluded {
            return decided(None, DecidingTier::Excluded);
        }
        if let Some(setting) = self.path_override(kind) {
            return decided(setting, DecidingTier::PathOverride);
        }

        let code = kind.code();
        let category = kind.category();

        if self.disabled_rules.contains(code) {
            return decided(None, DecidingTier::Rule);
        }
        if let Some(severity) = self.severity_overrides.get(code) {
            return decided(Some(*severity), DecidingTier::Rule);
        }
        if self.disabled_categories.contains(&category) {
            return decided(None, DecidingTier::Category);
        }
        if let Some(severity) = self.category_overrides.get(&category) {
            return decided(Some(*severity), DecidingTier::Category);
        }
        if let Some((group, setting)) = Self::winning_group(self.group_overrides, kind) {
            return decided(setting, DecidingTier::Group(group));
        }
        // `[lint].enabled = false` turns off the diagnostics with no compiler
        // counterpart and leaves the ones that mirror a compiler warning (REQ-3431).
        if !self.lint_enabled && kind.counterpart() == Counterpart::VlieOnly {
            return decided(None, DecidingTier::LintDisabled);
        }
        if let Some(severity) = self.lint_default_severity {
            return decided(Some(severity), DecidingTier::LintSeverity);
        }
        decided(Some(base), DecidingTier::Default)
    }
}
