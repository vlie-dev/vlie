// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a collection counts, and what it and the shutdown flush write to
//! the workspace stores (REQ-9909).

use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_core::FileId;
use vlie_lsp_usage_collection::UsageCollected;
use vlie_salsa::VlieDatabase;
use vlie_store::Table;
use vlie_test_mocks::usages::MockUsageStore;

use crate::support::{
    ALL, CONTENT, MainLoop, NOTHING, Stored, Workspace, class_a, class_b, file_name,
};

/// The uses of `A.g` counted.
fn uses(collected: &UsageCollected) -> Option<u32> {
    collected.counts.overall.get("A#g()").copied()
}

/// What `store` holds for the current text of `file`.
fn stored(site: &MainLoop, store: &MockUsageStore, file: FileId) -> Stored {
    site.with(|workspace| workspace.stored(store, file, &workspace.text(file)))
}

/// Whether `store` records that the workspace holds `text` in `file`.
fn recorded(site: &MainLoop, store: &MockUsageStore, file: FileId, text: &str) -> bool {
    site.with(|workspace| workspace.recorded(store, file, text))
}

/// The collection resolves the uses of open files only. A closed one
/// counts through the list stored when it was open.
#[test]
fn a_collection_stores_every_saved_file_and_the_uses_of_open_ones() {
    for kotlin in [false, true] {
        let site = MainLoop::start();
        let a = site.saved(&file_name("A", kotlin), &class_a(kotlin, 1));
        let open = site.opened(&file_name("B", kotlin), &class_b(kotlin, 3));
        let closed = site.saved(
            &file_name("C", kotlin),
            &class_b(kotlin, 1).replace("class B", "class C"),
        );
        let store = site.shelve(&[a, open, closed]);
        let collected = site.collect().unwrap();
        assert_eq!(uses(&collected), Some(3), "{kotlin}");
        assert_eq!(stored(&site, &store, a), CONTENT, "{kotlin}: closed");
        assert_eq!(stored(&site, &store, open), ALL, "{kotlin}: open");
        assert_eq!(stored(&site, &store, closed), CONTENT, "{kotlin}: closed");
    }
}

/// The list of a file that was closed counts while the declarations it was
/// resolved under stand.
#[test]
fn a_stored_list_counts_until_a_declaration_it_names_changes() {
    for kotlin in [false, true] {
        let site = MainLoop::start();
        let a = site.saved(&file_name("A", kotlin), &class_a(kotlin, 1));
        let b = site.opened(&file_name("B", kotlin), &class_b(kotlin, 2));
        site.shelve(&[a, b]);
        site.deliver();
        site.with(|workspace| workspace.close(b));
        assert_eq!(uses(&site.collect().unwrap()), Some(2), "{kotlin}: closed");
        site.with(|workspace| workspace.change_on_disk(a, &class_a(kotlin, 5)));
        assert_eq!(uses(&site.collect().unwrap()), Some(2), "{kotlin}: a body");
        let renamed = class_a(kotlin, 5).replace("g()", "renamed()");
        site.with(|workspace| workspace.change_on_disk(a, &renamed));
        assert_eq!(uses(&site.collect().unwrap()), None, "{kotlin}: a name");
    }
}

#[test]
fn a_workspace_without_a_store_still_counts_its_open_files() {
    let site = MainLoop::start();
    site.saved("A.java", &class_a(false, 1));
    site.opened("B.java", &class_b(false, 2));
    assert_eq!(uses(&site.collect().unwrap()), Some(2));
    assert_eq!(site.persist(), Some(()));
}

/// A flush of a workspace nobody touched writes nothing, and one after a
/// change writes that file's values and no other's. The test marks the
/// stored value of the file that didn't change.
#[test]
fn only_the_values_of_a_changed_file_are_written() {
    const MARK: &[u8] = b"not written again";
    let site = MainLoop::start();
    let a = site.saved("A.java", &class_a(false, 1));
    let b = site.saved("B.java", &class_b(false, 1));
    let store = site.shelve(&[a, b]);
    site.persist().unwrap();
    let key = site.with(|workspace| {
        let entry = workspace.entry(b, &workspace.text(b));
        store.key(&entry, Table::ItemTree)
    });
    store.put_raw(Table::ItemTree, key.clone(), MARK.to_vec());
    site.persist().unwrap();
    let changed = class_a(false, 2);
    site.with(|workspace| workspace.change_on_disk(a, &changed));
    assert_eq!(stored(&site, &store, a), NOTHING);
    site.persist().unwrap();
    assert_eq!(stored(&site, &store, a), CONTENT);
    assert_eq!(store.get_raw(Table::ItemTree, &key).as_deref(), Some(MARK));
}

