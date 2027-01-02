// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_extension_starlark::{LoadError, RuleModule, manifest::MAX_SOURCE_BYTES};

/// REQ-1433: a repository rule file loads directly from Starlark source
/// with no manifest and no build step.
#[test]
fn rule_file_evaluates_without_manifest_or_build_step() {
    let source = r#"
RULE_ID = "team.no-println"

def check_name(name):
    return name == "println"

METADATA = struct(id = RULE_ID, severity = "warning")
"#;
    let loaded = RuleModule::load(".vlie/rules/no_println.star", source).unwrap();
    assert_eq!(loaded.name(), ".vlie/rules/no_println.star");
    assert_eq!(
        loaded.exported_names(),
        vec![
            SmolStr::new("METADATA"),
            SmolStr::new("RULE_ID"),
            SmolStr::new("check_name"),
        ]
    );
}

#[test]
fn rule_file_respects_size_depth_and_budget_limits() {
    let oversized = format!("#{}\n", "x".repeat(MAX_SOURCE_BYTES));
    assert!(matches!(
        RuleModule::load("big.star", &oversized),
        Err(LoadError::TooLarge)
    ));

    let deep = format!("X = {}{}\n", "[".repeat(600), "]".repeat(600));
    assert!(matches!(
        RuleModule::load("deep.star", &deep),
        Err(LoadError::TooDeep)
    ));

    let over_ticks = "X = [0 for i in range(2147483647) if False]\n";
    assert!(matches!(
        RuleModule::load("slow.star", over_ticks),
        Err(LoadError::Budget)
    ));

    let over_heap = "X = [0] * 4000000\n";
    assert!(matches!(
        RuleModule::load("mem.star", over_heap),
        Err(LoadError::Budget)
    ));
}

#[test]
fn rule_module_exports_public_names_and_reports_syntax_errors() {
    let module = RuleModule::load("relative.rule.star", "z = 1\n_hidden = 2\na = 3\n").unwrap();
    assert_eq!(module.exported_names(), ["a", "z"]);
    assert_eq!(module.name(), "relative.rule.star");
    assert!(format!("{module:?}").contains("relative.rule.star"));
    let result = RuleModule::load("broken.star", "X = [\n");
    assert!(matches!(result, Err(LoadError::Starlark(message)) if message.contains("broken.star")));
    assert!(
        RuleModule::load("empty.star", "# comment\n")
            .unwrap()
            .exported_names()
            .is_empty()
    );
}

#[test]
fn parser_source_size_limit_accepts_exactly_the_public_limit() {
    let source = format!("#{}", "x".repeat(MAX_SOURCE_BYTES - 1));
    assert!(vlie_extension_starlark::sandbox::parse("limit.star", &source).is_ok());
    assert!(matches!(
        vlie_extension_starlark::sandbox::parse("limit.star", &(source + "x")),
        Err(LoadError::TooLarge)
    ));
}

#[test]
fn generated_comments_and_quoted_tokens_do_not_add_expression_depth() {
    // These are syntax tokens in code and ordinary characters inside a
    // comment or string. Every generated file must parse at shallow depth.
    let chunks = ["[[", "((", "{{", "elif ", "lambda ", "\"", ":", "# comment"];
    for offset in 0..chunks.len() {
        let body: String = (0..600)
            .map(|index| chunks[(index + offset) % chunks.len()])
            .collect();
        let source = format!("#{body}\nX = '{body}'\n");
        assert!(
            vlie_extension_starlark::sandbox::parse("tokens.star", &source).is_ok(),
            "offset {offset}"
        );
    }
}
