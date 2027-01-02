// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which declarations a compilation sees, and how near each is.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use salsa::Setter as _;
use vlie_core::TargetPlatform;
use vlie_declaration_visibility::{
    compilation_distance, compilation_id_distance, compilation_of_file, compilation_sees,
    filter_module_visible,
};
use vlie_salsa::{Compilation, DeclOrigin, FileId, FqName, TypeId, VlieDatabase};

use super::{Executed, World, id};

/// A declaration of another module, which its module's order ranks.
const OTHER_MODULE: u32 = u32::MAX;
/// A file no compilation compiles, after every compilation of the module.
const UNOWNED: u32 = u32::MAX - 1;

/// What `reader` sees of `files`, by the name each has.
fn seen<'a>(db: &VlieDatabase, reader: &str, files: &[(&'a str, FileId)]) -> Vec<&'a str> {
    files
        .iter()
        .filter(|(_, file)| compilation_distance(db, &id(reader), *file).is_some())
        .map(|(name, _)| *name)
        .collect()
}

/// One view of the file at `path` for each owner.
fn views<'a>(world: &mut World, path: &str, owners: &[&'a str]) -> Vec<(&'a str, FileId)> {
    owners
        .iter()
        .map(|owner| (*owner, world.add(owner, path, "class C")))
        .collect()
}

/// A file reads as its own compilation, else as the `main` of its module,
/// unless the recorded compilations say the module has none.
#[test]
fn a_file_reads_as_its_compilation_or_its_modules_main() {
    let bare = World::default();
    assert_eq!(compilation_of_file(bare.db.db(), FileId::new(0)), None);

    let mut unsynced = World::default();
    let file = unsynced.file("app");
    let stray = unsynced.file("");
    let db = unsynced.seal();
    assert_eq!(compilation_of_file(db, file), Some(id("app/main")));
    assert_eq!(compilation_of_file(db, stray), None);

    let mut synced = World::default();
    synced.compile("app/main", &[]);
    synced.compile("app/test", &["app/main"]);
    synced.compile("tool/jvm", &[]);
    let own = synced.file("app/test");
    let left_out = synced.file("app");
    let no_main = synced.file("tool");
    let stray = synced.file("");
    let db = synced.seal();
    assert_eq!(compilation_of_file(db, own), Some(id("app/test")));
    assert_eq!(compilation_of_file(db, left_out), Some(id("app/main")));
    assert_eq!(compilation_of_file(db, no_main), None);
    assert_eq!(compilation_of_file(db, stray), None);
}

/// A reader no compilation stands for sees the whole workspace, and one the
/// model gives a compilation sees what that compilation does.
#[test]
fn a_reader_without_a_compilation_sees_everything() {
    let mut unsynced = World::default();
    let [a, b] = ["app", "lib"].map(|owner| unsynced.file(owner));
    let db = unsynced.seal();
    assert!(compilation_sees(db, a, b));
    assert_eq!(compilation_distance(db, &id("app/main"), a), None);

    let mut synced = World::default();
    synced.compile("app/main", &[]);
    synced.compile("app/test", &["app/main"]);
    let main = synced.file("app/main");
    let test = synced.file("app/test");
    let left_out = synced.file("app");
    let stray = synced.file("");
    let db = synced.seal();
    assert!(compilation_sees(db, stray, test));
    // It reads as `main`, which never sees a test.
    assert!(compilation_sees(db, left_out, main));
    assert!(!compilation_sees(db, left_out, test));
}

