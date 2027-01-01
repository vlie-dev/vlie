// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_diagnostics::{Category, DiagnosticGroup, Severity};
use vlie_project_model::config::{Config, ConfigError, InvalidSetting, RuleSetting, parse};

fn parse_str(content: &str) -> Result<Config, ConfigError> {
    parse(content, Path::new(".vlie.toml"))
}

#[test]
fn parses_lint_global_tier() {
    let config = parse_str(
        r#"
        [lint]
        enabled = false
        severity = "warning"
        "#,
    )
    .unwrap();
    assert_eq!(config.lint.enabled, Some(false));
    assert_eq!(config.lint.severity, Some(Severity::Warning));
}

#[test]
fn parses_lint_generated_toggle() {
    let on = parse_str("[lint]\ngenerated = true\n").unwrap();
    assert_eq!(on.lint.generated, Some(true));
    let off = parse_str("[lint]\ngenerated = false\n").unwrap();
    assert_eq!(off.lint.generated, Some(false));
    assert_eq!(parse_str("[lint]\n").unwrap().lint.generated, None);
}

#[test]
fn rejects_a_non_boolean_lint_generated_toggle() {
    assert!(parse_str("[lint]\ngenerated = \"yes\"\n").is_err());
    assert!(parse_str("[lint]\ngenerated = 1\n").is_err());
}

#[test]
fn rejects_off_as_global_severity() {
    let err = parse_str(
        r#"
        [lint]
        severity = "off"
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::InvalidGlobalSeverity { .. },
            ..
        }
    ));
}

#[test]
fn parses_lint_groups() {
    let config = parse_str(
        r#"
        [lint.groups]
        style = "off"
        "java/performance" = "warning"
        security = "error"
        "xlint:unchecked" = "hint"
        "#,
    )
    .unwrap();
    assert_eq!(
        config
            .lint
            .groups
            .get(&DiagnosticGroup::parse("style").unwrap()),
        Some(&RuleSetting::Off)
    );
    assert_eq!(
        config
            .lint
            .groups
            .get(&DiagnosticGroup::parse("java/performance").unwrap()),
        Some(&RuleSetting::Severity(Severity::Warning))
    );
    assert_eq!(
        config
            .lint
            .groups
            .get(&DiagnosticGroup::parse("security").unwrap()),
        Some(&RuleSetting::Severity(Severity::Error))
    );
    assert_eq!(
        config
            .lint
            .groups
            .get(&DiagnosticGroup::parse("xlint:unchecked").unwrap()),
        Some(&RuleSetting::Severity(Severity::Hint))
    );
    assert!(config.lint.unknown_groups.is_empty());
}

#[test]
fn unknown_lint_group_warns_with_suggestion_and_still_loads() {
    let config = parse_str(
        r#"
        [lint.groups]
        perfomance = "warning"
        style = "off"
        "#,
    )
    .unwrap();
    assert_eq!(
        config
            .lint
            .groups
            .get(&DiagnosticGroup::parse("style").unwrap()),
        Some(&RuleSetting::Off)
    );
    assert_eq!(config.lint.groups.len(), 1);
    assert_eq!(config.lint.unknown_groups.len(), 1);
    assert_eq!(config.lint.unknown_groups[0].name, "perfomance");
    assert_eq!(config.lint.unknown_groups[0].suggestion, "performance");
    assert_eq!(
        config.lint.unknown_group_warnings(),
        vec![
            "in [lint.groups]: unknown diagnostic group `perfomance`; did you mean `performance`?"
        ]
    );
}

#[test]
fn rejects_invalid_group_setting() {
    let err = parse_str(
        r#"
        [lint.groups]
        style = "suggestion"
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::InvalidGroupSetting { .. },
            ..
        }
    ));

    let err = parse_str(
        r#"
        [lint.groups]
        perfomance = "bogus"
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::InvalidGroupSetting { .. },
            ..
        }
    ));
}

