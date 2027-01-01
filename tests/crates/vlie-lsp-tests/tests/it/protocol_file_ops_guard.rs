// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_lsp_protocol::file_ops_guard::{FileOpsGuard, MAX_IN_FLIGHT};

#[test]
fn creation_guard_preserves_pending_paths_and_generations() {
    let path = PathBuf::from("src/New.java");
    let mut guard = FileOpsGuard::default();
    let first = guard.begin_did_create(path.clone()).unwrap();
    guard.clear_deleted(Path::new("src"));
    let second = guard.begin_did_create(path.clone()).unwrap();
    guard.finish_did_create(&[(path.clone(), first)]);
    assert!(guard.begin_did_create(path.clone()).is_none());
    guard.finish_did_create(&[(path.clone(), second)]);
    assert!(guard.begin_did_create(path.clone()).is_some());

    assert!(guard.begin_will_create(path.clone()));
    for index in 1..MAX_IN_FLIGHT {
        let other = PathBuf::from(format!("New{index}.kt"));
        assert!(guard.begin_will_create(other.clone()));
        assert!(guard.begin_did_create(other).is_some());
    }
    let overflow = PathBuf::from("Overflow.kt");
    assert!(!guard.begin_will_create(overflow.clone()));
    assert!(guard.begin_did_create(overflow).is_none());
    assert!(!guard.begin_will_create(path.clone()));
    assert!(guard.begin_did_create(path).is_none());
}
