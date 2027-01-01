// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `[lint]` table of `.vlie.toml`: global toggles, `[lint].exclude`,
//! `[lint.groups]`, `[lint.categories]`, `[lint.rules]`, and
//! `[[lint.overrides]]` (`SPC-0770`, `SPC-0250`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use smol_str::SmolStr;

use vlie_diagnostics::{
    Category, DiagnosticGroup, PathGlobs, RuleParamSpec, RuleParamValue, Severity, UnknownGroup,
};

use super::{InvalidSetting, rules};

/// A per-code, per-category, or per-group `.vlie.toml` setting: either a
/// [`Severity`] or `"off"` (disabled entirely). Distinct from `Severity`
/// because "disabled" is not a runtime severity a diagnostic can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSetting {
    Severity(Severity),
    Off,
}

impl RuleSetting {
    /// The level the setting gives, or `None` for `"off"`.
    pub fn level(self) -> Option<Severity> {
        match self {
            Self::Severity(severity) => Some(severity),
            Self::Off => None,
        }
    }
}

/// One `[[lint.overrides]]` entry: the settings of the files its globs match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintOverride {
    /// Globs relative to the folder of the `.vlie.toml` that holds the entry.
    pub files: PathGlobs,
    /// `[lint.overrides.groups]` settings.
    pub groups: BTreeMap<DiagnosticGroup, RuleSetting>,
    /// Unrecognized names in `[lint.overrides.groups]`, in sorted order.
    pub unknown_groups: Vec<UnknownGroup>,
    /// `[lint.overrides.categories]` settings.
    pub categories: BTreeMap<Category, RuleSetting>,
    /// `[lint.overrides.rules]` settings.
    pub rules: BTreeMap<String, RuleSetting>,
}

/// The `[lint]` table, including its `[lint.groups]`, `[lint.categories]`, and
/// `[lint.rules]` subtables and its `[[lint.overrides]]` entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LintSection {
    pub enabled: Option<bool>,
    /// `[lint].generated`: whether configurable diagnostics, lints and compiler
    /// warnings, also run on generated source. `None` leaves them off there.
    pub generated: Option<bool>,
    /// `[lint].exclude`: files whose configurable diagnostics are off, as globs
    /// relative to the folder of the `.vlie.toml`.
    pub exclude: PathGlobs,
    pub severity: Option<Severity>,
    /// `[lint].baseline`: path to a JSON-lines baseline report, resolved
    /// relative to the `.vlie.toml` directory.
    pub baseline: Option<PathBuf>,
    /// Valid `[lint.groups]` overrides keyed by [`DiagnosticGroup`].
    pub groups: BTreeMap<DiagnosticGroup, RuleSetting>,
    /// Unrecognized group names present in `[lint.groups]`, in sorted order,
    /// for non-fatal configuration warnings with closest-match suggestions.
    pub unknown_groups: Vec<UnknownGroup>,
    pub categories: BTreeMap<Category, RuleSetting>,
    pub rules: BTreeMap<String, RuleSetting>,
    /// Per-rule parameters from `[lint.rules."<code>"]` tables, keyed by rule
    /// code and then parameter name.
    pub rule_params: BTreeMap<SmolStr, BTreeMap<SmolStr, RuleParamValue>>,
    /// `[[lint.overrides]]` entries, in file order.
    pub overrides: Vec<LintOverride>,
}

impl LintSection {
    /// Returns `true` when every project-wide severity and enablement field
    /// matches `other`, ignoring what a reload changes in place: per-rule
    /// parameters (`rule_params`), the baseline (`baseline`) and the settings
    /// by path (`exclude`, `overrides`). Unknown groups set nothing, so they
    /// are ignored too.
    pub fn same_severity_config(&self, other: &Self) -> bool {
        let Self {
            enabled,
            generated,
            exclude: _,
            severity,
            baseline: _,
            groups,
            unknown_groups: _,
            categories,
            rules,
            rule_params: _,
            overrides: _,
        } = self;
        enabled == &other.enabled
            && generated == &other.generated
            && severity == &other.severity
            && groups == &other.groups
            && categories == &other.categories
            && rules == &other.rules
    }

