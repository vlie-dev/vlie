// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The item tree's work counters. They count for the whole process, so this
//! target holds one test and nothing else extracts a tree beside it.

use vlie_test_support as _;

use std::any::Any;
use std::sync::{Arc, OnceLock};

use salsa::Setter as _;
use vlie_core::Language;
use vlie_item_tree::counters::snapshot;
use vlie_item_tree::persist::carry_item_trees;
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{SharedArtifacts, SharedContent, SourceFile, TestDb};

#[derive(Default)]
struct Slot(OnceLock<Arc<dyn Any + Send + Sync>>);

impl SharedArtifacts for Slot {
    fn item_tree(&self, _: bool) -> Option<Arc<dyn Any + Send + Sync>> {
        self.0.get().cloned()
    }

    fn set_item_tree(&self, _: bool, tree: Arc<dyn Any + Send + Sync>) {
        drop(self.0.set(tree));
    }

    fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn set_word_filter(&self, _: Arc<dyn Any + Send + Sync>) {}
}

/// A tree counts once, when it is extracted from a parse, with the top-level
/// declarations and the imports it has. A tree that is memoized, shared or
/// stored costs no extraction and counts nothing.
#[test]
fn only_an_extraction_counts() {
    let counts = || {
        let snapshot = snapshot();
        ["item_trees", "top_level_items", "imports"].map(|name| {
            let counter = snapshot.iter().find(|counter| counter.name == name);
            counter.expect("the counter exists").value
        })
    };
    let text = "import a.B\nimport a.C\nclass A { fun m() {} }\nfun f() {}\nval x = 1";
    let mut db = TestDb::new();
    let files: [SourceFile; 2] =
        ["a/A.kt", "b/A.kt"].map(|path| db.add_file_at(path, text, Language::Kotlin).0);
    db.seal_workspace();
    let slot: Arc<dyn SharedArtifacts> = Arc::new(Slot::default());
    for file in files {
        let content_hash = file.content_hash(db.db());
        file.set_shared(db.db_mut()).to(Some(SharedContent {
            content_hash,
            language: Language::Kotlin,
            artifacts: Arc::clone(&slot),
        }));
    }
    let mut before = counts();
    let mut counted = || {
        let after = counts();
        let difference = [0, 1, 2].map(|index| after[index] - before[index]);
        before = after;
        difference
    };

    item_tree(db.db(), files[0]);
    assert_eq!(counted(), [1, 3, 2], "cold");
    item_tree(db.db(), files[0]);
    assert_eq!(counted(), [0; 3], "memoized");
    item_tree(db.db(), files[1]);
    assert_eq!(counted(), [0; 3], "shared");

    carry_item_trees(db.db_mut(), None, &files);
    let rebuilt = db.db().rebuild_into(vlie_salsa::VlieDatabase::new());
    let mut db = rebuilt;
    let stored = files.map(|file| file.file_id(&db));
    for id in stored {
        let file = db.lookup_file(id).expect("a rebuild keeps the files");
        file.set_shared(&mut db).to(None);
        assert_eq!(item_tree(&db, file).items.len(), 3);
    }
    assert_eq!(counted(), [0; 3], "stored");

    let file = db
        .lookup_file(stored[0])
        .expect("a rebuild keeps the files");
    let edited = "class A";
    file.set_text(&mut db)
        .to(vlie_salsa::SourceText::from(edited));
    file.set_content_hash(&mut db)
        .to(vlie_core::ContentHash::of(edited));
    item_tree(&db, file);
    assert_eq!(counted(), [1, 1, 0], "edited");
}
