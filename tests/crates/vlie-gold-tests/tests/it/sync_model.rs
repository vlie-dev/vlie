// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{fs, path::Path};

use vlie_gold::sync_model::assert_model;

#[test]
fn sync_model_normalizes_nested_workspace_paths_and_orders_sources() {
    let model = serde_json::json!({"paths": ["/root", "/root/a", "/root\\b", "/rooted/c", "/other", 1, null], "nested": {"file": "/root/c"}});
    let normalized = serde_json::json!({"paths": ["{{workspace}}", "{{workspace}}/a", "{{workspace}}/b", "/rooted/c", "/other", 1, null], "nested": {"file": "{{workspace}}/c"}});
    let dir = tempfile::tempdir().unwrap();
    let sidecar = dir.path().join("model.gold");
    fs::write(dir.path().join("z.txt"), "last\n").unwrap();
    fs::create_dir(dir.path().join("a")).unwrap();
    fs::write(dir.path().join("a/first.txt"), "first").unwrap();
    let expected = format!(
        "## Source\n### a/first.txt\nfirst\n\n### z.txt\nlast\n\n## Model\n{}\n",
        serde_json::to_string_pretty(&normalized).unwrap()
    );
    fs::write(&sidecar, &expected).unwrap();
    assert_model(&sidecar, model, Path::new("/root"));
    assert_eq!(fs::read_to_string(&sidecar).unwrap(), expected);
}
