// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie/textSearch` through a whole session (SPC-0270).

use serde_json::json;

use crate::session::session_on;

/// The search answers with every match's location in the scope asked: the
/// workspace by default, or one source root.
#[tokio::test]
async fn text_search_answers_in_the_scope_asked() {
    let files = [
        ("core/src/A.java", "class A { String clock; }\n"),
        ("app/src/B.java", "class B { String clock; }\n"),
    ];
    let (mut client, workspace, uris) = session_on(&files, json!({})).await;
    let everywhere = client
        .request(2, "vlie/textSearch", json!({"pattern": "clock"}))
        .await;
    let found = everywhere["result"].as_array().cloned().unwrap_or_default();
    assert_eq!(found.len(), 2, "{everywhere}");
    let root = vlie_lsp::uri::from_path(&workspace.path().join("core/src"));
    let scoped = client
        .request(
            3,
            "vlie/textSearch",
            json!({"pattern": "clock", "scope": {"sourceRoot": root.0}}),
        )
        .await;
    let found = scoped["result"].as_array().cloned().unwrap_or_default();
    assert_eq!(found.len(), 1, "{scoped}");
    assert_eq!(found[0]["uri"], json!(uris[0]), "{scoped}");
    assert_eq!(
        found[0]["range"],
        json!({"start": {"line": 0, "character": 17}, "end": {"line": 0, "character": 22}})
    );
    let invalid = client
        .request(4, "vlie/textSearch", json!({"pattern": "(unclosed"}))
        .await;
    assert_eq!(invalid["error"]["code"], -32602, "{invalid}");
}
