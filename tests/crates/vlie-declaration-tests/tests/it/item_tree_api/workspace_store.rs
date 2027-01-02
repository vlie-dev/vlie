// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_item_tree::persist::{
    ItemTreeIndex, directory_for_model, erased, open_workspace_store_for_toolchain_in,
    workspace_store_dir_for_toolchain,
};

#[test]
fn a_captured_workspace_opens_the_same_salted_store_twice() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let indexes = [erased::<ItemTreeIndex>()];
    assert_eq!(
        workspace_store_dir_for_toolchain(root.path(), 1, None, None),
        directory_for_model(root.path(), &vlie_core::user_cache_dir(), 1, None, None)
    );
    let open = || {
        open_workspace_store_for_toolchain_in(root.path(), cache.path(), 1, None, None, &indexes)
            .unwrap()
    };
    let first = open();
    let second = open();
    assert!(Arc::ptr_eq(first.shared(), second.shared()));
    assert_eq!(
        first.path().parent(),
        Some(
            directory_for_model(root.path(), cache.path(), 1, None, None)
                .canonicalize()
                .unwrap()
                .as_path()
        )
    );
}