/// A handle names what a past probe found, and another session's reclaim can
/// have removed that since.
#[test]
fn a_value_the_store_lost_is_written_again_although_the_handle_names_it() {
    let site = MainLoop::start();
    let a = site.saved("A.java", &class_a(false, 1));
    let b = site.opened("B.java", &class_b(false, 1));
    let store = site.shelve(&[a, b]);
    site.deliver();
    for table in [Table::WordIndex, Table::Usage] {
        store.clear_table(table);
    }
    assert_ne!(stored(&site, &store, a), CONTENT);
    assert!(!stored(&site, &store, b).usage);
    site.persist().unwrap();
    assert_eq!(stored(&site, &store, a), CONTENT);
    assert_eq!(stored(&site, &store, b), ALL);
}

/// The next start reads the saved files, so an unsaved text is never stored
/// or recorded, and the values of the saved one are kept for it (REQ-6223).
#[test]
fn an_unsaved_text_is_not_stored_and_its_saved_one_is_kept() {
    for kotlin in [false, true] {
        let site = MainLoop::start();
        let (saved, unsaved) = (class_a(kotlin, 1), class_a(kotlin, 2));
        let a = site.opened(&file_name("A", kotlin), &saved);
        let store = site.shelve(&[a]);
        site.persist().unwrap();
        site.with(|workspace| workspace.edit(a, &unsaved));
        site.persist().unwrap();
        assert_eq!(stored(&site, &store, a), NOTHING, "{kotlin}");
        assert!(!recorded(&site, &store, a, &unsaved), "{kotlin}");
        assert!(recorded(&site, &store, a, &saved), "{kotlin}");
        store.reclaim_unheld();
        let kept = site.with(|workspace| workspace.stored(&store, a, &saved));
        assert_eq!(kept, ALL, "{kotlin}");
    }
}

/// A usage list is stored under the declarations it was resolved against.
/// The next start has those of the saved files, so a list resolved while an
/// unsaved buffer declares something else would be stale at once. Values
/// that follow from the file alone are written either way.
#[test]
fn usage_lists_wait_while_an_unsaved_buffer_declares_something_else() {
    type Change = fn(&mut Workspace, &Path, FileId);
    let cases: [(&str, Change, Stored); 6] = [
        ("nothing unsaved", |_, _, _| {}, ALL),
        (
            "another body",
            |workspace, _, a| workspace.edit(a, &class_a(false, 2)),
            ALL,
        ),
        (
            "another declaration",
            |workspace, _, a| workspace.edit(a, "class A { long g() { return 1; } }\n"),
            CONTENT,
        ),
        (
            "typed back to the saved text",
            |workspace, _, a| {
                workspace.edit(a, "class A {}");
                workspace.edit(a, &class_a(false, 1));
            },
            ALL,
        ),
        (
            "the saved file vanished",
            |_, path, _| std::fs::remove_file(path).unwrap(),
            CONTENT,
        ),
        (
            "a directory took its place",
            |_, path, _| {
                std::fs::remove_file(path).unwrap();
                std::fs::create_dir(path).unwrap();
            },
            CONTENT,
        ),
    ];
    for (case, change, expected) in cases {
        let site = MainLoop::start();
        let a = site.opened("A.java", &class_a(false, 1));
        let b = site.opened("B.java", &class_b(false, 2));
        let store = site.shelve(&[a, b]);
        let path = site.root().join("A.java");
        site.with(|workspace| change(workspace, &path, a));
        site.persist().unwrap();
        assert_eq!(stored(&site, &store, b), expected, "{case}");
    }
}

/// A file that vanished from disk while its editor holds it has no saved
/// text to keep values for.
#[test]
fn a_vanished_file_gives_up_its_record() {
    let site = MainLoop::start();
    let text = class_a(false, 1);
    let a = site.opened("A.java", &text);
    let store = site.shelve(&[a]);
    site.persist().unwrap();
    assert!(recorded(&site, &store, a, &text));
    std::fs::remove_file(site.root().join("A.java")).unwrap();
    site.persist().unwrap();
    assert!(!recorded(&site, &store, a, &text));
    store.reclaim_unheld();
    assert_eq!(stored(&site, &store, a), NOTHING);
}

