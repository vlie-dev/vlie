// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The usage index in one database and over a store worktrees share.

use crate::prelude::*;
use std::sync::Arc;

use parking_lot::Mutex;
use rowan::TextSize;
use salsa::Setter;
use vlie_core::{ContentHash, FileId};
use vlie_salsa::{AvailabilityLevel, Language, VlieDatabase, Workspace};

use vlie_ide_symbol_queries::references::find_references;
use vlie_ide_symbol_queries::usages::*;
use vlie_test_mocks::database_with_logs;

const LIB: &str = "package p;\npublic class Lib { public static int twice(int v) { return v; } }";
const USER: &str = "package q;\nclass User { int f() { return p.Lib.twice(p.Lib.twice(1)); } }";

fn open(db: &mut VlieDatabase, texts: &[(&str, &str)]) -> Vec<SourceFile> {
    db.set_availability(AvailabilityLevel::FullSemantic);
    let files: Vec<SourceFile> = texts
        .iter()
        .enumerate()
        .map(|(i, (path, text))| {
            let id = FileId::new(i as u32);
            let file = SourceFile::new(
                db,
                id,
                vlie_salsa::SourceText::from(*text),
                ContentHash::of(text),
                if path.ends_with(".kt") {
                    Language::Kotlin
                } else {
                    Language::Java
                },
                (*path).into(),
            );
            db.insert_file(id, file);
            file
        })
        .collect();
    let ids: Arc<[FileId]> = files.iter().map(|f| f.file_id(db)).collect();
    let workspace = Workspace::new(db, ids);
    db.set_workspace(workspace);
    files
}

fn twice_refs(db: &VlieDatabase, lib: SourceFile) -> Vec<(FileId, TextRange, ReferenceKind)> {
    let offset = TextSize::from(LIB.find("twice").unwrap() as u32);
    let symbol = vlie_ide_symbol_queries::symbol_at(db, lib, offset).unwrap();
    find_references(db, &symbol, false)
        .into_iter()
        .map(|r| (r.file, r.range, r.kind))
        .collect()
}

/// REQ-8775: completion ranks by the project's usage only once the
/// counts are set; before that, two equal members sort by name.
#[test]
fn completion_ranks_by_usage_once_the_counts_are_set() {
    let api = "package p;\npublic class Api { public void alpha() {} public void beta() {} }";
    let user = "package q;\nclass User { void f(p.Api a) { a.beta(); a.beta(); a.beta(); } }";
    let edit = "package q;\nclass Edit { void g(p.Api a) { a. } }";
    let mut db = VlieDatabase::new();
    let files = open(
        &mut db,
        &[
            ("p/Api.java", api),
            ("q/User.java", user),
            ("q/Edit.java", edit),
        ],
    );
    let at = TextSize::from((edit.find("a. ").unwrap() + 2) as u32);
    let labels = |db: &VlieDatabase| -> Vec<SmolStr> {
        vlie_ide_completion::completion(db, files[2], at)
            .items
            .into_iter()
            .map(|i| i.label)
            .filter(|l| l == "alpha" || l == "beta")
            .collect()
    };
    assert_eq!(labels(&db), ["alpha", "beta"]);

    let counts = usage_counts_for(&db, |_| true);
    assert_eq!(
        counts
            .by_receiver
            .get(&(SmolStr::new("p/Api"), SmolStr::new("p/Api#beta()"))),
        Some(&3)
    );
    let stats = vlie_salsa::CompletionStats::new(&db, Arc::new(counts));
    db.set_completion_stats(stats);
    assert_eq!(labels(&db), ["beta", "alpha"]);
}

