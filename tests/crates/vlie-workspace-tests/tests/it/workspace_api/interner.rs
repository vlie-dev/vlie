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

/// One session retaining the same content twice is not counted as sharing.
#[test]
fn a_session_retains_each_content_key_once() {
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(TenantId::LOCAL, group("/repo"));
    assert_eq!(interner.prune(partition), 0);
    let text = "class Shared {}";
    let entry = interner.intern(
        partition,
        ContentHash::of(text),
        Language::Java,
        Arc::from(text),
    );
    let mut session = SessionRetention::new(partition);
    assert_eq!(session.partition(), partition);
    session.retain(Arc::clone(&entry));
    session.retain(entry);
    assert_eq!(
        interner.partition_stats(partition),
        PartitionStats {
            live_entries: 1,
            shared_entries: 0
        }
    );
    drop(session);
    assert_eq!(interner.prune(partition), 1);
    assert_eq!(interner.prune(partition), 0);
}

/// Two parser entry points for the same Java text use different immutable
/// tree slots, and repeated artifact installation preserves the first value.
#[test]
fn interner_keeps_java_module_and_ordinary_tree_slots_separate() {
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(TenantId::LOCAL, group("/repo"));
    let text = "module m {}";
    let entry = interner.intern(
        partition,
        ContentHash::of(text),
        Language::Java,
        Arc::from(text),
    );
    let shared = entry.shared_content();
    let ordinary: Arc<dyn std::any::Any + Send + Sync> = Arc::new("ordinary");
    let descriptor: Arc<dyn std::any::Any + Send + Sync> = Arc::new("module");
    assert!(!entry.has_item_tree(Path::new("A.java")));
    assert!(!entry.has_item_tree(Path::new("module-info.java")));
    shared.artifacts.set_item_tree(false, Arc::clone(&ordinary));
    assert!(entry.has_item_tree(Path::new("A.java")));
    assert!(!entry.has_item_tree(Path::new("module-info.java")));
    shared
        .artifacts
        .set_item_tree(true, Arc::clone(&descriptor));
    assert!(entry.has_item_tree(Path::new("module-info.java")));
    shared
        .artifacts
        .set_item_tree(false, Arc::clone(&descriptor));
    assert!(Arc::ptr_eq(
        &shared.artifacts.item_tree(false).unwrap(),
        &ordinary
    ));
    assert!(Arc::ptr_eq(
        &shared.artifacts.item_tree(true).unwrap(),
        &descriptor
    ));
    assert!(shared.artifacts.word_filter().is_none());
    shared.artifacts.set_word_filter(Arc::clone(&ordinary));
    shared.artifacts.set_word_filter(descriptor);
    assert!(Arc::ptr_eq(
        &shared.artifacts.word_filter().unwrap(),
        &ordinary
    ));
}
