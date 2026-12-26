// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `[starlark]` table of `.vlie.toml`: repository rule directories and
//! script execution budgets (`SPC-0770`, `SPC-0330`).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use super::ConfigError;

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
            None => vlie_common::config_defaults::STARLARK_RULE_DIRS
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

pub(super) fn parse_section(raw: RawStarlarkSection) -> Result<StarlarkSection, ConfigError> {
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
) -> Result<Option<u64>, ConfigError> {
    match value {
        Some(value) if value == 0 || value > max => {
            Err(ConfigError::InvalidScriptBudget { key, value, max })
        }
        value => Ok(value),
    }
}

/// Validates one `[starlark].rule_dirs` entry: must be a non-empty relative
/// path that stays inside the project root (no absolute prefix or `..`).
fn validate_rule_dir(raw: String) -> Result<PathBuf, ConfigError> {
    if raw.is_empty() {
        return Err(ConfigError::InvalidRuleDir {
            path: raw,
            reason: "path must not be empty",
        });
    }
    if raw.contains('\0') {
        return Err(ConfigError::InvalidRuleDir {
            path: raw,
            reason: "path must not contain NUL bytes",
        });
    }
    let has_windows_drive =
        raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':';
    if Path::new(&raw).is_absolute()
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || has_windows_drive
    {
        return Err(ConfigError::InvalidRuleDir {
            path: raw,
            reason: "path must be relative to the project root",
        });
    }
    if raw.split(['/', '\\']).any(|segment| segment == "..")
        || Path::new(&raw).components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(ConfigError::InvalidRuleDir {
            path: raw,
            reason: "path must stay within the project root",
        });
    }
    Ok(PathBuf::from(raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, parse};

    fn parse_str(content: &str) -> Result<Config, ConfigError> {
        parse(content, Path::new(".vlie.toml"))
    }

    /// A budget is bounded at both ends: an untrusted workspace's file is
    /// read too, and zero would let nothing run.
    #[test]
    fn a_script_budget_stays_between_one_and_its_maximum() {
        let config = parse_str(
            "[starlark]\nscript_ticks = 5\nscript_heap_mb = 1024\nscript_deadline_seconds = 600\n",
        )
        .unwrap();
        assert_eq!(
            config.starlark,
            StarlarkSection {
                rule_dirs: None,
                script_ticks: Some(5),
                script_heap_mb: Some(MAX_SCRIPT_HEAP_MB),
                script_deadline_seconds: Some(MAX_SCRIPT_DEADLINE_SECONDS),
                unknown_keys: Vec::new(),
            }
        );
        for (line, bad) in [
            ("script_ticks = 0", "script_ticks"),
            ("script_ticks = 1000000001", "script_ticks"),
            ("script_heap_mb = 1025", "script_heap_mb"),
            ("script_deadline_seconds = 601", "script_deadline_seconds"),
        ] {
            assert!(
                matches!(
                    parse_str(&format!("[starlark]\n{line}\n")),
                    Err(ConfigError::InvalidScriptBudget { key, .. }) if key == bad
                ),
                "{line}"
            );
        }
    }

    /// REQ-8894: `[starlark].rule_dirs` parses relative directories, defaults
    /// to `[".vlie/rules"]`, and rejects empty, absolute, or escaping paths.
    #[test]
    fn starlark_rule_dirs_default_and_validation() {
        let default_cfg = parse_str("").unwrap();
        assert_eq!(default_cfg.starlark.rule_dirs, None);
        assert_eq!(
            default_cfg.starlark.effective_rule_dirs(),
            vec![PathBuf::from(".vlie/rules")]
        );

        let configured = parse_str(
            r#"
            [starlark]
            rule_dirs = [".vlie/rules", "tools/lint-rules"]
            "#,
        )
        .unwrap();
        assert_eq!(
            configured.starlark.effective_rule_dirs(),
            vec![
                PathBuf::from(".vlie/rules"),
                PathBuf::from("tools/lint-rules"),
            ]
        );

        let empty_list = parse_str("[starlark]\nrule_dirs = []\n").unwrap();
        assert_eq!(empty_list.starlark.rule_dirs, Some(Vec::new()));
        assert!(empty_list.starlark.effective_rule_dirs().is_empty());

        for bad in [
            "",
            "/etc/rules",
            "\\windows\\rules",
            "C:\\rules",
            "../outside",
            "a/../../outside",
            "a/../b",
            "..\\outside",
        ] {
            let toml_text = format!("[starlark]\nrule_dirs = [{bad:?}]\n");
            let err = parse_str(&toml_text).unwrap_err();
            assert!(
                matches!(err, ConfigError::InvalidRuleDir { ref path, .. } if path == bad),
                "expected InvalidRuleDir for {bad:?}, got {err:?}"
            );
        }

        assert!(matches!(
            parse_str("[starlark]\nrule_dirs = \".vlie/rules\"\n").unwrap_err(),
            ConfigError::Toml { .. }
        ));
    }

    /// REQ-3303: unknown keys in `[starlark]` are accepted and ignored so
    /// loading succeeds, while being recorded for configuration warnings.
    #[test]
    fn unknown_starlark_keys_are_accepted_and_reported_as_warnings() {
        let config = parse_str(
            r#"
            [starlark]
            rule_dir = ["tools/rules"]
            extra_flag = true
            script_ticks = 100
            "#,
        )
        .unwrap();
        assert_eq!(config.starlark.script_ticks, Some(100));
        assert_eq!(config.starlark.rule_dirs, None);
        assert_eq!(config.starlark.unknown_keys, vec!["extra_flag", "rule_dir"]);
        assert_eq!(
            config.starlark.unknown_key_warnings(),
            vec![
                "unknown key `extra_flag` in [starlark] is ignored",
                "unknown key `rule_dir` in [starlark] is ignored",
            ]
        );
    }
}
