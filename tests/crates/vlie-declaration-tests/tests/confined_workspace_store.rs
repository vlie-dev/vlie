// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The confined worker's process-wide filesystem scope is installed here,
//! in a dedicated test executable.

use vlie_test_support as _;

use vlie_item_tree::persist::{
    open_workspace_store_for_model_in, open_workspace_store_for_toolchain_in,
    open_workspace_store_in,
};

#[test]
fn a_confined_workspace_does_not_open_a_store() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let cache = root.join("cache");
    vlie_runtime::filesystem::install(root.clone(), vec![]).unwrap();
    assert!(open_workspace_store_in(&root, &cache, &[]).is_none());
    assert!(open_workspace_store_for_model_in(&root, &cache, 1, &[]).is_none());
    assert!(open_workspace_store_for_toolchain_in(&root, &cache, 1, None, None, &[]).is_none());
    assert!(!cache.exists());
}