/// A file deleted while the session runs, and the text a file had before,
/// give up their values to the next reclaim (REQ-6223).
#[test]
fn a_deleted_file_and_a_replaced_text_give_up_their_values() {
    let site = MainLoop::start();
    let (old, new) = (class_a(false, 1), class_a(false, 2));
    let a = site.saved("A.java", &old);
    let b = site.saved("B.java", "class B {}\n");
    let c = site.saved("C.java", "class C {}\n");
    let store = site.shelve(&[a, b, c]);
    site.persist().unwrap();
    let deleted = site.with(|workspace| {
        let entry = workspace.entry(b, "class B {}\n");
        workspace.change_on_disk(a, &new);
        workspace.remove(b);
        entry
    });
    site.persist().unwrap();
    store.reclaim_unheld();
    let left = site.with(|workspace| workspace.stored(&store, a, &old));
    assert_eq!(left, NOTHING);
    assert_eq!(stored(&site, &store, a), CONTENT);
    assert_eq!(stored(&site, &store, c), CONTENT);
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    assert_eq!(store.present_mask(&deleted, &indexes), 0);
}

/// The membership of a store can name a file the database has no input for
/// yet, or no more.
#[test]
fn a_member_the_database_does_not_hold_is_left_out() {
    let site = MainLoop::start();
    let a = site.saved("A.java", &class_a(false, 1));
    let store = site.shelve(&[FileId::new(9_999), a]);
    let collected = site.collect().unwrap();
    assert_eq!(stored(&site, &store, a), CONTENT);
    assert!(site.with(|workspace| workspace.install(collected)));
}

/// Each folder's store gets the files of that folder alone, the open ones
/// among them, and a file below both gets its values in both.
#[test]
fn each_store_gets_the_files_of_its_folder() {
    let site = MainLoop::start();
    for folder in ["one", "two"] {
        std::fs::create_dir(site.root().join(folder)).unwrap();
    }
    let a = site.opened("one/A.java", &class_a(false, 1));
    let b = site.opened("two/B.java", &class_b(false, 1));
    let elsewhere = site.opened("C.java", "class C {}\n");
    let (one, two) = site.with(|workspace| {
        let root = site.root();
        (
            workspace.shelve(&root.join("one"), &[a]),
            workspace.shelve(&root.join("two"), &[b, a]),
        )
    });
    site.persist().unwrap();
    for (store, file, expected) in [
        (&one, a, ALL),
        (&one, b, NOTHING),
        (&two, a, ALL),
        (&two, b, ALL),
        (&one, elsewhere, NOTHING),
        (&two, elsewhere, NOTHING),
    ] {
        assert_eq!(stored(&site, store, file), expected, "{file:?}");
    }
}

/// Two folders with one file each, both open, in a store each.
fn two_folders(site: &MainLoop) -> [(Arc<MockUsageStore>, FileId); 2] {
    ["one", "two"].map(|name| {
        let folder = site.root().join(name);
        std::fs::create_dir(&folder).unwrap();
        let file = site.opened(&format!("{name}/A.java"), &class_a(false, 1));
        (
            site.with(|workspace| workspace.shelve(&folder, &[file])),
            file,
        )
    })
}

/// A store whose file is damaged takes no write. That costs the folder its
/// warm start and nothing else: the counts are delivered, and the other
/// folders are stored.
#[test]
fn a_store_that_takes_no_write_leaves_the_other_folders_and_the_counts() {
    let site = MainLoop::start();
    let [(broken, first), (sound, second)] = two_folders(&site);
    site.opened("B.java", &class_b(false, 2));
    broken.set_corrupt(true);
    assert!(broken.is_corrupt());
    let collected = site.collect().unwrap();
    assert_eq!(uses(&collected), Some(2));
    assert_eq!(stored(&site, &broken, first), NOTHING);
    assert_eq!(stored(&site, &sound, second), ALL);
    assert!(site.with(|workspace| workspace.install(collected)));
    site.with(|workspace| {
        let handle = |file| {
            let source = workspace.db.lookup_file(file).unwrap();
            source.persisted(&workspace.db).is_some()
        };
        assert!(!handle(first));
        assert!(handle(second));
    });
}

