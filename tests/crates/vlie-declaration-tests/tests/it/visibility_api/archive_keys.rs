// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which view of the archives and the sources a reader's key names, and
//! which readers share a supertype walk.

use std::collections::BTreeSet;

use proptest::prelude::*;
use vlie_core::TargetPlatform;
use vlie_declaration_visibility::{
    ArchiveSet, ClassViewKey, CompilationView, SourceView, ViewDependence, archives_in, class_view,
};
use vlie_salsa::{TestDb, VlieDatabase};

use super::archive_views::{plain, pooled};
use super::{World, id};

/// What a key says about its reader: the compilation, whether it reads its
/// Kotlin platform, the source view and whether the reader is Kotlin.
fn facts(
    db: &VlieDatabase,
    key: ClassViewKey<'_>,
) -> (Option<CompilationView>, bool, SourceView, bool) {
    assert_eq!(
        key.compilation(db),
        key.compilation_view(db).as_ref().map(|view| &view.id),
        "both name the reader's compilation"
    );
    (
        key.compilation_view(db),
        key.is_kotlin_platform(),
        key.source_view(),
        key.is_kotlin_reader(),
    )
}

/// Java reads Kotlin source through its JVM projection, and a Kotlin file
/// reads its compilation's Kotlin platform. Without a compilation both read
/// the pool.
#[test]
fn a_files_key_follows_its_language_and_compilation() {
    use SourceView::{Declared, Jvm};
    let files = |world: &mut World, owner: &str| {
        ["A.java", "B.kt", "C.kts"].map(|name| world.add(owner, &format!("{owner}/{name}"), ""))
    };
    let view = |name: &str, kotlin| {
        Some(CompilationView {
            id: id(name),
            kotlin,
        })
    };

    let mut world = World::default();
    world.compile("app/main", &[]);
    world.compile("app/test", &[]);
    let test = files(&mut world, "app/test");
    let left_out = files(&mut world, "app");
    let stray = files(&mut world, "");
    let db = world.seal();
    let read = |file| facts(db, ClassViewKey::of_file(db, file));
    assert_eq!(read(test[0]), (view("app/test", false), false, Jvm, false));
    assert_eq!(
        read(left_out[0]),
        (view("app/main", false), false, Jvm, false)
    );
    assert_eq!(read(stray[0]), (None, false, Jvm, false));
    for script in [1, 2] {
        let declared = (view("app/test", true), true, Declared, true);
        assert_eq!(read(test[script]), declared);
        let declared = (view("app/main", true), true, Declared, true);
        assert_eq!(read(left_out[script]), declared);
        // A file in no compilation reads as every other such file does.
        assert_eq!(read(stray[script]), (None, false, Declared, false));
    }

    // Where nothing records compilations each Kotlin file is a Kotlin reader.
    let mut unsynced = World::default();
    let stray = files(&mut unsynced, "");
    let db = unsynced.seal();
    let read = |file| facts(db, ClassViewKey::of_file(db, file));
    assert_eq!(read(stray[0]), (None, false, Jvm, false));
    assert_eq!(read(stray[1]), (None, false, Declared, true));
    let missing = ClassViewKey::of_file(db, vlie_salsa::FileId::new(77));
    assert!(missing == ClassViewKey::POOL, "a file the database lacks");
}

/// Changing one part of a key keeps the others, and a stored compilation
/// view gives the key it was taken from.
#[test]
fn a_key_changes_one_part_at_a_time() {
    let db = TestDb::new();
    let db = db.db();
    let java = ClassViewKey::of_compilation(db, id("m/main"));
    let kotlin = ClassViewKey::of_kotlin_compilation(db, id("m/main"));
    assert!(java != kotlin);
    assert!(java != ClassViewKey::of_compilation(db, id("m/test")));
    for key in [java, kotlin] {
        let (view, platform, source, reader) = facts(db, key);
        assert_eq!(source, SourceView::Declared);
        let stored = view.clone().expect("a compilation's view");
        assert!(ClassViewKey::of_compilation_view(db, stored) == key);
        assert_eq!(
            facts(db, key.jvm()),
            (view, platform, SourceView::Jvm, reader)
        );
        assert!(key.jvm() != key && key.jvm().declared() == key && key.declared() == key);
        assert_eq!(
            facts(db, key.jvm().pooled()),
            (None, false, SourceView::Jvm, reader)
        );
    }
    assert!(java.pooled() == ClassViewKey::POOL);
    assert!(
        kotlin.pooled() != ClassViewKey::POOL,
        "still a Kotlin reader"
    );
}