/// REQ-1380: the index a request reads computes no usage context, which
/// only the usage list does, in Java and in Kotlin: the class of the
/// receiver and the one an argument or a typed local expects. Both walks
/// find the same uses of a symbol named more than once.
#[test]
fn only_the_usage_list_computes_contexts() {
    use vlie_analysis::references::CONTEXT_BODIES;

    let lib = "package p;\npublic class Lib { public static Lib same(Lib v) { return v; } }";
    let java = "package q;\nclass User { void f() { p.Lib x = p.Lib.same(p.Lib.same(null)); } }";
    let kotlin = "package q\nfun use() { val x: p.Lib = p.Lib.same(p.Lib.same(p.Lib())) }";
    let mut db = VlieDatabase::new();
    let files = open(
        &mut db,
        &[
            ("p/Lib.java", lib),
            ("q/User.java", java),
            ("q/Use.kt", kotlin),
        ],
    );

    for &file in &files[1..] {
        let before = CONTEXT_BODIES.get();
        let index = vlie_ide_symbol_queries::references::file_references(&db, file);
        assert_eq!(CONTEXT_BODIES.get(), before);
        let (walked, contexts) = file_references_with_contexts(&db, file);
        assert!(CONTEXT_BODIES.get() > before);
        assert!(*index == walked);
        assert!(contexts.values().any(|c| c.expected.is_some()));

        let listed = file_usages(&db, file);
        let calls: Vec<(Option<&str>, Option<&str>)> = listed
            .usages
            .iter()
            .filter(|u| u.key.starts_with("p/Lib#same("))
            .map(|u| (u.receiver.as_deref(), u.expected.as_deref()))
            .collect();
        assert_eq!(calls, [(Some("p/Lib"), Some("p/Lib")); 2]);
    }
}

/// REQ-8775: completion counts the names a project writes, so an operator
/// that calls a function by convention counts nothing, read from a fresh
/// usage list or a stored one.
#[test]
fn an_operator_counts_as_no_written_name() {
    use vlie_test_mocks::TestDb;

    let text = "package p\nclass V { operator fun plus(o: V) = o }\n\
                fun f(a: V) { a + a\n a + a\n a.plus(a) }";
    let count = |db: &VlieDatabase| {
        usage_counts_for(db, |_| true)
            .overall
            .iter()
            .find(|(name, _)| name.starts_with("p/V#plus"))
            .map(|(_, count)| *count)
    };
    let (mut db, file) = TestDb::single_kotlin(text);
    db.seal_workspace();
    assert_eq!(count(db.db()), Some(1));

    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    vlie_item_tree::persist::persist(db.db(), &store, &[file], &indexes).unwrap();
    vlie_item_tree::persist::load(db.db_mut(), &store, &[file], &indexes);
    assert!(archived(db.db(), file, |_| ()).is_some());
    assert_eq!(count(db.db()), Some(1));
}

/// ADR-0452: a warm find references reads stored usages and runs no
/// inference, matches the cold answer, and after another file's
/// declaration changes it gives the cold answer for the new text.
#[test]
fn warm_find_references_runs_no_inference_and_stays_right() {
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let texts = [("p/Lib.java", LIB), ("q/User.java", USER)];

    let mut cold = VlieDatabase::new();
    let files = open(&mut cold, &texts);
    let expected = twice_refs(&cold, files[0]);
    assert_eq!(expected.len(), 2);
    vlie_item_tree::persist::persist(&cold, &store, &files, &indexes).unwrap();

    let logs = Arc::new(Mutex::new(None));
    let mut warm = database_with_logs(logs.clone());
    let files = open(&mut warm, &texts);
    vlie_item_tree::persist::load(&mut warm, &store, &files, &indexes);
    *logs.lock() = Some(Vec::new());
    assert_eq!(twice_refs(&warm, files[0]), expected);
    let ran = logs.lock().take().unwrap();
    assert!(
        ran.iter()
            .any(|event| event.contains("closure_fingerprint"))
            && !ran.iter().any(|event| event.contains("file_usages(")),
        "stored references must validate the fingerprint without materializing a usage list: {ran:?}"
    );
    assert!(
        !ran.iter().any(|event| event.contains("inference")),
        "a warm search ran inference: {ran:?}"
    );

    // A closed file's current archive contributes counts without inference.
    *logs.lock() = Some(Vec::new());
    let key = SmolStr::new("p/Lib#twice(I)");
    assert_eq!(
        usage_counts_for(&warm, |_| false).overall.get(&key),
        Some(&2)
    );
    assert!(
        !logs
            .lock()
            .take()
            .unwrap()
            .iter()
            .any(|event| event.contains("full_cst("))
    );

    // A declaration change in another file makes the stored usages
    // stale, so they are resolved again.
    let changed =
        "package q;\nclass User { int f() { return p.Lib.twice(1); } int g() { return 0; } }";
    files[1]
        .set_text(&mut warm)
        .to(vlie_salsa::SourceText::from(changed));
    files[1]
        .set_content_hash(&mut warm)
        .to(ContentHash::of(changed));
    // The stale archive is omitted for closed files, but resolves for an open one.
    *logs.lock() = Some(Vec::new());
    assert_eq!(usage_counts_for(&warm, |_| false).overall.get(&key), None);
    assert!(
        !logs
            .lock()
            .take()
            .unwrap()
            .iter()
            .any(|event| event.contains("full_cst("))
    );
    assert_eq!(
        usage_counts_for(&warm, |file| file == files[1])
            .overall
            .get(&key),
        Some(&1)
    );

    let mut fresh = VlieDatabase::new();
    let fresh_files = open(&mut fresh, &[("p/Lib.java", LIB), ("q/User.java", changed)]);
    assert_eq!(
        twice_refs(&warm, files[0]),
        twice_refs(&fresh, fresh_files[0])
    );
    assert_eq!(twice_refs(&warm, files[0]).len(), 1);
}

