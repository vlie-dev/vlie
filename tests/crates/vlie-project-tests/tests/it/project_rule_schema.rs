// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_diagnostics::{
    DiagnosticKind, RuleParamSpec, RuleParamType, RuleParamValue, Severity,
};

use vlie_project_model::config::{ConfigError, InvalidSetting, RuleSetting, parse, parse_with_schema};

fn parse_str(content: &str) -> Result<vlie_project_model::config::Config, ConfigError> {
    parse(content, Path::new(".vlie.toml"))
}

#[test]
fn parses_rule_table_form_with_and_without_level() {
    const PROBE_SCHEMA: &[RuleParamSpec] = &[
        RuleParamSpec {
            name: "pattern",
            param_type: RuleParamType::String,
        },
        RuleParamSpec {
            name: "max",
            param_type: RuleParamType::Int,
        },
        RuleParamSpec {
            name: "strict",
            param_type: RuleParamType::Bool,
        },
        RuleParamSpec {
            name: "order",
            param_type: RuleParamType::List,
        },
    ];

    let config = parse_with_schema(
        r#"
        schema_version = 1

        [lint.rules]
        "J50001" = "hint"
        "K12012" = { level = "off" }

        [lint.rules."J60001"]
        level = "warning"
        pattern = "^[A-Z][a-zA-Z0-9]*$"
        max = 120
        strict = true
        order = ["public", "static", "final"]

        [lint.rules."J60002"]
        pattern = "^[a-z]+$"
        "#,
        Path::new(".vlie.toml"),
        |code| match code {
            "J60001" | "J60002" => Some(PROBE_SCHEMA),
            other => DiagnosticKind::from_code(other).map(DiagnosticKind::params),
        },
    )
    .unwrap();

    assert_eq!(
        config.lint.rules.get("J50001"),
        Some(&RuleSetting::Severity(Severity::Hint))
    );
    assert_eq!(config.lint.rules.get("K12012"), Some(&RuleSetting::Off));
    assert_eq!(
        config.lint.rules.get("J60001"),
        Some(&RuleSetting::Severity(Severity::Warning))
    );
    assert_eq!(config.lint.rules.get("J60002"), None);
    assert!(!config.lint.rule_params.contains_key("J50001"));
    assert!(!config.lint.rule_params.contains_key("K12012"));

    let j60001 = &config.lint.rule_params["J60001"];
    assert_eq!(
        j60001.get("pattern"),
        Some(&RuleParamValue::String("^[A-Z][a-zA-Z0-9]*$".into()))
    );
    assert_eq!(j60001.get("max"), Some(&RuleParamValue::Int(120)));
    assert_eq!(j60001.get("strict"), Some(&RuleParamValue::Bool(true)));
    assert_eq!(
        j60001.get("order"),
        Some(&RuleParamValue::List(
            vec!["public".into(), "static".into(), "final".into()].into_boxed_slice()
        ))
    );
    assert_eq!(
        config.lint.rule_params["J60002"].get("pattern"),
        Some(&RuleParamValue::String("^[a-z]+$".into()))
    );
}

#[test]
fn rejects_unknown_parameter_on_builtin_rule() {
    let err = parse_str(
        r#"
        [lint.rules."J50001"]
        level = "warning"
        unknown = true
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid { setting: InvalidSetting::InvalidRuleParam {
            ref code,
            ref param,
            ..
        }, .. } if code == "J50001" && param == "unknown"
    ));

    const PROBE_SCHEMA: &[RuleParamSpec] = &[RuleParamSpec {
        name: "pattern",
        param_type: RuleParamType::String,
    }];
    let err = parse_with_schema(
        r#"
        [lint.rules."J60001"]
        bogus = "x"
        "#,
        Path::new(".vlie.toml"),
        |code| (code == "J60001").then_some(PROBE_SCHEMA),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid { setting: InvalidSetting::InvalidRuleParam {
            ref code,
            ref param,
            ..
        }, .. } if code == "J60001" && param == "bogus"
    ));
}

#[test]
fn rejects_wrong_parameter_type_on_builtin_rule() {
    const PROBE_SCHEMA: &[RuleParamSpec] = &[
        RuleParamSpec {
            name: "pattern",
            param_type: RuleParamType::String,
        },
        RuleParamSpec {
            name: "max",
            param_type: RuleParamType::Int,
        },
        RuleParamSpec {
            name: "strict",
            param_type: RuleParamType::Bool,
        },
        RuleParamSpec {
            name: "order",
            param_type: RuleParamType::List,
        },
    ];

    for (snippet, bad_param, expected_reason) in [
        ("pattern = 42", "pattern", "expected string, found integer"),
        ("max = \"120\"", "max", "expected integer, found string"),
        ("strict = 1", "strict", "expected boolean, found integer"),
        (
            "order = \"public\"",
            "order",
            "expected list of strings, found string",
        ),
        (
            "order = [\"public\", 2]",
            "order",
            "expected list of strings, found array containing integer",
        ),
        ("max = 1.5", "max", "expected integer, found float"),
        (
            "pattern = { nested = true }",
            "pattern",
            "expected string, found table",
        ),
    ] {
        let input = format!("[lint.rules.\"J60001\"]\n{snippet}\n");
        let err = parse_with_schema(&input, Path::new(".vlie.toml"), |code| {
            (code == "J60001").then_some(PROBE_SCHEMA)
        })
        .unwrap_err();
        assert!(
            matches!(
                err,
                ConfigError::Invalid { setting: InvalidSetting::InvalidRuleParam {
                    ref code,
                    ref param,
                    ref reason,
                }, .. } if code == "J60001" && param == bad_param && reason == expected_reason
            ),
            "for {snippet:?}, got {err:?}"
        );
    }
}