/// A key builds for the target of its compilation, and for the JVM where no
/// table says otherwise.
#[test]
fn a_key_builds_for_its_compilations_target() {
    let mut world = World::default();
    let key = ClassViewKey::of_compilation(world.db.db(), id("m/js"));
    assert_eq!(key.target_platform(world.db.db()), TargetPlatform::Jvm);
    world.compile("m/js", &[]).target_platform = TargetPlatform::Js;
    let db = world.seal();
    for (key, expected) in [
        (
            ClassViewKey::of_compilation(db, id("m/js")),
            TargetPlatform::Js,
        ),
        (
            ClassViewKey::of_kotlin_compilation(db, id("m/js")),
            TargetPlatform::Js,
        ),
        (
            ClassViewKey::of_compilation(db, id("m/gone")),
            TargetPlatform::Jvm,
        ),
        (ClassViewKey::POOL, TargetPlatform::Jvm),
    ] {
        assert_eq!(key.target_platform(db), expected, "{key:?}");
    }
}

/// An archive's own view searches it first and the rest of the pool behind
/// it. There is none for a position outside the pool.
#[test]
fn an_archives_view_prefers_it() {
    let bare = TestDb::new();
    assert!(ClassViewKey::of_archive(bare.db(), 0).is_none());
    let world = pooled(["a.jar", "b.jar", "c.jar"].map(plain));
    let db = world.db.db();
    for (archive, expected) in [(0, [0, 1, 2]), (1, [1, 0, 2]), (2, [2, 0, 1])] {
        let key = ClassViewKey::of_archive(db, archive).expect("an archive of the pool");
        assert_eq!(archives_in(db, key), expected);
        assert_eq!(facts(db, key), (None, false, SourceView::Declared, false));
    }
    assert!(ClassViewKey::of_archive(db, 3).is_none());
}