#[test]
fn parses_lint_categories() {
    let config = parse_str(
        r#"
        [lint.categories]
        nullability = "off"
        exhaustiveness = "warning"
        "#,
    )
    .unwrap();
    assert_eq!(
        config.lint.categories.get(&Category::Nullability),
        Some(&RuleSetting::Off)
    );
    assert_eq!(
        config.lint.categories.get(&Category::Exhaustiveness),
        Some(&RuleSetting::Severity(Severity::Warning))
    );
}

#[test]
fn rejects_unknown_category_slug() {
    let err = parse_str(
        r#"
        [lint.categories]
        not-a-real-category = "off"
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::UnknownCategory { .. },
            ..
        }
    ));
}

#[test]
fn rejects_invalid_category_setting() {
    let err = parse_str(
        r#"
        [lint.categories]
        nullability = "extremely-off"
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::InvalidCategorySetting { .. },
            ..
        }
    ));
}

#[test]
fn parses_lint_rules() {
    let config = parse_str(
        r#"
        [lint.rules]
        "J08001" = "warning"
        "K12012" = "off"
        "#,
    )
    .unwrap();
    assert_eq!(
        config.lint.rules.get("J08001"),
        Some(&RuleSetting::Severity(Severity::Warning))
    );
    assert_eq!(config.lint.rules.get("K12012"), Some(&RuleSetting::Off));
}

#[test]
fn parses_lint_exclude() {
    let config = parse_str("[lint]\nexclude = [\"**/generated/**\", \"src/test/**\"]\n").unwrap();
    for path in ["a/generated/A.java", "src/test/A.kt"] {
        assert!(config.lint.exclude.is_match(path), "{path}");
    }
    assert!(!config.lint.exclude.is_match("src/main/A.java"));
    assert!(parse_str("[lint]\n").unwrap().lint.exclude.is_empty());
    assert!(parse_str("[lint]\nexclude = \"src/**\"\n").is_err());
}

#[test]
fn rejects_an_invalid_exclude_glob() {
    for glob in ["src/[", "/src/**", "../src/**", ""] {
        let error = parse_str(&format!("[lint]\nexclude = [\"ok/**\", \"{glob}\"]\n")).unwrap_err();
        assert!(matches!(
            error,
            ConfigError::Invalid {
                setting: InvalidSetting::InvalidLintExclude(_),
                ..
            }
        ));
        let message = error.to_string();
        assert!(message.contains("[lint].exclude"), "{message}");
        assert!(message.contains(&format!("{glob:?}")), "{message}");
    }
}

#[test]
fn parses_lint_overrides_in_file_order() {
    let config = parse_str(
        r#"
        [lint.groups]
        style = "warning"

        [[lint.overrides]]
        files = ["**/src/test/**", "**/*Test.java"]
        [lint.overrides.groups]
        style = "off"

        [[lint.overrides]]
        files = ["legacy/**"]
        [lint.overrides.rules]
        "J50001" = "error"
        "K12012" = { level = "off" }
        [lint.overrides.categories]
        nullability = "hint"
        "#,
    )
    .unwrap();
    let style = DiagnosticGroup::parse("style").unwrap();
    assert_eq!(
        config.lint.groups[&style],
        RuleSetting::Severity(Severity::Warning)
    );
    let [tests, legacy] = config.lint.overrides.as_slice() else {
        panic!("two entries");
    };
    assert!(tests.files.is_match("app/src/test/A.kt"));
    assert_eq!(tests.groups[&style], RuleSetting::Off);
    assert!(tests.rules.is_empty() && tests.categories.is_empty());
    assert!(legacy.files.is_match("legacy/A.java"));
    assert_eq!(legacy.rules["J50001"].level(), Some(Severity::Error));
    assert_eq!(legacy.rules["K12012"].level(), None);
    assert_eq!(
        legacy.categories[&Category::Nullability],
        RuleSetting::Severity(Severity::Hint)
    );
}

