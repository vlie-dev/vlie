// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic delivery through a whole session: the `.vlie.toml` lint
//! configuration and the fields a published diagnostic carries.

use serde_json::{Value, json};

use crate::session::{TestClient, deadline, session_on};

/// The diagnostics of the first publish for `uri` that `wanted` accepts.
async fn published_until(
    client: &mut TestClient,
    uri: &str,
    wanted: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let deadline = deadline();
    loop {
        let published = client
            .notification_by("textDocument/publishDiagnostics", deadline)
            .await;
        if published["params"]["uri"] != json!(uri) {
            continue;
        }
        let diagnostics = published["params"]["diagnostics"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if wanted(&diagnostics) {
            return diagnostics;
        }
    }
}

/// A source with a redundant cast, which `-Xlint:cast` reports and javac
/// leaves off by default.
const REDUNDANT_CAST: &str = "class A { int f(int x) { return (int) x; } }\n";

/// REQ-9950: a `.vlie.toml` rule that turns on a check javac leaves off
/// reaches the server's analysis, so the editor shows it, with its tag and
/// documentation link for a client that declares them.
#[tokio::test]
async fn a_vlie_toml_rule_turns_an_off_by_default_check_on() {
    let config = (".vlie.toml", "[lint.rules]\n\"J29002\" = \"warning\"\n");
    let capabilities = json!({"textDocument": {"publishDiagnostics": {
        "tagSupport": {"valueSet": [1, 2]},
        "codeDescriptionSupport": true
    }}});
    let (mut client, _workspace, uris) =
        session_on(&[("A.java", REDUNDANT_CAST), config], capabilities).await;
    let shown = published_until(&mut client, &uris[0], |all| {
        all.iter().any(|d| d["code"] == "J29002")
    })
    .await;
    let cast = shown.iter().find(|d| d["code"] == "J29002").unwrap();
    assert_eq!(cast["tags"], json!([1]), "{cast}");
    assert_eq!(
        cast["codeDescription"]["href"], "https://vlie.dev/diagnostics/J29002",
        "{cast}"
    );
}

/// REQ-9950: a `.vlie.toml` rule set to `off` keeps a check the default
/// configuration runs from reaching the editor, and a client that declares
/// no tags or documentation links gets neither.
#[tokio::test]
async fn a_vlie_toml_rule_turns_a_check_off() {
    let source = ("A.java", "import java.util.List;\nclass A {}\n");
    let (mut client, _workspace, uris) = session_on(&[source], json!({})).await;
    let shown = published_until(&mut client, &uris[0], |all| !all.is_empty()).await;
    let unused = shown.iter().find(|d| d["code"] == "J50001").unwrap();
    assert!(
        unused.get("tags").is_none() && unused.get("codeDescription").is_none(),
        "{unused}"
    );

    let config = (".vlie.toml", "[lint.rules]\n\"J50001\" = \"off\"\n");
    let (mut client, _workspace, uris) = session_on(&[source, config], json!({})).await;
    // The document opens once indexing applied the configuration, so its
    // first publish is the configured one.
    let shown = published_until(&mut client, &uris[0], |_| true).await;
    assert!(shown.iter().all(|d| d["code"] != "J50001"), "{shown:?}");
}