/// One worktree of a repository that shares a store with others, whose
/// files, module and compilation are named by where it is.
struct Worktree {
    root: std::path::PathBuf,
    store: Arc<vlie_item_tree::persist::CheckoutStore>,
}

impl Worktree {
    fn new(dir: &std::path::Path, name: &str) -> Self {
        let shared = vlie_store::Store::shared(dir).unwrap();
        let retire = vlie_item_tree::persist::erased::<UsageIndex>()
            .retire()
            .unwrap();
        shared.retire_claims_with(Table::Usage, retire);
        let root = dir.canonicalize().unwrap().join(name);
        std::fs::create_dir(&root).unwrap();
        let store = vlie_item_tree::persist::CheckoutStore::new(shared, &root);
        Self { root, store }
    }

    /// A session over a library and its user, with what the store holds.
    fn session(&self, library: &str, user: &str) -> (VlieDatabase, Vec<SourceFile>) {
        let (mut db, files) = self.cold(library, user);
        let indexes = vlie_ide_workspace_indexes::workspace_indexes();
        vlie_item_tree::persist::load(&mut db, &self.store, &files, &indexes);
        (db, files)
    }

    fn cold(&self, library: &str, user: &str) -> (VlieDatabase, Vec<SourceFile>) {
        let root = self.root.to_str().unwrap();
        let paths = ["p/Lib.java", "q/User.java"].map(|path| format!("{root}/{path}"));
        let mut db = VlieDatabase::new();
        let files = open(&mut db, &[(&paths[0], library), (&paths[1], user)]);
        let module = SmolStr::new(root);
        let id = vlie_salsa::CompilationId {
            module: module.clone(),
            name: "main".into(),
        };
        let ids = files.iter().map(|file| file.file_id(&db));
        let modules = ids.clone().map(|file| (file, module.clone())).collect();
        let compiled = ids.map(|file| (file, id.clone())).collect();
        let compilation = vlie_salsa::Compilation {
            archives: Some([self.root.join("lib/dep.jar")].into()),
            ..Default::default()
        };
        let modules = vlie_salsa::ModuleAssignments::new(&db, modules, Default::default());
        modules.set_workspace_roots(&mut db).to([module].into());
        db.set_module_assignments(modules);
        let compilations =
            vlie_salsa::FileCompilations::new(&db, compiled, [(id, compilation)].into());
        db.set_file_compilations(compilations);
        (db, files)
    }

