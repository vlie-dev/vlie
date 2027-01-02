// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Concurrent graph resolution follows the compilation's archive views.
use crate::archives::{Archives, ModuleInfo};
use crate::graphs::compile;
use crate::project::Project;
use salsa::Setter;
use std::sync::{Arc, Barrier};
use vlie_jpms::module_resolved;
use vlie_salsa::Compilation;

/// A JDK or module-path edit changes the resolved set of a compilation
/// that follows the edited requires edge. Other concurrent readers keep
/// their own resolution, both on the new revision and on warm snapshots.
#[test]
fn concurrent_resolution_follows_jdk_and_module_path_edits() {
    let mut archives = Archives::new()
        .standard_jdk()
        .jar(
            "lib.jar",
            Some(ModuleInfo {
                name: "lib",
                requires: &[("dep", true)],
                ..ModuleInfo::default()
            }),
            &[],
        )
        .jar(
            "dep.jar",
            Some(ModuleInfo {
                name: "dep",
                ..ModuleInfo::default()
            }),
            &[],
        );
    let jdk = Archives::new().jdk(&[
        (
            ModuleInfo {
                name: "java.base",
                ..ModuleInfo::default()
            },
            &[],
        ),
        (
            ModuleInfo {
                name: "java.sql",
                ..ModuleInfo::default()
            },
            &[],
        ),
        (
            ModuleInfo {
                name: "java.logging",
                ..ModuleInfo::default()
            },
            &[],
        ),
    ]);
    let replacement = Archives::new().jar(
        "lib.jar",
        Some(ModuleInfo {
            name: "lib",
            ..ModuleInfo::default()
        }),
        &[],
    );
    archives.include_sources(&jdk);
    archives.include_sources(&replacement);
    let (lib, dep) = (archives.entries[1].clone(), archives.entries[2].clone());
    let path = |lib: &vlie_salsa::JarEntry| {
        std::env::join_paths([&lib.path, &dep.path])
            .unwrap()
            .into_string()
            .unwrap()
    };
    let mut project = Project::new(&[
        (
            "a/module-info.java",
            "module a { requires java.sql; requires lib; }\n",
        ),
        (
            "b/module-info.java",
            "module b { requires java.logging; requires dep; }\n",
        ),
    ])
    .with_archives(archives)
    .javac(&["--module-path", &path(&lib)]);
    compile(
        &mut project,
        &[
            ("a/module-info.java", ":a/main"),
            ("b/module-info.java", ":b/main"),
        ],
        &[
            (":a/main", Compilation::default()),
            (":b/main", Compilation::default()),
        ],
        &[],
    );
    let files = ["a/module-info.java", "b/module-info.java"].map(|path| project.file(path));
    let resolve_at_once = |project: &Project| {
        let start = Barrier::new(files.len());
        std::thread::scope(|scope| {
            let readers = files.map(|file| {
                let db = project.db.db().clone();
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    ["java.logging", "dep"].map(|name| module_resolved(&db, file, name))
                })
            });
            readers.map(|reader| reader.join().unwrap())
        })
    };
    let assert_snapshots = |project: &Project, expected| {
        assert_eq!(
            resolve_at_once(project),
            expected,
            "first read of the revision"
        );
        assert_eq!(
            resolve_at_once(project),
            expected,
            "warm read of the revision"
        );
    };
    assert_snapshots(&project, [[true, true], [true, true]]);

    let classpath = project.db.db().classpath().unwrap();
    classpath.set_jars(project.db.db_mut()).to(Arc::from([
        jdk.entries[0].clone(),
        lib,
        dep.clone(),
    ]));
    assert_snapshots(&project, [[false, true], [true, true]]);

    let new_lib = &replacement.entries[0];
    classpath.set_jars(project.db.db_mut()).to(Arc::from([
        jdk.entries[0].clone(),
        new_lib.clone(),
        dep.clone(),
    ]));
    let project = project.javac(&["--module-path", &path(new_lib)]);
    assert_snapshots(&project, [[false, false], [true, true]]);
}
