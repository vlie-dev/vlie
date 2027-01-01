// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_item_tree::persist::{
    ItemTreeIndex, erased, open_workspace_store, open_workspace_store_in, workspace_store_dir,
};

#[test]
fn default_workspace_store_opens_the_same_salted_store_as_explicit_cache() {
    let root = tempfile::tempdir().unwrap();
    let indexes = [erased::<ItemTreeIndex>()];
    let default = open_workspace_store(root.path(), &indexes).unwrap();
    let explicit =
        open_workspace_store_in(root.path(), &vlie_core::user_cache_dir(), &indexes).unwrap();
    assert!(Arc::ptr_eq(default.shared(), explicit.shared()));
    assert_eq!(
        default.path().parent(),
        Some(
            workspace_store_dir(root.path())
                .canonicalize()
                .unwrap()
                .as_path()
        )
    );
}
