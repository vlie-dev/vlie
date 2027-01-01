// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use std::sync::Arc;
use vlie_core::{ContentHash, Language};
use vlie_project_model::RepoGroupId;
use vlie_workspace::{
    ContentInterner, InternerPartition, PartitionStats, SessionRetention, TenantId,
};

fn group(name: &str) -> RepoGroupId {
    vlie_project_model::repo_group_id(Path::new(name))
}

#[test]
fn interner_shares_within_partition_and_isolates_across_tenants_and_groups() {
    let interner = ContentInterner::new();
    let p1 = InternerPartition::new(TenantId::LOCAL, group("/repo-a"));
    let p2 = InternerPartition::new(TenantId::new(2), group("/repo-a"));
    let p3 = InternerPartition::new(TenantId::LOCAL, group("/repo-b"));

    let text = "class Shared {}";
    let hash = ContentHash::of(text);

    let e1 = interner.intern(p1, hash, Language::Java, Arc::from(text));
    let e1_again = interner.intern(p1, hash, Language::Java, Arc::from(text));
    assert!(Arc::ptr_eq(&e1, &e1_again));
    assert!(Arc::ptr_eq(&e1.content(), &e1_again.content()));

    let e_kotlin = interner.intern(p1, hash, Language::Kotlin, Arc::from(text));
    assert!(!Arc::ptr_eq(&e1, &e_kotlin));

    let e_tenant = interner.intern(p2, hash, Language::Java, Arc::from(text));
    assert!(!Arc::ptr_eq(&e1, &e_tenant));

    let e_group = interner.intern(p3, hash, Language::Java, Arc::from(text));
    assert!(!Arc::ptr_eq(&e1, &e_group));
}

#[test]
fn dropping_session_releases_unique_entries_and_keeps_shared_ones() {
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(TenantId::LOCAL, group("/repo-shared"));

    let shared_text = "class Common {}";
    let only_b_text = "class OnlyB {}";

    let mut session_a = SessionRetention::new(partition);
    let shared = interner.intern(
        partition,
        ContentHash::of(shared_text),
        Language::Java,
        Arc::from(shared_text),
    );
    session_a.retain(shared);
    assert_eq!(
        interner.partition_stats(partition),
        PartitionStats {
            live_entries: 1,
            shared_entries: 0,
        }
    );

    let mut session_b = SessionRetention::new(partition);
    let shared_b = interner.intern(
        partition,
        ContentHash::of(shared_text),
        Language::Java,
        Arc::from(shared_text),
    );
    let only_b = interner.intern(
        partition,
        ContentHash::of(only_b_text),
        Language::Java,
        Arc::from(only_b_text),
    );
    session_b.retain(shared_b);
    session_b.retain(only_b);
    assert_eq!(
        interner.partition_stats(partition),
        PartitionStats {
            live_entries: 2,
            shared_entries: 1,
        }
    );

    drop(session_b);
    assert_eq!(interner.prune(partition), 1);
    assert_eq!(interner.slot_count(partition), 1);
    assert_eq!(
        interner.partition_stats(partition),
        PartitionStats {
            live_entries: 1,
            shared_entries: 0,
        }
    );

    drop(session_a);
    assert_eq!(interner.prune(partition), 1);
    assert_eq!(interner.slot_count(partition), 0);
    assert_eq!(
        interner.partition_stats(partition),
        PartitionStats::default()
    );
}
