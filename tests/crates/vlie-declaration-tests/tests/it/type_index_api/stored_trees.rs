// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A file answers alike from its text, from the workspace store and from a
//! tree another database computed.

use std::any::Any;
use std::sync::{Arc, OnceLock};

use salsa::Setter as _;
use vlie_core::ContentHash;
use vlie_item_tree::persist::{ItemTreeIndex, TypeIndexPersist, erased, load, persist};
use vlie_salsa::{SharedArtifacts, SharedContent, VlieDatabase};
use vlie_workspace_type_index::{
    SourceCallable, source_callables_named, source_facade_parts_for_file, source_files_for_facade,
};

use super::{Workspace, language};

/// A tree every database with the same text shares.
#[derive(Default)]
struct Tree(OnceLock<Arc<dyn Any + Send + Sync>>);

impl SharedArtifacts for Tree {
    fn item_tree(&self, _module_info: bool) -> Option<Arc<dyn Any + Send + Sync>> {
        self.0.get().cloned()
    }

    fn set_item_tree(&self, _module_info: bool, tree: Arc<dyn Any + Send + Sync>) {
        drop(self.0.set(tree));
    }

    fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn set_word_filter(&self, _filter: Arc<dyn Any + Send + Sync>) {}
}

const FILES: [(&str, &str, &str); 5] = [
    (
        "",
        "src/first.kt",
        "@file:JvmMultifileClass\n@file:JvmName(\"Api\")\npackage p.q\nclass C\n\
         fun f() {}\nprivate fun Int.f() {}\ninternal val f = 1\nprotected typealias f = C",
    ),
    (
        "",
        "src/second.kt",
        "@file:kotlin.jvm.JvmMultifileClass\n@file:kotlin.jvm.JvmName(\"Api\")\npackage p.q\n\
         val Int.f: Int get() = 1",
    ),
    ("", "src/plain.kt", "package p.q\nclass OnlyAClass"),
    ("", "src/named.kt", "@file:JvmName(\"Named\")\npackage p.q"),
    ("", "src/root.kt", "fun f() {}"),
];

/// Every fact the tables hold about [`FILES`].
fn answers(db: &VlieDatabase) -> Vec<String> {
    let declared = source_callables_named(db, "f")
        .into_iter()
        .map(|callable| match callable {
            SourceCallable::Member(m) => format!(
                "{} {} {} {} {:?} {}",
                m.package.text(db),
                m.file.index(),
                m.item_index,
                m.is_function,
                m.visibility,
                m.is_extension
            ),
            SourceCallable::TypeAlias(a) => format!(
                "{} {} {} {:?}",
                a.package.text(db),
                a.file.index(),
                a.item_index,
                a.visibility
            ),
        });
    let facades = [
        ("p.q", "Api"),
        ("p.q", "PlainKt"),
        ("p.q", "Named"),
        ("", "RootKt"),
    ]
    .map(|(package, name)| {
        let files = source_files_for_facade(db, package, name);
        let parts = source_facade_parts_for_file(db, files[0], package, name);
        let files: Vec<u32> = files.iter().map(|file| file.index()).collect();
        format!("{name} {files:?} {:?}", parts.map(|parts| parts.len()))
    });
    declared.chain(facades).collect()
}