/// A usage list joins the one stored for other worktrees. A stored value
/// that is no list quarantines its store (SPC-0175) after the content values
/// were written, and the next folder is stored all the same.
#[test]
fn a_store_that_fails_between_two_writes_leaves_the_next_folder() {
    let site = MainLoop::start();
    let [(first, a), (second, b)] = two_folders(&site);
    let key = site.with(|workspace| {
        let entry = workspace.entry(a, &workspace.text(a));
        first.key(&entry, Table::Usage)
    });
    first.put_raw(Table::Usage, key, b"junk".to_vec());
    assert_eq!(site.persist(), Some(()));
    assert!(first.is_corrupt());
    assert!(!second.is_corrupt());
    assert_eq!(stored(&site, &second, b), ALL);
    // Each folder's content values, then its usage lists: two batches with
    // two asks each, after one for the record. The last ask ends the run.
    assert_eq!(site.asks(), 2 * 5 + 1);
}

/// The pass that bounds a store nobody compacts runs with the write back,
/// once per folder store.
#[test]
fn a_write_back_runs_the_daily_maintenance_of_each_store() {
    let site = MainLoop::start();
    let [(first, _), (second, _)] = two_folders(&site);
    site.persist().unwrap();
    for store in [first, second] {
        assert_eq!(store.reclaim_if_due_count(), 1);
    }
}

/// The queries whose name holds `part` that `logs` recorded.
fn executed(logs: &Mutex<Option<Vec<String>>>, part: &str) -> usize {
    logs.lock()
        .as_ref()
        .unwrap()
        .iter()
        .filter(|event| event.contains(part))
        .count()
}

/// Background work parses no file that isn't open in full (REQ-1007). The
/// one open file is parsed, and a file it calls only where its return type
/// must be inferred from a body.
#[test]
fn a_collection_parses_the_open_file_and_the_bodies_its_types_depend_on() {
    for (callee, expected_parses) in [
        ("class K { fun f(): Int { return 1 } }", 1),
        ("class K { fun f() = 1 }", 2),
    ] {
        let logs = Arc::new(Mutex::new(None));
        let site = MainLoop::over(VlieDatabase::with_logs(logs.clone()));
        let saved = "class User { fun g(k: K) {} }";
        let user = site.opened("User.kt", saved);
        let k = site.saved("K.kt", callee);
        let unrelated = site.saved(
            "Unrelated.java",
            "class Unrelated { int f() { return 1; } }",
        );
        site.shelve(&[user, k, unrelated]);
        site.with(|workspace| workspace.edit(user, "class User { fun g(k: K) { k.f() } }"));
        *logs.lock() = Some(Vec::new());
        let collected = site.collect().unwrap();
        let counted = collected.counts.overall.get("K#f()");
        assert_eq!(counted, Some(&1), "{callee}");
        assert_eq!(executed(&logs, "file_usages("), 1, "{callee}");
        assert_eq!(executed(&logs, "full_cst("), expected_parses, "{callee}");

        // The saved text calls nothing, and no list of it was stored.
        site.with(|workspace| workspace.close(user));
        *logs.lock() = Some(Vec::new());
        assert!(site.collect().unwrap().counts.overall.is_empty());
        assert_eq!(executed(&logs, "full_cst("), 0, "{callee}");
    }
}

/// A workspace started from its store reads no item tree until a request
/// needs one (REQ-9895): the handles answer the collection.
#[test]
fn a_fully_stored_workspace_is_collected_without_an_item_tree() {
    let site = MainLoop::start();
    let a = site.saved("A.java", &class_a(false, 1));
    let b = site.opened("B.java", &class_b(false, 2));
    site.shelve(&[a, b]);
    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let fresh = |workspace: &mut Workspace| {
        workspace.db = workspace
            .db
            .rebuild_into(VlieDatabase::with_logs(logs.clone()));
    };
    site.with(fresh);
    site.deliver();
    assert_ne!(executed(&logs, "item_tree("), 0, "the first start");
    site.with(|workspace| workspace.close(b));
    site.with(fresh);
    *logs.lock() = Some(Vec::new());
    assert_eq!(uses(&site.collect().unwrap()), Some(2));
    assert_eq!(executed(&logs, "item_tree("), 0);
    assert_eq!(executed(&logs, "full_cst("), 0);
}