    fn write(&self, library: &str, user: &str) {
        let (db, files) = self.session(library, user);
        let indexes = vlie_ide_workspace_indexes::workspace_indexes();
        vlie_item_tree::persist::persist(&db, &self.store, &files, &indexes).unwrap();
    }

    /// What a restart here reads of the user's usages without resolving
    /// any, whether the list is recorded as this worktree's, and how many
    /// lists the store holds. A list it reads is the one a cold start
    /// resolves.
    fn read(&self, library: &str, user: &str) -> (bool, bool, Option<usize>) {
        let (db, files) = self.session(library, user);
        let lists = vlie_item_tree::persist::with_archived::<UsageIndex, _>(&db, files[1], |v| {
            v.lists.len()
        });
        let own = UsageIndex::is_current(&db, files[1], &self.store.checkout().id());
        let read = archived(&db, files[1], |v| {
            rkyv::deserialize::<FileUsages, rkyv::rancor::Error>(v).unwrap()
        });
        if let Some(read) = &read {
            let (cold, files) = self.cold(library, user);
            assert_eq!(*read, *file_usages(&cold, files[1]));
            assert_eq!(read.of("p/Lib#twice(I)").count(), 2);
        }
        (read.is_some(), own, lists)
    }
}

/// REQ-6223: a worktree that changes a declaration stores its own list
/// of an unchanged file, and its sibling still reads the one it stored,
/// with no inference. A third worktree in the first one's state reads
/// that one's list, and a list no worktree reads any more goes.
#[test]
fn a_siblings_declaration_edit_leaves_the_stored_usages_of_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let [main, linked] = ["main", "linked"].map(|name| Worktree::new(dir.path(), name));
    let overloaded = LIB.replace("} }", "} public static int twice(long v) { return 1; } }");
    main.write(LIB, USER);
    assert_eq!(main.read(LIB, USER), (true, true, Some(1)));
    assert_eq!(linked.read(LIB, USER), (true, false, Some(1)));

    linked.write(&overloaded, USER);
    assert_eq!(main.read(LIB, USER), (true, true, Some(2)));
    assert_eq!(linked.read(&overloaded, USER), (true, true, Some(2)));

    main.write(&overloaded, USER);
    assert_eq!(main.read(LIB, USER), (false, false, Some(1)));
    for worktree in [&main, &linked] {
        assert_eq!(worktree.read(&overloaded, USER), (true, true, Some(1)));
    }
}

/// REQ-6223: a worktree that edits or drops a file stops reading the
/// list it had of the old text, which then goes although a sibling keeps
/// that text: with the sibling's next write, or else with a reclaim.
#[test]
fn a_worktree_that_gives_a_text_up_keeps_no_list_of_it() {
    let overloaded = LIB.replace("} }", "} public static int twice(long v) { return 1; } }");
    let edited = USER.replace("class User {", "class User { int field;");
    for reclaimed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let [main, linked] = ["main", "linked"].map(|name| Worktree::new(dir.path(), name));
        main.write(LIB, USER);
        linked.write(&overloaded, USER);
        assert_eq!(main.read(LIB, USER), (true, true, Some(2)));

        linked.write(&overloaded, &edited);
        assert_eq!(main.read(LIB, USER), (true, true, Some(2)));
        if reclaimed {
            main.store.reclaim(std::time::Duration::ZERO).unwrap();
            assert_eq!(main.read(LIB, USER), (true, true, Some(1)));
        } else {
            let another = LIB.replace("twice(int v)", "twice(int value)");
            let another = another.replace("return v;", "return value;");
            main.write(&another, USER);
            assert_eq!(main.read(&another, USER), (true, true, Some(1)));
        }
        assert_eq!(linked.read(&overloaded, &edited), (true, true, Some(1)));
    }
}