/// Each edge of the own module adds one, the shortest way counts, and every
/// kind of edge within the module is one.
#[test]
fn distances_count_the_edges_of_the_shortest_way() {
    let mut world = World::default();
    // The longer way is the later edge, which a walk in depth takes first.
    world.compile("app/test", &["app/near", "app/far"]);
    world.compile("app/far", &["app/middle"]);
    world.compile("app/middle", &["app/base"]);
    world.compile("app/near", &["app/base"]);
    world.compile("app/base", &["app/test"]);
    world.compile("app/beside", &["app/test"]);
    world.compile("app/refining", &[]).kmp_depends_on = vec![id("app/near")];
    world.compile("app/friend", &[]).friend_compilations = vec![id("app/refining")];
    let owners = [
        "app/test",
        "app/near",
        "app/far",
        "app/base",
        "app/middle",
        "app/beside",
    ];
    let files = owners.map(|owner| world.file(owner));
    let unowned = world.file("app");
    let db = world.seal();
    let from = |reader: &str| files.map(|file| compilation_distance(db, &id(reader), file));
    assert_eq!(
        from("app/test"),
        [Some(0), Some(1), Some(1), Some(2), Some(2), None]
    );
    assert_eq!(
        from("app/friend"),
        [Some(4), Some(2), Some(5), Some(3), Some(6), None],
        "friend, then refinement, then the class path and its cycle"
    );
    for reader in ["app/test", "app/friend"] {
        assert_eq!(
            compilation_distance(db, &id(reader), unowned),
            Some(UNOWNED)
        );
    }
}

/// A compilation the table doesn't hold sees nothing of its own module but
/// itself, while another module stays whole.
#[test]
fn an_unrecorded_compilation_sees_nothing_of_its_module() {
    let mut world = World::default();
    world.compile("app/main", &["lib/gone"]);
    world.compile("lib/main", &[]);
    world.depend("app", &["lib"]);
    world.depend("lib", &[]);
    let main = world.file("app/main");
    let gone = world.file("app/gone");
    let lib = world.file("lib/main");
    let lib_gone = world.file("lib/gone");
    let db = world.seal();
    assert_eq!(compilation_distance(db, &id("app/gone"), main), None);
    assert_eq!(compilation_distance(db, &id("app/gone"), gone), Some(0));
    assert_eq!(
        compilation_distance(db, &id("app/gone"), lib),
        Some(OTHER_MODULE)
    );
    // An edge to a compilation the table doesn't hold reads the module.
    for file in [lib, lib_gone] {
        assert_eq!(
            compilation_distance(db, &id("app/main"), file),
            Some(OTHER_MODULE)
        );
    }
}

/// ADR-0437: an edge to one of a module's compilations reads every one of
/// its kind, because they share an output.
#[test]
fn an_edge_reads_every_compilation_of_its_kind() {
    const LIB: [&str; 4] = ["main", "extra", "test", "fixtures"];
    let output: &[&str] = &["main", "extra"];
    let test_output: &[&str] = &["test", "fixtures"];
    let cases: &[(&[&str], &[&str])] = &[
        (&[], &[]),
        (&["lib/main"], output),
        (&["lib/extra"], output),
        (&["lib/test"], test_output),
        (&["lib/fixtures"], test_output),
        (&["lib/gone"], &LIB),
        (&["lib/main", "lib/test"], &LIB),
        // Its own `main` reads the module, and a third module doesn't pass
        // on what it reads.
        (&["app/main"], output),
        (&["third/main"], &[]),
    ];
    for (edges, expected) in cases {
        let mut world = World::default();
        world.compile("app/reader", edges);
        world.compile("app/main", &["lib/main"]);
        world.compile("third/main", &["lib/main"]);
        for name in LIB {
            world.compile(&format!("lib/{name}"), &[]);
        }
        world.tests = BTreeSet::from([id("lib/test"), id("lib/fixtures")]);
        world.depend("app", &["lib", "third"]);
        world.depend("third", &["lib"]);
        world.depend("lib", &[]);
        let files = LIB.map(|name| (name, world.file(&format!("lib/{name}"))));
        let db = world.seal();
        assert_eq!(seen(db, "app/reader", &files), *expected, "{edges:?}");
    }
}

/// A module whose edges the model doesn't state sees every module and every
/// module sees it. A friend of another module is no classpath edge.
#[test]
fn a_module_of_unknown_edges_sees_and_is_seen() {
    for (stated, sees) in [
        (&["app", "lib"][..], false),
        (&["app"], true),
        (&["lib"], true),
        (&[], true),
    ] {
        let mut world = World::default();
        world.compile("app/main", &[]).friend_compilations = vec![id("lib/main")];
        world.compile("lib/main", &[]);
        for module in stated {
            world.depend(module, &[]);
        }
        let reader = world.file("app/main");
        let lib = world.file("lib/main");
        let db = world.seal();
        assert_eq!(compilation_sees(db, reader, lib), sees, "{stated:?}");
    }
}

