// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parsing and schema validation for `[lint.rules]` entries in `.vlie.toml`.

use std::collections::BTreeMap;

use smol_str::SmolStr;
use vlie_diagnostics::{RuleParamSpec, RuleParamValue};

use super::{InvalidSetting, RuleSetting, parse_setting};

enum ParamValueError {
    NonStringArrayElement(&'static str),
    UnsupportedType(&'static str),
}

fn parse_param_value(value: toml::Value) -> Result<RuleParamValue, ParamValueError> {
    match value {
        toml::Value::Boolean(b) => Ok(RuleParamValue::Bool(b)),
        toml::Value::Integer(i) => Ok(RuleParamValue::Int(i)),
        toml::Value::String(s) => Ok(RuleParamValue::String(SmolStr::from(s))),
        toml::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    toml::Value::String(s) => out.push(SmolStr::from(s)),
                    other => {
                        return Err(ParamValueError::NonStringArrayElement(other.type_str()));
                    }
                }
            }
            Ok(RuleParamValue::List(out.into_boxed_slice()))
        }
        other => Err(ParamValueError::UnsupportedType(other.type_str())),
    }
}

pub(super) fn parse_rule_entry(
    code: String,
    raw: toml::Value,
    schema_lookup: &impl Fn(&str) -> Option<&'static [RuleParamSpec]>,
    rules: &mut BTreeMap<String, RuleSetting>,
    rule_params: &mut BTreeMap<SmolStr, BTreeMap<SmolStr, RuleParamValue>>,
) -> Result<(), InvalidSetting> {
    match raw {
        toml::Value::String(s) => {
            let Some(setting) = parse_setting(&s) else {
                return Err(InvalidSetting::InvalidRuleSetting { code, raw: s });
            };
            rules.insert(code, setting);
            Ok(())
        }
        toml::Value::Table(table) => {
            let schema = schema_lookup(&code);
            let mut params = BTreeMap::new();
            for (key, value) in table {
                if key == "level" {
                    let toml::Value::String(level_raw) = value else {
                        return Err(InvalidSetting::InvalidRuleLevel {
                            code,
                            raw: value.to_string(),
                        });
                    };
                    let Some(setting) = parse_setting(&level_raw) else {
                        return Err(InvalidSetting::InvalidRuleLevel {
                            code,
                            raw: level_raw,
                        });
                    };
                    rules.insert(code.clone(), setting);
                    continue;
                }
                let parsed = match schema {
                    Some(specs) => {
                        let Some(spec) = specs.iter().find(|spec| spec.name == key) else {
                            let reason = if specs.is_empty() {
                                "rule accepts no parameters".to_owned()
                            } else {
                                let allowed = specs
                                    .iter()
                                    .map(|spec| spec.name)
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                format!("unknown parameter; expected one of: {allowed}")
                            };
                            return Err(InvalidSetting::InvalidRuleParam {
                                code,
                                param: key,
                                reason,
                            });
                        };
                        let parsed = parse_param_value(value).map_err(|err| {
                            let reason = match err {
                                ParamValueError::NonStringArrayElement(found) => {
                                    format!(
                                        "expected {}, found array containing {found}",
                                        spec.param_type
                                    )
                                }
                                ParamValueError::UnsupportedType(found) => {
                                    format!("expected {}, found {found}", spec.param_type)
                                }
                            };
                            InvalidSetting::InvalidRuleParam {
                                code: code.clone(),
                                param: key.clone(),
                                reason,
                            }
                        })?;
                        if parsed.param_type() != spec.param_type {
                            return Err(InvalidSetting::InvalidRuleParam {
                                code,
                                param: key,
                                reason: format!(
                                    "expected {}, found {}",
                                    spec.param_type,
                                    parsed.param_type()
                                ),
                            });
                        }
                        parsed
                    }
                    None => parse_param_value(value).map_err(|err| {
                        let reason = match err {
                            ParamValueError::NonStringArrayElement(found) => {
                                format!("expected list of strings, found array containing {found}")
                            }
                            ParamValueError::UnsupportedType(found) => format!(
                                "expected boolean, integer, string, or list of strings, found {found}"
                            ),
                        };
                        InvalidSetting::InvalidRuleParam {
                            code: code.clone(),
                            param: key.clone(),
                            reason,
                        }
                    })?,
                };
                params.insert(SmolStr::from(key), parsed);
            }
            if !params.is_empty() {
                rule_params.insert(SmolStr::from(code), params);
            }
            Ok(())
        }
        other => Err(InvalidSetting::InvalidRuleSetting {
            code,
            raw: other.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use vlie_diagnostics::{
        DiagnosticKind, RuleParamSpec, RuleParamType, RuleParamValue, Severity,
    };

    use super::super::{ConfigError, InvalidSetting, RuleSetting, parse, parse_with_schema};

    fn parse_str(content: &str) -> Result<super::super::Config, ConfigError> {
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
}