    /// Resolves `[lint].baseline` relative to the directory containing
    /// `config_path`, or returns `None` when no baseline is configured.
    #[must_use]
    pub fn baseline_path(&self, config_path: &Path) -> Option<PathBuf> {
        let path = self.baseline.as_ref()?;
        Some(match config_path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => vlie_core::join_path(dir, path),
            _ => path.clone(),
        })
    }

    /// Warning messages for any unknown group names found in `[lint.groups]`
    /// and in the groups of a `[[lint.overrides]]` entry.
    #[must_use]
    pub fn unknown_group_warnings(&self) -> Vec<String> {
        let project = self
            .unknown_groups
            .iter()
            .map(|unknown| format!("in [lint.groups]: {unknown}"));
        let by_path = self
            .overrides
            .iter()
            .enumerate()
            .flat_map(|(index, entry)| {
                entry.unknown_groups.iter().map(move |unknown| {
                    format!("in [[lint.overrides]] entry {}: {unknown}", index + 1)
                })
            });
        project.chain(by_path).collect()
    }
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawLintSection {
    enabled: Option<bool>,
    generated: Option<bool>,
    #[serde(default)]
    exclude: Vec<String>,
    severity: Option<String>,
    baseline: Option<String>,
    #[serde(default)]
    groups: BTreeMap<String, String>,
    #[serde(default)]
    categories: BTreeMap<String, String>,
    #[serde(default)]
    rules: BTreeMap<String, toml::Value>,
    #[serde(default)]
    overrides: Vec<RawLintOverride>,
}

/// The tables that set levels, for the project and for one override entry.
struct RawLevels {
    groups: BTreeMap<String, String>,
    categories: BTreeMap<String, String>,
    rules: BTreeMap<String, toml::Value>,
}

#[derive(Debug, Deserialize)]
struct RawLintOverride {
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    groups: BTreeMap<String, String>,
    #[serde(default)]
    categories: BTreeMap<String, String>,
    #[serde(default)]
    rules: BTreeMap<String, toml::Value>,
}

/// The validated content of [`RawLevels`].
struct Levels {
    groups: BTreeMap<DiagnosticGroup, RuleSetting>,
    unknown_groups: Vec<UnknownGroup>,
    categories: BTreeMap<Category, RuleSetting>,
    rules: BTreeMap<String, RuleSetting>,
    rule_params: BTreeMap<SmolStr, BTreeMap<SmolStr, RuleParamValue>>,
}

pub(super) fn parse_setting(raw: &str) -> Option<RuleSetting> {
    Some(match raw {
        "off" => RuleSetting::Off,
        "error" => RuleSetting::Severity(Severity::Error),
        "warning" => RuleSetting::Severity(Severity::Warning),
        "information" => RuleSetting::Severity(Severity::Information),
        "hint" => RuleSetting::Severity(Severity::Hint),
        _ => return None,
    })
}

