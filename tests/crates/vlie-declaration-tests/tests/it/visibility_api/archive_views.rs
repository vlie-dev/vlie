// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The archives a compilation reads and the order it searches them in.
//!
//! javac searches a module's patches, then the platform, then the class
//! path in its order, and reads nothing else.

use std::sync::Arc;

use salsa::Setter as _;
use vlie_core::TargetPlatform;
use vlie_declaration_visibility::{
    ArchiveSet, ClassCopy, ClassView, ClassViewKey, ViewDependence, archives_in, class_copy_named,
    class_view, class_views,
};
use vlie_salsa::{ClasspathInput, Compilation, JarEntry, PatchArchive, PlatformArchive};

use super::module_archives::jar;
use super::{Executed, World, id};

pub(super) fn plain(path: &str) -> JarEntry {
    JarEntry::new(path.into(), [0; 16])
}

fn platform(path: &str, release: Option<u16>) -> Option<PlatformArchive> {
    Some(PlatformArchive {
        path: path.into(),
        release,
    })
}

fn paths(paths: &[&str]) -> Option<Arc<[std::path::PathBuf]>> {
    Some(paths.iter().map(Into::into).collect())
}

fn patches(paths: &[&str]) -> Arc<[PatchArchive]> {
    paths
        .iter()
        .map(|path| PatchArchive {
            module: "java.base".into(),
            path: path.into(),
        })
        .collect()
}

/// A world whose class path pool is `pool`.
pub(super) fn pooled(pool: impl Into<Arc<[JarEntry]>>) -> World {
    let mut world = World::default();
    let classpath = ClasspathInput::new(world.db.db(), pool.into());
    world.db.set_classpath(classpath);
    world
}

/// The pool every rule below reads: two platforms, one of them at two
/// releases, two patches and two libraries.
const POOL: [&str; 7] = ["jdk8", "jdk21", "ct@11", "ct@17", "fix", "lib", "util"];

fn pool() -> Vec<JarEntry> {
    POOL.map(|name| match name.split_once('@') {
        Some((path, release)) => {
            JarEntry::at_release(path.into(), [0; 16], release.parse().unwrap())
        }
        None => plain(name),
    })
    .into()
}

/// The names of the archives `reader` reads, in search order.
fn order(world: &World, reader: &str, kotlin: bool) -> Vec<&'static str> {
    let db = world.db.db();
    let key = if kotlin {
        ClassViewKey::of_kotlin_compilation(db, id(reader))
    } else {
        ClassViewKey::of_compilation(db, id(reader))
    };
    archives_in(db, key)
        .into_iter()
        .map(|index| POOL[index as usize])
        .collect()
}

#[test]
fn each_reader_searches_patches_then_its_platform_then_its_class_path() {
    let mut world = pooled(pool());
    let mut compile = |name: &str, compilation| world.table.insert(id(name), compilation);
    compile(
        "m/eight",
        Compilation {
            archives: paths(&["util", "gone", "lib", "util"]),
            platform: platform("jdk8", None),
            ..Compilation::default()
        },
    );
    compile(
        "m/patched",
        Compilation {
            archives: paths(&["lib", "fix"]),
            platform: platform("ct", Some(17)),
            patches: patches(&["gone", "fix", "fix"]),
            ..Compilation::default()
        },
    );
    compile(
        "m/listing",
        Compilation {
            archives: paths(&["lib", "fix"]),
            platform: platform("ct", Some(11)),
            ..Compilation::default()
        },
    );
    compile(
        "m/unlisted",
        Compilation {
            platform: platform("jdk21", None),
            ..Compilation::default()
        },
    );
    compile("m/unknown", Compilation::default());
    compile(
        "m/mixed",
        Compilation {
            archives: paths(&["lib"]),
            platform: platform("jdk8", None),
            kotlin_platform: platform("jdk21", None),
            ..Compilation::default()
        },
    );
    world.seal();
    for (reader, kotlin, expected) in [
        ("m/eight", false, &["jdk8", "util", "lib"][..]),
        ("m/patched", false, &["fix", "ct@17", "lib"]),
        // Another compilation patches a module with `fix`, which is a
        // library like any other on this class path.
        ("m/listing", false, &["ct@11", "lib", "fix"]),
        // No recorded class path: every library, and no patch or platform
        // of another compilation.
        ("m/unlisted", false, &["jdk21", "lib", "util"]),
        (
            "m/unknown",
            false,
            &["jdk8", "jdk21", "ct@11", "ct@17", "lib", "util"],
        ),
        ("m/mixed", false, &["jdk8", "lib"]),
        ("m/mixed", true, &["jdk21", "lib"]),
        // Kotlin reads the one platform of a compilation that names one.
        ("m/eight", true, &["jdk8", "util", "lib"]),
        // The pool's order for a compilation the table doesn't hold.
        ("m/absent", false, &POOL),
    ] {
        assert_eq!(order(&world, reader, kotlin), expected, "{reader} {kotlin}");
    }
    let db = world.db.db();
    assert_eq!(
        archives_in(db, ClassViewKey::POOL),
        [0, 1, 2, 3, 4, 5, 6],
        "the pool"
    );
}

