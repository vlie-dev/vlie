// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the database keeps across a sweep and a flush (REQ-9897, SPC-0260).

use std::sync::Arc;

use parking_lot::Mutex;
use salsa::Durability;
use vlie_core::{FileId, Language, MemoBudget};
use vlie_lsp_memory::{flush_memos, set_capacities};
use vlie_parse_queries::queries::diet_cst;
use vlie_salsa::{VfsChange, VlieDatabase, apply_vfs_changes};

/// How many files the database holds.
const FILES: u32 = 5;
/// The capacities of a server on two threads, each more than [`FILES`].
const RESTORE: MemoBudget = MemoBudget::Restore {
    threads: 2,
    scale: 1,
};

/// A database of small files that counts the diet trees it parses.
struct Parses {
    db: VlieDatabase,
    logs: Arc<Mutex<Option<Vec<String>>>>,
}

impl Parses {
    fn new() -> Self {
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        let mut db = VlieDatabase::with_logs(Arc::clone(&logs));
        let changes: Vec<_> = (0..FILES)
            .map(|index| {
                VfsChange::create(
                    FileId::new(index),
                    format!("class C{index} {{}}").into(),
                    Language::Java,
                    format!("C{index}.java").into(),
                    Durability::LOW,
                )
            })
            .collect();
        apply_vfs_changes(&mut db, &changes);
        Self { db, logs }
    }

    /// Ask for the diet tree of every file, and say how many were parsed.
    fn read_all(&self) -> usize {
        for index in 0..FILES {
            let file = self.db.lookup_file(FileId::new(index)).unwrap();
            diet_cst(&self.db, file);
        }
        let ran = self.logs.lock().replace(Vec::new()).unwrap();
        ran.iter()
            .filter(|event| event.contains("diet_cst("))
            .count()
    }
}

/// The user's cap bounds the trees a sweep keeps, whatever the budget, and
/// zero, as `[analysis] diet_trees` documents it, bounds none.
#[test]
fn a_sweep_keeps_as_many_diet_trees_as_the_user_allows() {
    for (cap, parsed) in [
        (None, 0),
        (Some(0), 0),
        (Some(1), 4),
        (Some(2), 3),
        (Some(5), 0),
        (Some(6), 0),
    ] {
        let mut parses = Parses::new();
        set_capacities(&mut parses.db, RESTORE, cap);
        assert_eq!(parses.read_all(), 5, "{cap:?}: a cold database");
        assert_eq!(parses.read_all(), 0, "{cap:?}: nothing was swept");
        parses.db.gc_sweep();
        assert_eq!(parses.read_all(), parsed, "{cap:?}");
    }
}

#[test]
fn a_flush_budget_overrides_the_users_cap() {
    let mut parses = Parses::new();
    set_capacities(&mut parses.db, MemoBudget::Flush, Some(3));
    parses.read_all();
    parses.db.gc_sweep();
    assert_eq!(parses.read_all(), 4, "all but one tree went");
}

#[test]
fn a_removed_cap_gives_the_budgets_capacity_back() {
    let mut parses = Parses::new();
    set_capacities(&mut parses.db, RESTORE, Some(1));
    set_capacities(&mut parses.db, RESTORE, None);
    parses.read_all();
    parses.db.gc_sweep();
    assert_eq!(parses.read_all(), 0);
}

/// A flush keeps one tree, and the trees parsed after it stay as before.
#[test]
fn a_flush_empties_the_memos_and_restores_their_capacity() {
    for (cap, parsed_later) in [(None, 0), (Some(2), 3)] {
        let mut parses = Parses::new();
        set_capacities(&mut parses.db, RESTORE, cap);
        parses.read_all();
        flush_memos(&mut parses.db, RESTORE, cap);
        assert_eq!(parses.read_all(), 4, "{cap:?}: all but one tree went");
        parses.db.gc_sweep();
        assert_eq!(parses.read_all(), parsed_later, "{cap:?}");
    }
}
