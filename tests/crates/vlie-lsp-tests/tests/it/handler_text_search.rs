// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp::text_search::{ScopeParam, TextSearchParams};

#[test]
fn a_scope_parses_from_its_wire_spelling() {
    let parse = |value: serde_json::Value| -> TextSearchParams {
        serde_json::from_value(value).unwrap()
    };
    let plain = parse(serde_json::json!({"pattern": "a"}));
    assert_eq!(plain.scope, ScopeParam::Workspace);
    assert_eq!(plain.limit, None);
    let deps = parse(serde_json::json!({"pattern": "a", "scope": "workspaceAndDeps"}));
    assert_eq!(deps.scope, ScopeParam::WorkspaceAndDeps);
    let root = parse(serde_json::json!({
        "pattern": "a", "scope": {"sourceRoot": "file:///w/src"}, "limit": 3
    }));
    assert_eq!(
        root.scope.to_scope(),
        Some(vlie_ide_symbol_queries::SearchScope::SourceRoot(
            "/w/src".into()
        ))
    );
    assert_eq!(root.limit, Some(3));
}