pub(super) fn parse_section(
    raw: RawLintSection,
    schema_lookup: &impl Fn(&str) -> Option<&'static [RuleParamSpec]>,
) -> Result<LintSection, InvalidSetting> {
    let severity = raw
        .severity
        .map(|raw| match parse_setting(&raw) {
            Some(RuleSetting::Severity(severity)) => Ok(severity),
            _ => Err(InvalidSetting::InvalidGlobalSeverity { raw }),
        })
        .transpose()?;
    let exclude = PathGlobs::compile(raw.exclude).map_err(InvalidSetting::InvalidLintExclude)?;
    let Levels {
        groups,
        unknown_groups,
        categories,
        rules,
        rule_params,
    } = parse_levels(
        RawLevels {
            groups: raw.groups,
            categories: raw.categories,
            rules: raw.rules,
        },
        schema_lookup,
    )?;
    let overrides = raw
        .overrides
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            parse_override(entry, schema_lookup).map_err(|source| {
                InvalidSetting::InvalidLintOverride {
                    entry: index + 1,
                    source: Box::new(source),
                }
            })
        })
        .collect::<Result<_, _>>()?;

    let baseline = raw
        .baseline
        .map(|path| {
            if path.trim().is_empty() {
                return Err(InvalidSetting::InvalidBaseline {
                    path,
                    reason: "must not be empty",
                });
            }
            if path.contains('\0') {
                return Err(InvalidSetting::InvalidBaseline {
                    path,
                    reason: "must not contain NUL bytes",
                });
            }
            Ok(PathBuf::from(path))
        })
        .transpose()?;

    Ok(LintSection {
        enabled: raw.enabled,
        generated: raw.generated,
        exclude,
        severity,
        baseline,
        groups,
        unknown_groups,
        categories,
        rules,
        rule_params,
        overrides,
    })
}

fn parse_override(
    raw: RawLintOverride,
    schema_lookup: &impl Fn(&str) -> Option<&'static [RuleParamSpec]>,
) -> Result<LintOverride, InvalidSetting> {
    if raw.files.is_empty() {
        return Err(InvalidSetting::MissingOverrideFiles);
    }
    let files = PathGlobs::compile(raw.files).map_err(InvalidSetting::InvalidOverrideFiles)?;
    let Levels {
        groups,
        unknown_groups,
        categories,
        rules,
        rule_params,
    } = parse_levels(
        RawLevels {
            groups: raw.groups,
            categories: raw.categories,
            rules: raw.rules,
        },
        schema_lookup,
    )?;
    // Parameters configure a rule for the project; only levels vary by path.
    if let Some((code, params)) = rule_params.first_key_value() {
        return Err(InvalidSetting::InvalidRuleParam {
            code: code.to_string(),
            param: params
                .keys()
                .next()
                .map(SmolStr::to_string)
                .unwrap_or_default(),
            reason: "an override sets only the rule's level".to_owned(),
        });
    }
    Ok(LintOverride {
        files,
        groups,
        unknown_groups,
        categories,
        rules,
    })
}

fn parse_levels(
    raw: RawLevels,
    schema_lookup: &impl Fn(&str) -> Option<&'static [RuleParamSpec]>,
) -> Result<Levels, InvalidSetting> {
    let mut groups = BTreeMap::new();
    let mut unknown_groups = Vec::new();
    for (name, raw) in raw.groups {
        let Some(setting) = parse_setting(&raw) else {
            return Err(InvalidSetting::InvalidGroupSetting { group: name, raw });
        };
        match DiagnosticGroup::parse(&name) {
            Ok(group) => {
                groups.insert(group, setting);
            }
            Err(unknown) => {
                unknown_groups.push(unknown);
            }
        }
    }

    let mut categories = BTreeMap::new();
    for (slug, raw) in raw.categories {
        let category = Category::from_slug(&slug)
            .ok_or_else(|| InvalidSetting::UnknownCategory { slug: slug.clone() })?;
        let Some(setting) = parse_setting(&raw) else {
            return Err(InvalidSetting::InvalidCategorySetting { slug, raw });
        };
        categories.insert(category, setting);
    }

    let mut rules = BTreeMap::new();
    let mut rule_params = BTreeMap::new();
    for (code, raw) in raw.rules {
        rules::parse_rule_entry(code, raw, schema_lookup, &mut rules, &mut rule_params)?;
    }

    Ok(Levels {
        groups,
        unknown_groups,
        categories,
        rules,
        rule_params,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-3424: the third level is spelled `information`, as the Language
    /// Server Protocol spells it.
    #[test]
    fn rule_setting_accepts_information() {
        assert_eq!(
            parse_setting("information"),
            Some(RuleSetting::Severity(Severity::Information))
        );
        assert_eq!(parse_setting("suggestion"), None);
    }
}
