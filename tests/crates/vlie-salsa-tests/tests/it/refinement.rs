// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use vlie_salsa::{Compilation, TestDb};
use vlie_salsa::{CompilationId, FileCompilations, TargetPlatform};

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