/// Compare all raw type and callable rows as owned identities so independent
/// databases can be compared directly. Include package/name lookups and
/// facade parts, rather than only the size of the tables.
fn complete_answers(db: &VlieDatabase) -> Vec<String> {
    use vlie_salsa::Db as _;
    use vlie_workspace_type_index::{
        source_callables_in, source_callables_without_receiver, source_declares_top_level_under,
        source_facade, source_facade_name, source_members_in_unit, source_package_aliases,
        source_package_members, workspace_type_index,
    };
    let index = workspace_type_index(db);
    let mut rows = Vec::new();
    for &tid in index.types_in_ordinal_order() {
        rows.push(format!("ordinal {:?}", super::origin(db, tid)));
    }
    let describe = |member: vlie_workspace_type_index::SourceTopLevel<'_>| {
        format!(
            "{:?} {} {} {} {:?} {}",
            super::origin(db, member.facade),
            member.package.text(db),
            member.file.index(),
            member.item_index,
            member.visibility,
            member.is_extension
        )
    };
    for package in ["", "p", "p.q", "missing"] {
        rows.push(format!(
            "prefix {package} {} {}",
            index.has_package_prefix(package),
            source_declares_top_level_under(db, package)
        ));
        for (name, tid) in index.types_in_package(package) {
            rows.push(format!(
                "package {package} {name} {:?}",
                super::origin(db, *tid)
            ));
        }
        for name in [
            "C",
            "OnlyAClass",
            "Api",
            "RootKt",
            "PlainKt",
            "Named",
            "missing",
        ] {
            rows.push(format!(
                "lookup {package} {name} {:?}",
                index
                    .lookup(package, name)
                    .iter()
                    .map(|&id| super::origin(db, id))
                    .collect::<Vec<_>>()
            ));
        }
        for (name, member) in source_callables_in(db, package) {
            rows.push(format!(
                "member {name} {} {}",
                describe(member),
                member.is_function
            ));
        }
        for alias in source_package_aliases(db, package, "f") {
            rows.push(format!(
                "alias {} {} {:?}",
                alias.file.index(),
                alias.item_index,
                alias.visibility
            ));
        }
        for &file in db.workspace().unwrap().files(db).iter() {
            for member in source_package_members(db, file, package, "f") {
                rows.push(format!(
                    "reader {} {} {}",
                    file.index(),
                    describe(member),
                    member.is_function
                ));
            }
        }
    }
    for (name, callable) in source_callables_without_receiver(db, &|_| true) {
        let description = match callable {
            SourceCallable::Member(member) => describe(member),
            SourceCallable::TypeAlias(alias) => format!(
                "{} {} {:?}",
                alias.file.index(),
                alias.item_index,
                alias.visibility
            ),
        };
        rows.push(format!("non-extension {name} {description}"));
    }
    for unit in vlie_item_tree::module_units::symbol_units(db).iter() {
        for (name, member) in source_members_in_unit(db, *unit) {
            rows.push(format!("unit {name} {}", describe(*member)));
        }
    }
    for &file in db.workspace().unwrap().files(db).iter() {
        let source = db.lookup_file(file).unwrap();
        rows.push(format!(
            "facade {} {:?} {:?}",
            file.index(),
            source_facade_name(db, source),
            source_facade(db, source).map(|id| super::origin(db, id))
        ));
        for (package, name) in [
            ("p.q", "Api"),
            ("p.q", "PlainKt"),
            ("p.q", "Named"),
            ("", "RootKt"),
        ] {
            rows.push(format!(
                "parts {} {package} {name} {:?}",
                file.index(),
                source_facade_parts_for_file(db, file, package, name).map(|ids| ids
                    .into_iter()
                    .map(|id| super::origin(db, id))
                    .collect::<Vec<_>>())
            ));
        }
    }
    rows
}

#[test]
fn live_stored_and_shared_trees_give_the_same_tables() {
    let mut live = Workspace::of(&FILES);
    let expected = [
        "p.q 0 1 true Public false",
        "p.q 0 2 true Private true",
        "p.q 0 3 false Internal false",
        "p.q 1 0 false Public true",
        " 4 0 true Public false",
        "p.q 0 4 Protected",
        "Api [0, 1] Some(2)",
        "PlainKt [2] None",
        "Named [3] None",
        "RootKt [4] Some(1)",
    ];
    let mut found = answers(live.seal());
    found[..6].sort();
    let mut expected = expected.map(ToOwned::to_owned);
    expected[..6].sort();
    assert_eq!(found, expected);

    let store = vlie_test_mocks::MemoryCheckout::new(std::path::Path::new("/workspace"));
    let indexes = [erased::<ItemTreeIndex>(), erased::<TypeIndexPersist>()];
    let written = persist(live.db.db(), &store, &live.sources, &indexes).unwrap();
    assert_eq!(written, FILES.len() * indexes.len());
    let complete = complete_answers(live.db.db());
    let reads = ["unversioned_item_tree"];
    let in_order = |db: &VlieDatabase| {
        let mut found = answers(db);
        found[..6].sort();
        assert_eq!(found, expected);
        assert_eq!(complete_answers(db), complete);
    };

    let mut stored = Workspace::of(&FILES);
    stored.seal();
    let loaded = load(stored.db.db_mut(), &store, &stored.sources, &indexes);
    assert_eq!(loaded, FILES.len());
    assert_eq!(stored.executed(reads, in_order), [0], "no tree is built");

    let trees = FILES.map(|_| Arc::new(Tree::default()));
    // The first database computes the trees, the second only reads them.
    for _ in 0..2 {
        let mut shared = Workspace::of(&FILES);
        for (at, (_, path, text)) in FILES.iter().enumerate() {
            let content = SharedContent {
                content_hash: ContentHash::of(text),
                language: language(path),
                artifacts: trees[at].clone(),
            };
            let source = shared.sources[at];
            source.set_shared(shared.db.db_mut()).to(Some(content));
        }
        in_order(shared.seal());
        assert!(trees.iter().all(|tree| tree.0.get().is_some()));
    }
}

/// A source path with Windows separators names the class by its last part.
#[test]
fn a_windows_path_names_the_class_by_its_file() {
    let mut workspace = Workspace::of(&[("", "C:\\src\\tool.kt", "package p\nfun f() {}")]);
    workspace.seal();
    let db = workspace.db.db();
    assert_eq!(source_files_for_facade(db, "p", "ToolKt").len(), 1);
    assert!(source_files_for_facade(db, "p", "C:\\src\\toolKt").is_empty());
}
