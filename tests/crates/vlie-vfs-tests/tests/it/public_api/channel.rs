// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie_vfs::{ChangeKind, RawFileEvent, disk_channel};

fn event(name: &str) -> RawFileEvent {
    RawFileEvent {
        path: PathBuf::from(name),
        kind: ChangeKind::Modified,
    }
}

/// SPC-0140: every sender of one channel counts what a full channel
/// drops, and the receiver reads the same count.
#[test]
fn a_full_channel_counts_each_drop_across_senders() {
    let (tx, rx) = disk_channel(1);
    let other = tx.clone();
    assert!(tx.send(event("a.java")));
    assert!(!tx.send(event("b.java")));
    assert!(!other.send(event("c.java")));
    assert_eq!(tx.dropped(), 2);
    assert_eq!(rx.dropped(), 2);
}
