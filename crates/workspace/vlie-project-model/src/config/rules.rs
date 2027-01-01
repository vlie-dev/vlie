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