/// Two readers share a walk exactly where they search the archives it
/// depends on alike.
#[test]
fn a_walk_is_shared_by_readers_that_search_its_archives_alike() {
    let mut world = pooled(["a.jar", "b.jar", "c.jar", "jdk", "jdk-kotlin"].map(plain));
    for (name, archives) in [
        ("m/abc", &["a.jar", "b.jar", "c.jar"][..]),
        ("m/cab", &["c.jar", "a.jar", "b.jar"]),
        ("m/ba", &["b.jar", "a.jar"]),
        ("m/a", &["a.jar"]),
    ] {
        world.compile(name, &[]).archives = Some(archives.iter().map(Into::into).collect());
    }
    let platform = |path: &str| {
        Some(vlie_salsa::PlatformArchive {
            path: path.into(),
            release: None,
        })
    };
    let mixed = world.table.get_mut(&id("m/abc")).unwrap();
    mixed.platform = platform("jdk");
    mixed.kotlin_platform = platform("jdk-kotlin");
    let db = world.seal();
    let scope = |archives: &[u32]| ViewDependence::Copies(ArchiveSet::new(db, archives));
    let java = |name: &str, dependence| {
        ClassViewKey::of_compilation(db, id(name)).projected_for_walk(db, dependence)
    };
    let ab = scope(&[0, 1]);
    assert!(java("m/abc", ab) == java("m/cab", ab), "`c` is outside");
    assert!(java("m/abc", ab) != java("m/ba", ab), "another order");
    assert!(java("m/ba", ab) != java("m/a", ab), "`b` is hidden");
    assert!(java("m/ba", scope(&[0])) == java("m/a", scope(&[0])));
    assert!(java("m/abc", scope(&[0, 2])) != java("m/cab", scope(&[0, 2])));
    assert!(
        java("m/a", scope(&[0])) != java("m/a", scope(&[0, 1])),
        "a hidden archive of the scope is not one outside it"
    );
    assert_eq!(archives_in(db, java("m/a", scope(&[1, 0]))), [0, 2, 3, 4]);
    assert_eq!(archives_in(db, java("m/abc", scope(&[]))), [0, 1, 2, 3, 4]);

    // A Kotlin reader walks its own platform and stays a Kotlin reader.
    let platforms = scope(&[3, 4]);
    let kotlin = ClassViewKey::of_kotlin_compilation(db, id("m/abc"));
    let walk = kotlin.projected_for_walk(db, platforms);
    assert_eq!(archives_in(db, walk), [4, 0, 1, 2]);
    assert!(walk.is_kotlin_reader() && !walk.is_kotlin_platform());
    assert_eq!(archives_in(db, java("m/abc", platforms)), [3, 0, 1, 2]);

    // A walk that depends on nothing is everyone's, and one that depends on
    // the compilation keeps it. Neither changes the source view.
    let key = kotlin.jvm();
    assert!(key.projected_for_walk(db, ViewDependence::None) == key.pooled());
    assert!(key.projected_for_walk(db, ViewDependence::Compilation) == key);
    let projected = key.projected_for_walk(db, ab);
    assert_eq!(projected.source_view(), SourceView::Jvm);
    // A key without a compilation has no more to leave out.
    for key in [ClassViewKey::POOL, java("m/ba", ab)] {
        assert!(key.projected_for_walk(db, scope(&[2])) == key);
    }
}

/// Without a class path or without the compilation there is nothing to
/// select, so the walk reads the pool.
#[test]
fn a_walk_without_a_view_reads_the_pool() {
    let mut world = World::default();
    world.compile("m/main", &[]);
    world.seal();
    let pooled = pooled([plain("a.jar")]);
    for (db, name) in [(world.db.db(), "m/main"), (pooled.db.db(), "m/main")] {
        let scope = ViewDependence::Copies(ArchiveSet::new(db, &[0][..]));
        for key in [
            ClassViewKey::of_compilation(db, id(name)),
            ClassViewKey::of_kotlin_compilation(db, id(name)),
        ] {
            assert!(class_view(db, key).is_none());
            assert!(key.projected_for_walk(db, scope) == key.pooled());
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    /// A walk that reads what two walks read depends on all of it: nothing
    /// adds nothing, archives add up, and the compilation covers the rest,
    /// in whatever order the walks are joined.
    #[test]
    fn joined_walks_depend_on_all_either_reads(
        walks in prop::collection::vec(
            prop_oneof![
                1 => Just(None),
                1 => Just(Some(None)),
                6 => prop::collection::btree_set(0u32..8, 1..4).prop_map(|set| Some(Some(set))),
            ],
            0..6,
        ),
    ) {
        let db = TestDb::new();
        let db = db.db();
        let dependence = |walk: &Option<Option<BTreeSet<u32>>>| match walk {
            None => ViewDependence::None,
            Some(None) => ViewDependence::Compilation,
            Some(Some(archives)) => {
                let archives: Vec<u32> = archives.iter().copied().collect();
                ViewDependence::Copies(ArchiveSet::new(db, &archives[..]))
            }
        };
        let union: BTreeSet<u32> = walks.iter().flatten().flatten().flatten().copied().collect();
        let expected = if walks.contains(&Some(None)) {
            ViewDependence::Compilation
        } else if union.is_empty() {
            ViewDependence::None
        } else {
            dependence(&Some(Some(union)))
        };
        let forward = walks
            .iter()
            .fold(ViewDependence::None, |all, walk| all.join(db, dependence(walk)));
        let backward = walks
            .iter()
            .rev()
            .fold(ViewDependence::None, |all, walk| dependence(walk).join(db, all));
        prop_assert!(forward == expected && backward == expected, "{walks:?}");
    }
}
