// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_runtime::archive_memo::ArchiveMemo;

#[test]
fn archive_memo_does_not_retain_a_transient_result() {
    let memo = ArchiveMemo::new(1);
    assert_eq!(memo.get_or_init_if(1, || 2, |_| false), 2);
    assert_eq!(memo.get_or_init(1, || 3), 3);
}