/// REQ-9930: the stored usages of a file name the function each of its
/// operators calls, and once the declarations of another file change
/// they are resolved again, to the function a fresh analysis finds.
#[test]
fn stored_operator_references_follow_a_declaration_edit() {
    let library = "package p\ninterface I\nopen class V { operator fun plus(o: V) = o\n\
                   fun plus(o: Int) = this }\nclass W : V(), I";
    let user = "package q\nimport p.*\nfun f(a: V, w: W) { a+w\n a + w }";
    let texts = |library| [("p/V.kt", library), ("q/U.kt", user)];
    let uses = |db: &VlieDatabase, file: SourceFile| {
        let text = file.content(db);
        text.match_indices("plus(")
            .flat_map(|(at, _)| {
                let at = TextSize::from(at as u32);
                let symbol = vlie_ide_symbol_queries::symbol_at(db, file, at).unwrap();
                find_references(db, &symbol, false)
                    .into_iter()
                    .map(move |r| (at, r.file, r.range, r.kind))
            })
            .collect::<Vec<_>>()
    };
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let mut cold = VlieDatabase::new();
    let files = open(&mut cold, &texts(library));
    let expected = uses(&cold, files[0]);
    assert_eq!(expected.len(), 2);
    assert!(expected.iter().all(|u| u.3 == ReferenceKind::Operator));
    vlie_item_tree::persist::persist(&cold, &store, &files, &indexes).unwrap();

    let more_specific = library.replace("fun plus(o: Int)", "operator fun plus(o: W)");
    let ambiguous = library.replace("fun plus(o: Int)", "operator fun plus(o: I)");
    let absent = library.replace("operator ", "");
    for (edited, count) in [(&more_specific, 2), (&ambiguous, 0), (&absent, 0)] {
        let mut warm = VlieDatabase::new();
        let files = open(&mut warm, &texts(library));
        vlie_item_tree::persist::load(&mut warm, &store, &files, &indexes);
        assert!(archived(&warm, files[1], |_| ()).is_some());
        assert_eq!(uses(&warm, files[0]), expected);

        files[0]
            .set_text(&mut warm)
            .to(vlie_salsa::SourceText::from(edited.as_str()));
        files[0]
            .set_content_hash(&mut warm)
            .to(ContentHash::of(edited));
        let mut fresh = VlieDatabase::new();
        let fresh_files = open(&mut fresh, &texts(edited));
        let found = uses(&warm, files[0]);
        assert_eq!(found, uses(&fresh, fresh_files[0]), "{edited}");
        assert_eq!(found.len(), count, "{edited}");
        assert_ne!(found, expected, "{edited}");
    }
}

/// Explicit references reuse the unchanged callers' confirmed keys after a
/// comment or a method-body edit, and still resolve after declaration edits.
#[test]
fn reference_search_reuses_unchanged_files_after_non_declaration_edits() {
    use vlie_analysis::references::CONTEXT_BODIES;

    let logs = Arc::new(Mutex::new(None));
    let mut db = database_with_logs(logs.clone());
    let kotlin = "package q\nfun use() = p.Lib.twice(1)";
    let files = open(
        &mut db,
        &[
            ("p/Lib.java", LIB),
            ("q/User.java", USER),
            ("q/Use.kt", kotlin),
        ],
    );
    let before = CONTEXT_BODIES.get();
    let expected = twice_refs(&db, files[0]);
    assert_eq!(expected.len(), 3);
    assert_eq!(
        CONTEXT_BODIES.get(),
        before,
        "references do not need completion contexts"
    );
    for changed in [
        format!("// comment\n{LIB}"),
        LIB.replace("return v;", "return v + 1;"),
    ] {
        files[0]
            .set_text(&mut db)
            .to(vlie_salsa::SourceText::from(changed.as_str()));
        files[0]
            .set_content_hash(&mut db)
            .to(ContentHash::of(&changed));
        let at = TextSize::of(&changed[..changed.find("twice").unwrap()]);
        let symbol = vlie_ide_symbol_queries::symbol_at(&db, files[0], at).unwrap();
        *logs.lock() = Some(Vec::new());
        let actual: Vec<_> = find_references(&db, &symbol, false)
            .into_iter()
            .map(|r| (r.file, r.range, r.kind))
            .collect();
        let ran = logs.lock().take().unwrap();
        assert_eq!(actual, expected);
        assert!(
            !ran.iter().any(|e| e.contains("file_usages(")),
            "unchanged reference keys must be reused: {ran:?}"
        );
        assert_eq!(CONTEXT_BODIES.get(), before);
        assert_eq!(
            ran.iter()
                .filter(|e| e.contains("confirmed_references("))
                .count(),
            1,
            "only the edited file needs a new confirmation slot: {ran:?}"
        );
        assert!(
            ran.iter()
                .filter(|e| e.contains("file_references("))
                .count()
                <= 1,
            "unaffected files must retain confirmed keys: {ran:?}"
        );
    }
    let changed = LIB
        .replace("twice(int v)", "twice(String v)")
        .replace("return v;", "return 0;");
    files[0]
        .set_text(&mut db)
        .to(vlie_salsa::SourceText::from(changed.as_str()));
    files[0]
        .set_content_hash(&mut db)
        .to(ContentHash::of(&changed));
    let mut fresh = VlieDatabase::new();
    let fresh_files = open(
        &mut fresh,
        &[
            ("p/Lib.java", &changed),
            ("q/User.java", USER),
            ("q/Use.kt", kotlin),
        ],
    );
    let expected = twice_refs(&fresh, fresh_files[0]);
    assert!(
        !expected.is_empty(),
        "the recovery resolution confirms the new signature"
    );
    assert_eq!(twice_refs(&db, files[0]), expected);
}