/// The multiplatform library `lib` with one shared set for all of its
/// targets and one for the web ones, and the application `app`, whose own
/// targets are the JVM and JavaScript.
fn multiplatform() -> World {
    use TargetPlatform::{Common, Js, Jvm, Wasm};
    let mut world = World::default();
    let mut set = |name: &str, platform, refines: &[&str], edges: &[&str]| {
        let set = world.compile(name, edges);
        set.target_platform = platform;
        set.kmp_depends_on = super::ids(refines);
    };
    set("lib/commonMain", Common, &[], &[]);
    set("lib/webMain", Common, &["lib/commonMain"], &[]);
    set("lib/jvmMain", Jvm, &["lib/commonMain"], &[]);
    set("lib/jsMain", Js, &["lib/webMain"], &[]);
    set("lib/wasmJsMain", Wasm, &["lib/webMain"], &[]);
    set("lib/bench", Jvm, &[], &[]);
    set("app/commonMain", Common, &[], &["lib/commonMain"]);
    set(
        "app/webMain",
        Common,
        &["app/commonMain"],
        &["lib/commonMain"],
    );
    set("app/jvmMain", Jvm, &["app/commonMain"], &["lib/jvmMain"]);
    set("app/jsMain", Js, &["app/webMain"], &["lib/jsMain"]);
    set("tool/main", Jvm, &[], &["lib/jvmMain"]);
    for module in ["lib", "app", "tool"] {
        world.depend(module, &[]);
    }
    world
}

/// kotlinc shows a source set the library's shared sets compiled for each of
/// its own targets, and of the platform sets the one it is linked against.
#[test]
fn a_source_set_reads_the_sets_compiled_for_all_its_targets() {
    const LIB: [&str; 6] = [
        "commonMain",
        "webMain",
        "jvmMain",
        "jsMain",
        "wasmJsMain",
        "bench",
    ];
    let mut world = multiplatform();
    let files = LIB.map(|name| (name, world.file(&format!("lib/{name}"))));
    let db = world.seal();
    let cases: &[(&str, &[&str])] = &[
        ("app/commonMain", &["commonMain", "bench"]),
        ("app/webMain", &["commonMain", "webMain", "bench"]),
        ("app/jvmMain", &["commonMain", "jvmMain", "bench"]),
        ("app/jsMain", &["commonMain", "webMain", "jsMain", "bench"]),
        ("tool/main", &["commonMain", "jvmMain", "bench"]),
    ];
    for (reader, expected) in cases {
        assert_eq!(seen(db, reader, &files), *expected, "{reader}");
    }
}

/// Of the views of one physical file a reader sees only the nearest: the
/// shortest class path edge, then the order of its module's dependencies.
#[test]
fn the_nearest_view_of_a_shared_file_hides_the_others() {
    let mut world = multiplatform();
    world.compile("near/main", &[]);
    world.compile("near/extra", &[]);
    world.compile("twin/main", &[]);
    world.compile(
        "app/jvmMain",
        &["lib/jvmMain", "near/main", "twin/main", "apart/main"],
    );
    world.compile("apart/main", &[]);
    world.compile("loose/main", &[]);
    world.depend("app", &["lib", "twin", "near", "apart"]);
    for module in ["near", "twin", "apart"] {
        world.depend(module, &[]);
    }
    let cases: &[(&[&str], &[&str])] = &[
        // A set the edge only refines is one step further than an edge's own.
        (&["lib/commonMain", "near/main"], &["near/main"]),
        // So is a compilation that only shares the edge's output.
        (&["near/extra", "near/main"], &["near/main"]),
        (&["near/extra", "twin/main"], &["twin/main"]),
        // Equal edges fall back to the order the module lists them in.
        (&["near/main", "twin/main"], &["twin/main"]),
        (&["near/extra", "lib/commonMain"], &["lib/commonMain"]),
        // No edge leads to `loose`, whose module states none.
        (&["apart/main", "loose/main"], &["apart/main"]),
        (&["near/main"], &["near/main"]),
    ];
    let files: Vec<_> = (0..)
        .zip(cases)
        .map(|(case, (owners, _))| views(&mut world, &format!("generated/{case}.kt"), owners))
        .collect();
    let db = world.seal();
    for ((owners, expected), files) in cases.iter().zip(&files) {
        assert_eq!(seen(db, "app/jvmMain", files), *expected, "{owners:?}");
    }
}

