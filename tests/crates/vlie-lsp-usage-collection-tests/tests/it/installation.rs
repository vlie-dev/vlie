// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What installing a finished collection gives the main loop's database: the
//! counts completion ranks by, and the handles files read their stored
//! values through.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_core::{ContentHash, FileId};
use vlie_ide_workspace_indexes::content_indexes;
use vlie_lsp_scheduling::revisions::SnapshotVersion;
use vlie_lsp_usage_collection::{Collection, UsageCollected};
use vlie_salsa::{Durability, UsageCounts, VlieDatabase};
use vlie_store::Table;

use crate::support::{MainLoop, Workspace, class_a, class_b, file_name};

/// The uses of `A.g` the database counts.
fn uses(workspace: &Workspace) -> Option<u32> {
    let stats = workspace.db.completion_stats()?;
    let counts = stats.counts(&workspace.db);
    counts.overall.get("A#g()").copied()
}

/// Whether `file` reads each content value of its text from a store, and
/// whether its usage list too.
fn attached(workspace: &Workspace, file: FileId) -> (bool, bool) {
    let source = workspace.db.lookup_file(file).unwrap();
    let Some(handle) = source.persisted(&workspace.db) else {
        return (false, false);
    };
    let current = handle.content_hash == ContentHash::of(&workspace.text(file));
    let content = content_indexes()
        .iter()
        .all(|index| handle.has_table(index.table().bit()));
    (
        current && content,
        current && handle.has_table(Table::Usage.bit()),
    )
}

/// A result of `counts` that probed no store.
fn counted(counts: &Arc<UsageCounts>) -> UsageCollected {
    UsageCollected {
        counts: counts.clone(),
        refreshed: Vec::new(),
        revision: SnapshotVersion::default(),
    }
}

#[test]
fn a_first_collection_installs_counts_and_handles() {
    for kotlin in [false, true] {
        let site = MainLoop::start();
        let a = site.saved(&file_name("A", kotlin), &class_a(kotlin, 1));
        let b = site.opened(&file_name("B", kotlin), &class_b(kotlin, 2));
        site.shelve(&[a, b]);
        assert!(site.deliver(), "{kotlin}");
        site.with(|workspace| {
            assert_eq!(uses(workspace), Some(2), "{kotlin}");
            assert_eq!(attached(workspace, a), (true, false), "{kotlin}: closed");
            assert_eq!(attached(workspace, b), (true, true), "{kotlin}: open");
        });
    }
}

/// An input change cancels every query in flight, so a collection that
/// found what the database has must cause none.
#[test]
fn a_collection_that_finds_nothing_new_changes_no_input() {
    let site = MainLoop::start();
    let a = site.saved("A.java", &class_a(false, 1));
    let b = site.opened("B.java", &class_b(false, 2));
    site.shelve(&[a, b]);
    assert!(site.deliver());
    assert!(!site.deliver());
    site.with(|workspace| assert_eq!(uses(workspace), Some(2)));
}

/// An unsaved text has no stored values, so only the counts are new, and the
/// other files keep their handles.
#[test]
fn new_counts_alone_are_installed() {
    let site = MainLoop::start();
    let a = site.saved("A.java", &class_a(false, 1));
    let b = site.opened("B.java", &class_b(false, 2));
    site.shelve(&[a, b]);
    assert!(site.deliver());
    site.with(|workspace| workspace.edit(b, &class_b(false, 5)));
    assert!(site.deliver());
    site.with(|workspace| {
        assert_eq!(uses(workspace), Some(5));
        assert_eq!(attached(workspace, a), (true, false));
        assert_eq!(attached(workspace, b), (false, false));
    });
    assert!(!site.deliver());
}