/// The Java release view is taken where the pool holds one, and the plain
/// archive otherwise, also for a patch.
#[test]
fn a_release_falls_back_to_the_plain_archive() {
    let at = |release| JarEntry::at_release("multi".into(), [0; 16], release);
    let mut world = pooled([plain("multi"), at(11), at(17), plain("one")]);
    for (name, release) in [("seventeen", 17), ("nine", 9)] {
        world.releases.insert(id(&format!("m/{name}")), release);
    }
    for name in ["m/seventeen", "m/nine", "m/open"] {
        world.compile(name, &[]).archives = paths(&["one", "multi"]);
    }
    let patching = world.compile("m/patching", &[]);
    patching.archives = paths(&[]);
    patching.patches = patches(&["multi"]);
    world.releases.insert(id("m/patching"), 11);
    let db = world.seal();
    for (reader, expected) in [
        ("m/seventeen", &[3, 2][..]),
        ("m/nine", &[3, 0]),
        ("m/open", &[3, 0]),
        ("m/patching", &[1]),
    ] {
        let key = ClassViewKey::of_compilation(db, id(reader));
        assert_eq!(archives_in(db, key), expected, "{reader}");
    }
}

/// A composite metadata archive gives a compilation the source sets its
/// model names, most specific first, and nobody else any of them.
#[test]
fn a_composite_archive_gives_the_named_source_sets_in_order() {
    let set = |name: &str| JarEntry::source_set_of("kit".into(), [0; 16], name.into());
    let mut world = pooled([
        set("commonMain"),
        set("jvmMain"),
        set("jsMain"),
        plain("lib"),
    ]);
    let shared = world.compile("m/shared", &[]);
    shared.archives = paths(&["lib", "kit"]);
    shared.kmp_source_sets = Arc::new(
        [(
            "kit".into(),
            Arc::from(["jvmMain".into(), "gone".into(), "commonMain".into()]),
        )]
        .into(),
    );
    world.compile("m/plain", &[]).archives = paths(&["lib", "kit"]);
    let db = world.seal();
    let read = |name| archives_in(db, ClassViewKey::of_compilation(db, id(name)));
    assert_eq!(read("m/shared"), [3, 1, 0]);
    assert_eq!(read("m/plain"), [3]);
}