/// Nothing prefers one of two views at the same distance, and a file without
/// a path is no view of another.
#[test]
fn views_of_equal_rank_stay_visible() {
    let mut world = World::default();
    world.compile("app/main", &["app/left", "app/right"]);
    world.compile("app/left", &[]);
    world.compile("app/right", &["app/below"]);
    world.compile("app/below", &[]);
    world.compile("x/main", &[]);
    world.compile("y/main", &[]);
    let beside = views(&mut world, "gen/A.kt", &["app/left", "app/right"]);
    let below = views(&mut world, "gen/B.kt", &["app/below", "app/left"]);
    let unknown = views(&mut world, "gen/C.kt", &["x/main", "y/main"]);
    let synthetic = views(&mut world, "", &["app/below", "app/left"]);
    // The table may name a file the database no longer holds.
    world.files.insert(FileId::new(900), id("app/left"));
    let db = world.seal();
    assert_eq!(seen(db, "app/main", &beside), ["app/left", "app/right"]);
    assert_eq!(seen(db, "app/main", &below), ["app/left"]);
    assert_eq!(seen(db, "app/main", &unknown), ["x/main", "y/main"]);
    assert_eq!(seen(db, "app/main", &synthetic), ["app/below", "app/left"]);
}

/// `filter_module_visible` over one candidate for each of `owners`, with a
/// bytecode and an error candidate in front, as the positions kept.
fn ranked(world: &mut World, module: &str, reader: Option<&str>, owners: &[&str]) -> Vec<usize> {
    let files: Vec<FileId> = owners
        .iter()
        .enumerate()
        .map(|(at, owner)| world.add(owner, &format!("src/{at}.java"), "class C {}"))
        .collect();
    let db = world.seal();
    let sources = files.into_iter().map(DeclOrigin::Source);
    let candidates: Vec<TypeId<'_>> = [DeclOrigin::Bytecode, DeclOrigin::Error]
        .into_iter()
        .chain(sources)
        .map(|origin| TypeId::new(db, origin, FqName::from_segments("p", &["C"])))
        .collect();
    let reader = reader.map(id);
    filter_module_visible(db, &module.into(), reader.as_ref(), &candidates)
        .iter()
        .map(|kept| candidates.iter().position(|c| c == kept).expect("kept"))
        .collect()
}

/// ADR-0387: a module's own declarations come first, then those of its
/// dependencies as it lists them, then what no module's edges rank. The
/// dependency of a dependency is out of reach.
#[test]
fn candidates_rank_by_the_modules_dependencies() {
    let owners = ["b", "loose", "deep", "app", "a", "", "b", "app"];
    let edges = |world: &mut World| {
        // A repeated entry and the module itself keep their first rank.
        world.depend("app", &["b", "app", "a", "b"]);
        world.depend("a", &["deep"]);
        world.depend("b", &[]);
        world.depend("deep", &[]);
    };
    let mut world = World::default();
    edges(&mut world);
    assert_eq!(
        ranked(&mut world, "app", None, &owners),
        [5, 9, 2, 8, 6, 0, 1, 3, 7]
    );
    let mut world = World::default();
    edges(&mut world);
    assert_eq!(
        ranked(&mut world, "a", None, &owners),
        [6, 4, 0, 1, 3, 7],
        "`a` sees itself and `deep`, and nothing of `app` or `b`"
    );
}

/// Without edges for the reading module there is nothing to drop or rank.
#[test]
fn a_module_without_stated_edges_keeps_every_candidate() {
    let owners = ["b", "app"];
    let all = [0, 1, 2, 3];
    assert_eq!(
        ranked(&mut World::default(), "app", None, &["", ""]),
        all,
        "no modules"
    );
    assert_eq!(
        ranked(&mut World::default(), "app", None, &owners),
        all,
        "no edges"
    );
    let mut world = World::default();
    world.depend("b", &[]);
    assert_eq!(
        ranked(&mut world, "app", None, &owners),
        all,
        "other edges only"
    );
}