#[test]
fn memo_flush_evicts_file_usages_and_confirmed_references() {
    let logs = Arc::new(Mutex::new(None));
    let mut db = database_with_logs(logs.clone());
    let files = open(
        &mut db,
        &[
            ("p/Lib.java", LIB),
            ("q/User1.java", USER),
            ("q/User2.java", USER.replace("User", "User2").as_str()),
            (
                "r/Other.java",
                "package r; class Other { int x() { return 1; } }",
            ),
        ],
    );
    let _ = file_usages(&db, files[1]);
    let _ = file_usages(&db, files[2]);
    assert_eq!(twice_refs(&db, files[0]).len(), 4);

    vlie_ide_workspace_indexes::set_memo_capacity(&mut db, vlie_core::MemoBudget::Flush);
    // Salsa evicts LRU entries when a new revision starts; a body edit leaves
    // the declaration fingerprint unchanged so only LRU eviction forces recompute.
    let edited = "package r; class Other { int x() { return 2; } }";
    files[3]
        .set_text(&mut db)
        .to(vlie_salsa::SourceText::from(edited));
    files[3]
        .set_content_hash(&mut db)
        .to(ContentHash::of(edited));
    *logs.lock() = Some(Vec::new());
    let _ = file_usages(&db, files[1]);
    assert_eq!(twice_refs(&db, files[0]).len(), 4);
    let ran = logs.lock().take().unwrap();
    assert!(
        ran.iter().any(|e| e.contains("file_usages(")),
        "expected flushed file_usages to recompute: {ran:?}"
    );
    assert!(
        ran.iter().any(|e| e.contains("confirmed_references(")),
        "expected flushed confirmed_references to recompute: {ran:?}"
    );
}

#[test]
fn file_usages_orders_same_start_ties_deterministically() {
    let java = "package p;\npublic class Box {\n  int count;\n  public int getCount() { return count; }\n  public void setCount(int v) { count = v; }\n}\n";
    let kt = "package p\nfun bump(b: Box) { b.count += 1 }\n";
    let mut db = VlieDatabase::default();
    let files = open(&mut db, &[("p/Box.java", java), ("p/Bump.kt", kt)]);
    let usages = file_usages(&db, files[1]);
    assert!(
        usages.usages.windows(2).all(|pair| {
            let (a, b) = (&pair[0], &pair[1]);
            (a.range.start(), a.range.end(), &a.key, a.kind as u8)
                <= (b.range.start(), b.range.end(), &b.key, b.kind as u8)
        }),
        "usages not sorted by (start, end, key, kind): {:?}",
        usages.usages
    );
}
