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