/// A file on the reader's own source path ranks as its module's, whichever
/// module it is of.
#[test]
fn a_source_path_candidate_ranks_as_the_modules_own() {
    for (reader, kept) in [
        (Some("app/main"), &[3, 4, 2, 0, 1][..]),
        (Some("app/test"), &[4, 2, 0, 1]),
        (None, &[4, 2, 0, 1]),
    ] {
        let mut world = World::default();
        world.depend("app", &["a"]);
        world.depend("a", &[]);
        world.depend("far", &[]);
        world.compile("app/main", &[]);
        world.compile("app/test", &[]);
        world.source_paths(&[("app/main", Some(&["src"])), ("app/test", None)], &[]);
        // Only the file of `far` lies on the source path: the module's edges
        // rank the other two before the path is asked.
        assert_eq!(
            ranked(&mut world, "app", reader, &["a", "far", "app"]),
            kept,
            "{reader:?}"
        );
    }
}

/// The distances follow the table: an edge added to it is seen at once, and
/// a change that leaves every edge alone walks no compilation again.
#[test]
fn distances_follow_the_edges_alone() {
    let executed = Executed::default();
    let mut world = World {
        db: executed.database(),
        ..World::default()
    };
    world.compile("app/main", &[]);
    world.compile("app/test", &["app/main"]);
    let main = world.file("app/main");
    let test = world.file("app/test");
    world.seal();
    let table = world.table();
    let sees = |world: &World, file| {
        compilation_id_distance(world.db.db(), table, &id("app/main"), file).is_some()
    };
    assert!(sees(&world, main) && !sees(&world, test));

    let mut compilations = world.table.clone();
    compilations.get_mut(&id("app/test")).unwrap().archives = Some([].into());
    table
        .set_compilations(world.db.db_mut())
        .to(compilations.clone());
    let queries = ["compilation_graph", "own_module_closure_of"];
    let runs = executed.during(queries, || assert!(!sees(&world, test)));
    assert_eq!(runs, [1, 0]);

    let main = compilations.get_mut(&id("app/main")).unwrap();
    main.depends_on.push(id("app/test"));
    table.set_compilations(world.db.db_mut()).to(compilations);
    let runs = executed.during(queries, || assert!(sees(&world, test)));
    assert_eq!(runs, [1, 1]);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    /// Over any edges, the distances are those of a shortest way: zero for
    /// the reader alone, no edge skips a step, and every other compilation
    /// seen has an edge to it from one a step nearer.
    #[test]
    fn distances_are_the_shortest(edges in prop::collection::btree_set((0u8..7, 0u8..7), 0..20)) {
        let name = |at: u8| format!("app/c{at}");
        let mut world = World::default();
        let files: Vec<FileId> = (0..7).map(|at| world.file(&name(at))).collect();
        let mut table: BTreeMap<_, Compilation> =
            (0..7).map(|at| (id(&name(at)), Compilation::default())).collect();
        for (from, to) in &edges {
            let from = table.get_mut(&id(&name(*from))).unwrap();
            // The kind of an edge within the module doesn't matter.
            match to % 3 {
                0 => &mut from.depends_on,
                1 => &mut from.kmp_depends_on,
                _ => &mut from.friend_compilations,
            }
            .push(id(&name(*to)));
        }
        world.table = table;
        let db = world.seal();
        let distances: Vec<Option<u32>> = files
            .iter()
            .map(|file| compilation_distance(db, &id("app/c0"), *file))
            .collect();
        let at = |index: u8| distances[usize::from(index)];
        for index in 0..7 {
            prop_assert_eq!(at(index) == Some(0), index == 0);
            if let Some(distance) = at(index).filter(|distance| *distance > 0) {
                prop_assert!(edges
                    .iter()
                    .any(|(from, to)| *to == index && at(*from) == Some(distance - 1)));
            }
        }
        for (from, to) in edges {
            if let Some(distance) = at(from) {
                prop_assert!(at(to).is_some_and(|next| next <= distance + 1));
            }
        }
    }
}
