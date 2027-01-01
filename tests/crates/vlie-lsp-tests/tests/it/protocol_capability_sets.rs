// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_lsp_protocol::capabilities::CapabilityFilter;

#[test]
fn large_numeric_capability_sets_keep_distinct_supported_choices() {
    let filter = CapabilityFilter::new();
    let mut kinds = vec![Value::from(26); 10_000];
    kinds.extend([Value::from(5), Value::from(26), Value::from(u32::MAX)]);
    let mut operations = vec!["rename"; 10_000];
    operations.extend(["unknown", "create", "rename"]);
    filter.set_client(json!({"textDocument": {"documentSymbol": {"symbolKind": {"valueSet": kinds}}},
        "workspace": {"workspaceEdit": {"documentChanges": true, "resourceOperations": operations}}}));
    assert_eq!(
        filter.value_set(&["textDocument", "documentSymbol", "symbolKind"]),
        Some([Value::from(26), Value::from(5)].as_slice())
    );
    assert_eq!(filter.negotiated().resource_operations.len(), 2);
    assert!(filter.negotiated().takes_resource_operation("rename"));
    assert!(filter.negotiated().takes_resource_operation("create"));
    assert!(!filter.negotiated().takes_resource_operation("delete"));
}
