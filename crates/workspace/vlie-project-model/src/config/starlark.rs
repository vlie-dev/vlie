// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `[starlark]` table of `.vlie.toml`: repository rule directories and
//! script execution budgets (`SPC-0770`, `SPC-0330`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use super::InvalidSetting;

/// The largest `[starlark].script_ticks`, a hundred times the default. A run
/// that uses it up takes minutes.
pub const MAX_SCRIPT_TICKS: u64 = 1_000_000_000;
/// The largest `[starlark].script_heap_mb`. The analysis shares the
/// process's memory with it.
pub const MAX_SCRIPT_HEAP_MB: u64 = 1024;
/// The largest `[starlark].script_deadline_seconds`, ten minutes. A caller
/// waits that long for a script that hangs.
pub const MAX_SCRIPT_DEADLINE_SECONDS: u64 = 600;

/// The `[starlark]` table: repository rule directories and the budgets of one
/// script run. `None` keeps each setting's default.
///
/// A cloned repository brings its own `.vlie.toml`, so rule directories must
/// stay inside the project root and each script budget has a maximum no file
/// can pass. Unknown keys are ignored during loading (`REQ-3303`) and recorded
/// in [`Self::unknown_keys`] so callers can report them as configuration
/// warnings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StarlarkSection {
    /// Directories relative to the project root searched for `*.star` rules.
    /// `None` defaults to `[".vlie/rules"]`.
    pub rule_dirs: Option<Vec<PathBuf>>,
    /// The most ticks a run may take, host calls included.
    pub script_ticks: Option<u64>,
    /// The most MiB a run may allocate.
    pub script_heap_mb: Option<u64>,
    /// The most seconds a run may last.
    pub script_deadline_seconds: Option<u64>,
    /// Unrecognized keys present in `[starlark]`, in sorted order, for
    /// non-fatal configuration diagnostics.
    pub unknown_keys: Vec<String>,
}

impl StarlarkSection {
    /// The configured rule directories, or the default `[".vlie/rules"]`
    /// when `[starlark].rule_dirs` is unset.
    #[must_use]
    pub fn effective_rule_dirs(&self) -> Vec<PathBuf> {
        match &self.rule_dirs {
            Some(dirs) => dirs.clone(),
            None => vlie_core::config_defaults::STARLARK_RULE_DIRS
                .iter()
                .map(PathBuf::from)
                .collect(),
        }
    }

    /// Warning messages for any unknown keys found in `[starlark]`.
    #[must_use]
    pub fn unknown_key_warnings(&self) -> Vec<String> {
        self.unknown_keys
            .iter()
            .map(|key| format!("unknown key `{key}` in [starlark] is ignored"))
            .collect()
    }
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct RawStarlarkSection {
    rule_dirs: Option<Vec<String>>,
    script_ticks: Option<u64>,
    script_heap_mb: Option<u64>,
    script_deadline_seconds: Option<u64>,
    #[serde(flatten)]
    unknown: BTreeMap<String, toml::Value>,
}

pub(super) fn parse_section(raw: RawStarlarkSection) -> Result<StarlarkSection, InvalidSetting> {
    let rule_dirs = raw
        .rule_dirs
        .map(|dirs| {
            dirs.into_iter()
                .map(validate_rule_dir)
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;

    Ok(StarlarkSection {
        rule_dirs,
        script_ticks: script_budget("script_ticks", raw.script_ticks, MAX_SCRIPT_TICKS)?,
        script_heap_mb: script_budget("script_heap_mb", raw.script_heap_mb, MAX_SCRIPT_HEAP_MB)?,
        script_deadline_seconds: script_budget(
            "script_deadline_seconds",
            raw.script_deadline_seconds,
            MAX_SCRIPT_DEADLINE_SECONDS,
        )?,
        unknown_keys: raw.unknown.into_keys().collect(),
    })
}

/// `value` when it is a budget `[starlark].{key}` may have.
fn script_budget(
    key: &'static str,
    value: Option<u64>,
    max: u64,
) -> Result<Option<u64>, InvalidSetting> {
    match value {
        Some(value) if value == 0 || value > max => {
            Err(InvalidSetting::InvalidScriptBudget { key, value, max })
        }
        value => Ok(value),
    }
}

/// Validates one `[starlark].rule_dirs` entry: must be a non-empty relative
/// path that stays inside the project root (no absolute prefix or `..`).
fn validate_rule_dir(raw: String) -> Result<PathBuf, InvalidSetting> {
    if let Err(reason) = super::validate_workspace_relative_path(&raw) {
        return Err(InvalidSetting::InvalidRuleDir { path: raw, reason });
    }
    Ok(PathBuf::from(raw))
}