#[test]
fn a_new_handle_alone_is_installed() {
    let site = MainLoop::start();
    let a = site.saved("A.java", &class_a(false, 1));
    let b = site.opened("B.java", &class_b(false, 2));
    site.shelve(&[a, b]);
    assert!(site.deliver());
    site.with(|workspace| {
        workspace.change_on_disk(a, &class_a(false, 7));
        assert_eq!(attached(workspace, a), (false, false));
    });
    assert!(site.deliver());
    site.with(|workspace| {
        assert_eq!(uses(workspace), Some(2), "the same counts");
        assert_eq!(attached(workspace, a), (true, false));
    });
}

/// A query may have read a miss through a handle that names a value the
/// store lost since, so the file gets its handle again once the value is
/// back, although the handle would name the same tables.
#[test]
fn a_file_whose_values_were_written_again_gets_its_handle_again() {
    let site = MainLoop::start();
    let a = site.saved("A.java", &class_a(false, 1));
    let store = site.shelve(&[a]);
    assert!(site.deliver());
    store.clear_table(Table::ItemTree);
    assert!(site.deliver());
    assert!(!site.deliver());
}

/// A reload can replace the stores after the collection's last look at the
/// revision. Its handles would then keep a store open nobody writes to.
#[test]
fn a_result_for_a_store_that_is_gone_attaches_nothing() {
    for replaced in [false, true] {
        let site = MainLoop::start();
        let a = site.saved("A.java", &class_a(false, 1));
        site.shelve(&[a]);
        let collected = site.collect().unwrap();
        let counts = collected.counts.clone();
        site.with(|workspace| {
            workspace.usages.clear();
            if replaced {
                let other = site.root().join("other");
                workspace.shelve(&other, &[a]);
            }
            assert!(workspace.install(counted(&counts)), "the first counts");
            assert!(!workspace.install(collected), "replaced: {replaced}");
            assert_eq!(attached(workspace, a), (false, false));
        });
    }
}

#[test]
fn a_prepared_result_ends_the_collection() {
    let site = MainLoop::start();
    let counts = Arc::new(UsageCounts::default());
    site.with(|workspace| {
        workspace.usages.begin();
        assert!(workspace.install(counted(&counts)), "the first counts");
        assert_eq!(workspace.usages.collection(), Collection::Idle);
        workspace.usages.begin();
        assert!(!workspace.install(counted(&counts)), "the same counts");
        assert_eq!(workspace.usages.collection(), Collection::Idle);
    });
}

/// The counts change with every collection and the libraries hardly ever, so
/// a keystroke must not check what read the counts, and a configuration
/// change must. Salsa confirms the outer query alone when nothing of its
/// durability changed, and its callee too otherwise.
#[test]
fn counts_are_installed_at_medium_durability() {
    #[salsa::tracked(returns(copy))]
    fn counted_uses(db: &dyn vlie_salsa::Db) -> usize {
        let stats = db.completion_stats().unwrap();
        stats.counts(db).overall.len()
    }
    #[salsa::tracked(returns(copy))]
    fn reader(db: &dyn vlie_salsa::Db) -> usize {
        counted_uses(db)
    }

    let validations = Arc::new(AtomicUsize::new(0));
    let site = MainLoop::over(VlieDatabase::with_validation_count(validations.clone()));
    let counts = |uses| {
        let mut counts = UsageCounts::default();
        counts.overall.insert("A#m()".into(), uses);
        Arc::new(counts)
    };
    site.with(|workspace| {
        // The first counts create the input, and the next ones set it.
        for uses in [3, 4] {
            assert!(workspace.install(counted(&counts(uses))));
            assert_eq!(reader(&workspace.db), 1);
            for (durability, confirmed) in [(Durability::LOW, 1), (Durability::MEDIUM, 2)] {
                salsa::Database::synthetic_write(&mut workspace.db, durability);
                let before = validations.load(Ordering::Relaxed);
                assert_eq!(reader(&workspace.db), 1);
                assert_eq!(
                    validations.load(Ordering::Relaxed) - before,
                    confirmed,
                    "{durability:?}, {uses} uses"
                );
            }
        }
    });
}