/// Only a JVM target reads a JDK, and a JDK 8 boot archive is a part of it
/// though its name doesn't say so.
#[test]
fn a_target_without_a_jvm_reads_no_platform() {
    let boot = JarEntry::jdk_companion("jre/lib/jce.jar".into(), [0; 16]);
    let mut world = pooled([plain("jre/lib/rt.jar"), boot, plain("lib.jar")]);
    for (name, target) in [
        ("m/jvm", TargetPlatform::Jvm),
        ("m/android", TargetPlatform::Android),
        ("m/common", TargetPlatform::Common),
        ("m/js", TargetPlatform::Js),
        ("m/native", TargetPlatform::Native),
        ("m/wasm", TargetPlatform::Wasm),
    ] {
        world.compile(name, &[]).target_platform = target;
    }
    let db = world.seal();
    for (name, expected) in [
        ("m/jvm", &[0, 1, 2][..]),
        ("m/android", &[0, 1, 2]),
        ("m/common", &[2]),
        ("m/js", &[2]),
        ("m/native", &[2]),
        ("m/wasm", &[2]),
    ] {
        let key = ClassViewKey::of_compilation(db, id(name));
        assert_eq!(archives_in(db, key), expected, "{name}");
    }
}

/// A view takes its first archive's copy, the pool's first among archives it
/// doesn't rank, and none it hides.
#[test]
fn a_view_picks_the_copy_it_searches_first() {
    let mut world = pooled(pool());
    let unlisted = world.compile("m/main", &[]);
    unlisted.platform = platform("jdk21", None);
    world.compile("m/other", &[]).platform = platform("jdk8", None);
    let db = world.seal();
    let view = class_view(db, ClassViewKey::of_compilation(db, id("m/main"))).unwrap();
    let copy = |jar_index| ClassCopy {
        jar_index,
        class_path: "p/C.class".into(),
    };
    let picked = |indexes: &[u32]| {
        let copies: Vec<_> = indexes.iter().map(|index| copy(*index)).collect();
        view.pick(copies.iter()).map(|copy| copy.jar_index)
    };
    assert_eq!(picked(&[0, 1, 5]), Some(1));
    assert_eq!(picked(&[6, 5]), Some(5));
    assert_eq!(picked(&[0]), None);
    assert_eq!(picked(&[]), None);
    // An archive the pool doesn't hold is read after the ones it ranks.
    assert_eq!(picked(&[90, 1]), Some(1));
    assert_eq!(picked(&[90]), Some(90));
    assert!(view.hides(0) && !view.hides(1) && !view.hides(90));
    assert!(!ClassView::default().hides(0));
}

/// Each compilation has a Java view and a second one only where Kotlin reads
/// another platform, and equal views are one.
#[test]
fn equal_views_are_one_allocation() {
    let mut world = pooled(pool());
    for (name, kotlin) in [("m/a", "jdk8"), ("m/b", "jdk8"), ("m/c", "jdk21")] {
        let compilation = world.compile(name, &[]);
        compilation.platform = platform("jdk8", None);
        compilation.kotlin_platform = platform(kotlin, None);
    }
    world.seal();
    let table = world.table();
    let db = world.db.db();
    let classpath = vlie_salsa::Db::classpath(db).unwrap();
    let views = class_views(db, table, classpath);
    assert_eq!(views.views().count(), 4);
    let view = |kotlin, name: &str| {
        let key = if kotlin {
            ClassViewKey::of_kotlin_compilation(db, id(name))
        } else {
            ClassViewKey::of_compilation(db, id(name))
        };
        class_view(db, key).unwrap()
    };
    let java = view(false, "m/a");
    for (kotlin, name, same) in [
        (true, "m/a", true),
        (false, "m/b", true),
        (false, "m/c", true),
        (true, "m/c", false),
    ] {
        assert_eq!(Arc::ptr_eq(&java, &view(kotlin, name)), same, "{name}");
    }
    let shared = views.views().filter(|view| Arc::ptr_eq(view, &java));
    assert_eq!(shared.count(), 3);
}