/// Every error in an override names its entry, counted from one.
#[test]
fn an_invalid_override_names_its_entry() {
    for (body, expected) in [
        ("files = [\"src/[\"]", "\"src/[\""),
        ("files = [\"/src/**\"]", "\"/src/**\""),
        ("files = []", "`files`"),
        ("rules = { J50001 = \"off\" }", "`files`"),
        ("files = [\"a\"]\ngroups = { style = \"loud\" }", "\"loud\""),
        ("files = [\"a\"]\nrules = { J50001 = \"loud\" }", "\"loud\""),
        (
            "files = [\"a\"]\ncategories = { nope = \"off\" }",
            "\"nope\"",
        ),
        (
            "files = [\"a\"]\nrules = { \"my-ext/R1\" = { max = 1 } }",
            "\"max\"",
        ),
    ] {
        let error = parse_str(&format!(
            "[[lint.overrides]]\nfiles = [\"ok/**\"]\n[[lint.overrides]]\n{body}\n"
        ))
        .unwrap_err();
        assert!(
            matches!(
                error,
                ConfigError::Invalid {
                    setting: InvalidSetting::InvalidLintOverride { entry: 2, .. },
                    ..
                }
            ),
            "{body}: {error}"
        );
        let message = error.to_string();
        assert!(
            message.contains("[[lint.overrides]] entry 2") && message.contains(expected),
            "{message}"
        );
    }
}

#[test]
fn an_unknown_group_in_an_override_warns_with_its_entry() {
    let config =
        parse_str("[[lint.overrides]]\nfiles = [\"a/**\"]\ngroups = { perfomance = \"off\" }\n")
            .unwrap();
    assert_eq!(
        config.lint.unknown_group_warnings(),
        [
            "in [[lint.overrides]] entry 1: unknown diagnostic group `perfomance`; did you mean `performance`?"
        ]
    );
}

#[test]
fn rejects_invalid_rule_setting() {
    let err = parse_str(
        r#"
        [lint.rules]
        "J08001" = "not-a-severity"
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::InvalidRuleSetting { .. },
            ..
        }
    ));
}

#[test]
fn parses_lint_baseline_and_resolves_relative_to_config_dir() {
    let config = parse_str("[lint]\nbaseline = \".vlie/baseline.jsonl\"\n").unwrap();
    assert_eq!(
        config.lint.baseline,
        Some(PathBuf::from(".vlie/baseline.jsonl"))
    );
    assert_eq!(
        config.lint.baseline_path(Path::new("/repo/sub/.vlie.toml")),
        Some(PathBuf::from("/repo/sub/.vlie/baseline.jsonl"))
    );
    assert_eq!(
        config.lint.baseline_path(Path::new(".vlie.toml")),
        Some(PathBuf::from(".vlie/baseline.jsonl"))
    );

    let absolute = parse_str("[lint]\nbaseline = \"/shared/baseline.jsonl\"\n").unwrap();
    assert_eq!(
        absolute.lint.baseline_path(Path::new("/repo/.vlie.toml")),
        Some(PathBuf::from("/shared/baseline.jsonl"))
    );

    let unset = parse_str("[lint]\n").unwrap();
    assert_eq!(unset.lint.baseline, None);
    assert_eq!(
        unset.lint.baseline_path(Path::new("/repo/.vlie.toml")),
        None
    );
    assert!(config.lint.same_severity_config(&unset.lint));
}

#[test]
fn rejects_invalid_lint_baseline() {
    for raw in [
        "[lint]\nbaseline = \"\"\n",
        "[lint]\nbaseline = \"   \"\n",
        "[lint]\nbaseline = \"a\\u0000b.jsonl\"\n",
    ] {
        let err = parse_str(raw).unwrap_err();
        assert!(
            matches!(
                err,
                ConfigError::Invalid {
                    setting: InvalidSetting::InvalidBaseline { .. },
                    ..
                }
            ),
            "expected InvalidBaseline for {raw:?}, got {err:?}"
        );
    }
    assert!(matches!(
        parse_str("[lint]\nbaseline = 42\n").unwrap_err(),
        ConfigError::Toml { .. }
    ));
}

/// REQ-3424: the third level uses the Language Server Protocol spelling.
#[test]
fn rule_setting_accepts_information() {
    let config = parse_str("[lint.rules]\nJ50001 = 'information'\n").unwrap();
    assert_eq!(
        config.lint.rules.get("J50001"),
        Some(&RuleSetting::Severity(Severity::Information))
    );
    assert!(parse_str("[lint.rules]\nJ50001 = 'suggestion'\n").is_err());
}
