// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use vlie_salsa::Compilation;
use vlie_salsa::{CompilationId, FileCompilations, TargetPlatform};
use vlie_test_mocks::TestDb;

fn id(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: name.into(),
    }
}

/// A source set's name, its platform and the sets it refines.
type Set<'a> = (&'a str, TargetPlatform, &'a [&'a str]);

/// The compilation table of modules, each a name and its source sets.
fn graph(fixture: &TestDb, modules: &[(&str, &[Set<'_>])]) -> FileCompilations {
    let mut table = BTreeMap::new();
    for (module, sets) in modules {
        for (name, platform, parents) in *sets {
            let compilation = Compilation {
                target_platform: *platform,
                kmp_depends_on: parents.iter().map(|parent| id(module, parent)).collect(),
                ..Compilation::default()
            };
            table.insert(id(module, name), compilation);
        }
    }
    FileCompilations::new(fixture.db(), BTreeMap::new(), table)
}

use TargetPlatform::{Android, Common, Js, Jvm, Native};

const LIB: &[Set<'_>] = &[
    ("commonMain", Common, &[]),
    ("nativeMain", Common, &["commonMain"]),
    ("appleMain", Common, &["nativeMain"]),
    ("iosMain", Native, &["appleMain"]),
    ("linuxMain", Native, &["nativeMain"]),
    ("jvmMain", Jvm, &["commonMain"]),
];

#[test]
fn ancestors_are_transitive_and_plain_compilations_stay_out() {
    let fixture = TestDb::new();
    let table = graph(&fixture, &[("lib", LIB), ("app", &[("main", Jvm, &[])])]);
    let refinement = table.refinement(fixture.db());
    assert!(refinement.refines(&id("lib", "iosMain"), &id("lib", "commonMain")));
    assert!(!refinement.refines(&id("lib", "jvmMain"), &id("lib", "nativeMain")));
    assert!(!refinement.refines(&id("lib", "commonMain"), &id("lib", "commonMain")));
    assert!(refinement.is_shared(&id("lib", "appleMain")));
    assert!(!refinement.is_shared(&id("lib", "iosMain")));
    assert!(!refinement.contains(&id("app", "main")));
}

/// kotlinc shows a source set the dependency's shared sets compiled for
/// all of its own targets.
#[test]
fn a_reader_is_covered_by_the_shared_sets_compiled_for_all_its_targets() {
    let app: &[Set<'_>] = &[
        ("commonMain", Common, &[]),
        ("darwinMain", Common, &["commonMain"]),
        ("iosMain", Native, &["darwinMain"]),
        ("desktopMain", Jvm, &["commonMain"]),
        ("androidMain", Android, &["commonMain"]),
    ];
    let web: &[Set<'_>] = &[("commonMain", Common, &[]), ("jsMain", Js, &["commonMain"])];
    let fixture = TestDb::new();
    let table = graph(&fixture, &[("lib", LIB), ("app", app), ("web", web)]);
    let refinement = table.refinement(fixture.db());
    let covers = |module: &str, reader: &str, declaring: &str| {
        let reader = id(module, reader);
        let platform = table.compilations(fixture.db())[&reader].target_platform;
        refinement.covers((&reader, platform), &id("lib", declaring))
    };
    for (module, reader, declaring, expected) in [
        ("app", "commonMain", "commonMain", true),
        ("app", "commonMain", "nativeMain", false),
        ("app", "darwinMain", "appleMain", true),
        // A renamed or Android target reads the library's JVM one.
        ("app", "desktopMain", "commonMain", true),
        ("app", "androidMain", "nativeMain", false),
        // The library has no counterpart of a JavaScript target.
        ("web", "commonMain", "commonMain", true),
    ] {
        assert_eq!(
            covers(module, reader, declaring),
            expected,
            "{module}:{reader} reads {declaring}"
        );
    }
}

#[test]
fn cyclic_kmp_depends_on_terminates_and_empty_graph_stays_empty() {
    let fixture = TestDb::new();
    let plain = graph(&fixture, &[("app", &[("main", Jvm, &[])])]);
    let empty = plain.refinement(fixture.db());
    assert!(empty.is_empty());
    assert!(empty.ancestors(&id("app", "main")).is_empty());
    assert!(!empty.covers((&id("app", "main"), Jvm), &id("lib", "commonMain")));

    let cyclic = graph(
        &fixture,
        &[("bad", &[("a", Common, &["b"]), ("b", Common, &["a"])])],
    );
    let refinement = cyclic.refinement(fixture.db());
    assert!(!refinement.is_empty());
    assert_eq!(
        refinement.ancestors(&id("bad", "a")).as_ref(),
        &[id("bad", "b")]
    );
    assert_eq!(
        refinement.ancestors(&id("bad", "b")).as_ref(),
        &[id("bad", "a")]
    );
}

/// A target is matched by its name before its platform and by its platform
/// before any other JVM one, and a name without the `Main` or `Test` suffix
/// is a target's own.
#[test]
fn a_target_reads_its_closest_counterpart() {
    let lib: &[Set<'_>] = &[
        ("commonMain", Common, &[]),
        ("mobileMain", Common, &["commonMain"]),
        ("serverMain", Common, &["commonMain"]),
        ("androidMain", Android, &["mobileMain"]),
        ("jvmMain", Jvm, &["serverMain"]),
        ("desktopMain", Jvm, &["commonMain"]),
    ];
    let fixture = TestDb::new();
    let table = graph(&fixture, &[("lib", lib)]);
    let refinement = table.refinement(fixture.db());
    for (reader, platform, server, mobile) in [
        // By name, with either suffix or none.
        ("jvmMain", Jvm, true, false),
        ("jvmTest", Jvm, true, false),
        ("jvm", Jvm, true, false),
        ("desktopMain", Jvm, false, false),
        ("androidTest", Android, false, true),
        // By platform: both JVM targets are as close, and one is a server.
        ("main", Jvm, true, false),
        ("phoneMain", Android, false, true),
        // The library has no native target to hold the reader to.
        ("iosMain", Native, true, true),
    ] {
        // No compilation of this module refines another, so the reader is
        // the one target it is compiled for.
        let reader = id("app", reader);
        let covers = |declaring| refinement.covers((&reader, platform), &id("lib", declaring));
        assert!(covers("commonMain"), "{reader:?}");
        assert_eq!(covers("serverMain"), server, "{reader:?}");
        assert_eq!(covers("mobileMain"), mobile, "{reader:?}");
        // A target's own set is no shared one but is compiled for itself.
        assert!(!refinement.is_shared(&id("lib", "jvmMain")));
        assert!(!covers("absentMain"), "{reader:?}");
    }
}

/// An edge to a source set the table doesn't describe still makes it an
/// ancestor, and a set listed as its own parent refines nothing by that, so
/// it stays a target of its own.
#[test]
fn an_edge_to_an_undescribed_set_counts_and_one_to_itself_does_not() {
    let fixture = TestDb::new();
    let sets: &[Set<'_>] = &[
        ("leaf", Jvm, &["gone", "leaf"]),
        ("alone", Jvm, &["alone"]),
        ("plain", Jvm, &[]),
    ];
    let table = graph(&fixture, &[("m", sets)]);
    let refinement = table.refinement(fixture.db());
    let [leaf, gone, alone, plain] = ["leaf", "gone", "alone", "plain"].map(|name| id("m", name));
    assert_eq!(
        refinement.ancestors(&leaf).as_ref(),
        std::slice::from_ref(&gone)
    );
    assert!(refinement.is_shared(&gone));
    assert!(!refinement.is_shared(&leaf) && !refinement.refines(&leaf, &leaf));
    assert!(refinement.covers((&plain, Jvm), &gone));
    assert!(!refinement.contains(&alone) && !refinement.contains(&plain));
}