/// The copy of a class is the one in the archive the reader searches first
/// among those that hold it.
#[test]
fn a_class_is_read_from_the_readers_first_copy() {
    let dir = tempfile::tempdir().unwrap();
    let archive = |name: &str, classes: &[&str]| {
        let entries: Vec<_> = classes.iter().map(|class| (*class, vec![])).collect();
        jar(dir.path(), name, &entries)
    };
    let pool = [
        archive("a.jar", &["p/C.class", "p/C$In.class"]),
        archive("b.jar", &["p/C.class"]),
        archive("c.jar", &["p/Only.class"]),
    ];
    let listed = |order: &[usize]| Some(order.iter().map(|at| pool[*at].path.clone()).collect());
    let orders: [(&str, &[usize]); 3] = [("m/ab", &[0, 1]), ("m/ba", &[1, 0]), ("m/b", &[1])];
    let mut world = pooled(pool.clone());
    for (name, order) in orders {
        world.compile(name, &[]).archives = listed(order);
    }
    let db = world.seal();
    let found = |key, name: &str| class_copy_named(db, key, name).map(|copy| copy.jar_index);
    let of = |name: &str| ClassViewKey::of_compilation(db, id(name));
    for (key, class, expected) in [
        (ClassViewKey::POOL, "p.C", Some(0)),
        (ClassViewKey::POOL, "p.C$In", Some(0)),
        (ClassViewKey::POOL, "p.C.In", None),
        (ClassViewKey::POOL, "p.Only", Some(2)),
        (of("m/ab"), "p.C", Some(0)),
        (of("m/ba"), "p.C", Some(1)),
        (of("m/ba"), "p.C$In", Some(0)),
        (of("m/b"), "p.C$In", None),
        (of("m/b"), "p.Only", None),
        (ClassViewKey::of_archive(db, 1).unwrap(), "p.C", Some(1)),
        (ClassViewKey::of_archive(db, 1).unwrap(), "p.Only", Some(2)),
    ] {
        assert_eq!(found(key, class), expected, "{key:?} {class}");
    }
    let bare = World::default();
    assert!(class_copy_named(bare.db.db(), ClassViewKey::POOL, "p.C").is_none());
    assert!(archives_in(bare.db.db(), ClassViewKey::POOL).is_empty());
}

/// A view follows its own compilation: another compilation's class path
/// leaves the archives a shared walk selects as they were.
#[test]
fn another_class_path_recomputes_no_selection() {
    let executed = Executed::default();
    let mut world = World {
        db: executed.database(),
        ..World::default()
    };
    let classpath = ClasspathInput::new(world.db.db(), pool().into());
    world.db.set_classpath(classpath);
    world.compile("m/main", &[]).archives = paths(&["lib", "util"]);
    world.compile("m/test", &[]).archives = paths(&["lib"]);
    world.seal();
    let table = world.table();
    let walk = |world: &World| {
        let db = world.db.db();
        let key = ClassViewKey::of_compilation(db, id("m/main"));
        let scope = ArchiveSet::new(db, &[5, 6][..]);
        archives_in(
            db,
            key.projected_for_walk(db, ViewDependence::Copies(scope)),
        )
    };
    let listing = |world: &World, name: &str, list: &[&str]| {
        let mut compilations = world.table.clone();
        compilations.get_mut(&id(name)).unwrap().archives = paths(list);
        compilations
    };
    let [lib_first, util_first] = [[5, 6, 0, 1, 2, 3, 4], [6, 5, 0, 1, 2, 3, 4]];
    assert_eq!(walk(&world), lib_first);

    let queries = [
        "class_views",
        "compilation_class_view",
        "archive_selection",
        "selection_class_view",
    ];
    let edited = listing(&world, "m/test", &["util"]);
    table.set_compilations(world.db.db_mut()).to(edited);
    let runs = executed.during(queries, || assert_eq!(walk(&world), lib_first));
    assert_eq!(runs, [1, 1, 0, 0]);

    let edited = listing(&world, "m/main", &["util", "lib"]);
    table.set_compilations(world.db.db_mut()).to(edited);
    let runs = executed.during(queries, || assert_eq!(walk(&world), util_first));
    assert_eq!(runs, [1, 1, 1, 1]);
}
