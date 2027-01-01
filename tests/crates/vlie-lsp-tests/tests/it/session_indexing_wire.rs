// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use std::sync::Arc;
use vlie_lsp_tests::wire::Wire;

#[tokio::test]
async fn review_shared_multi_root_progress_is_monotone() {
    let workspace = tempfile::tempdir().unwrap();
    let first = workspace.path().join("first");
    let second = workspace.path().join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    std::fs::write(first.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(second.join("B.kt"), "class B\n").unwrap();
    let mut wire = Wire::serve(|router| {
        router.state_mut().workspace.sharing =
            Some(vlie_lsp_workspace_indexing::WorkspaceSharing {
                interner: Arc::new(vlie_workspace::ContentInterner::new()),
                tenant: vlie_workspace::TenantId::LOCAL,
                find_sibling: Arc::new(|_, _| None),
                publish_sibling: Arc::new(|_, _| {}),
            });
    });
    wire.initialize_ready(
        json!({"processId": null, "rootUri": null, "trace": "messages",
            "workspaceFolders": [
                {"uri": vlie_lsp_session::uri::from_path(&first), "name": "first"},
                {"uri": vlie_lsp_session::uri::from_path(&second), "name": "second"}
            ], "capabilities": {"window": {"workDoneProgress": true}}
        }),
    )
    .await;
    let progress: Vec<_> = wire
        .seen()
        .iter()
        .filter(|message| message["method"] == "$/progress")
        .map(|message| &message["params"]["value"])
        .collect();
    assert_eq!(progress.first().unwrap()["kind"], "begin");
    assert_eq!(progress.last().unwrap()["kind"], "end");
    let percentages: Vec<_> = progress
        .iter()
        .filter_map(|value| value["percentage"].as_u64())
        .collect();
    assert_eq!(percentages.last(), Some(&100));
    assert!(
        percentages.windows(2).all(|pair| pair[0] <= pair[1]),
        "{percentages:?}"
    );
}
