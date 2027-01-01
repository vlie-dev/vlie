// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_project_model::config::{Config, ConfigError, InvalidSetting, parse};
use vlie_project_model::config::{
    MAX_SCRIPT_DEADLINE_SECONDS, MAX_SCRIPT_HEAP_MB, StarlarkSection,
};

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
                Err(ConfigError::Invalid { setting: InvalidSetting::InvalidScriptBudget { key, .. }, .. }) if key == bad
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
            matches!(err, ConfigError::Invalid { setting: InvalidSetting::InvalidRuleDir { ref path, .. }, .. } if path == bad),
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
