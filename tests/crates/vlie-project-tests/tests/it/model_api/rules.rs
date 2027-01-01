// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_diagnostics::{RuleParamValue, Severity};
use vlie_project_model::config::{ConfigError, InvalidSetting, RuleSetting, parse};

fn parse_str(content: &str) -> Result<vlie_project_model::Config, ConfigError> {
    parse(content, Path::new(".vlie.toml"))
}

#[test]
fn rejects_invalid_level_or_non_table_rule_value() {
    let err = parse_str("[lint.rules]\n\"J50001\" = 42\n").unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid { setting: InvalidSetting::InvalidRuleSetting { ref code, .. }, .. } if code == "J50001"
    ));

    for input in [
        "[lint.rules.\"J50001\"]\nlevel = \"bogus\"\n",
        "[lint.rules.\"J50001\"]\nlevel = 123\n",
        "[lint.rules.\"J50001\"]\nlevel = { nested = true }\n",
    ] {
        let err = parse_str(input).unwrap_err();
        assert!(
            matches!(err, ConfigError::Invalid { setting: InvalidSetting::InvalidRuleLevel { ref code, .. }, .. } if code == "J50001"),
            "for {input:?}, got {err:?}"
        );
        let msg = err.to_string();
        assert!(msg.contains(".level"), "missing key in message: {msg}");
        assert!(
            !msg.contains("or a table"),
            "level must not advertise a table: {msg}"
        );
    }
}

#[test]
fn passes_extension_rule_parameters_through_unchecked() {
    let config = parse_str(
        r#"
        [lint.rules."my-ext/R001"]
        level = "warning"
        threshold = 10
        strict = false
        pattern = "^foo"
        allow = ["a", "b"]
        empty = []
        "#,
    )
    .unwrap();

    assert_eq!(
        config.lint.rules.get("my-ext/R001"),
        Some(&RuleSetting::Severity(Severity::Warning))
    );
    let params = &config.lint.rule_params["my-ext/R001"];
    assert_eq!(params.get("threshold"), Some(&RuleParamValue::Int(10)));
    assert_eq!(params.get("strict"), Some(&RuleParamValue::Bool(false)));
    assert_eq!(
        params.get("pattern"),
        Some(&RuleParamValue::String("^foo".into()))
    );
    assert_eq!(
        params.get("allow"),
        Some(&RuleParamValue::List(
            vec!["a".into(), "b".into()].into_boxed_slice()
        ))
    );
    assert_eq!(
        params.get("empty"),
        Some(&RuleParamValue::List(Box::default()))
    );

    // Unsupported TOML value types still fail cleanly even for extension rules.
    let err = parse_str(
        r#"
        [lint.rules."my-ext/R001"]
        ratio = 0.5
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid { setting: InvalidSetting::InvalidRuleParam {
            ref code,
            ref param,
            ..
        }, .. } if code == "my-ext/R001" && param == "ratio"
    ));
}
