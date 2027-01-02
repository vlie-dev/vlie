// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use salsa::Setter as _;
use vlie_core::{JavaVersion, TargetVersions};
use vlie_ide_invalidation::declarations::{
    environment_fingerprint, workspace_declaration_fingerprint,
};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry, LanguageVersions,
    ModuleAssignments, TestDb,
};

#[test]
fn changing_test_compilation_membership_invalidates_declaration_fingerprints() {
    let mut db = TestDb::new();
    let (_, id) = db.add_java("package p; class A {}");
    db.seal_workspace();
    let compilation = CompilationId {
        module: "core".into(),
        name: "main".into(),
    };
    let table = FileCompilations::builder(
        [(id, compilation.clone())].into(),
        [(compilation.clone(), Compilation::default())].into(),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    let before = environment_fingerprint(db.db());
    let workspace_before = workspace_declaration_fingerprint(db.db());
    table.set_tests(db.db_mut()).to([compilation].into());
    assert_ne!(environment_fingerprint(db.db()), before);
    assert_ne!(workspace_declaration_fingerprint(db.db()), workspace_before);
    table.set_tests(db.db_mut()).to(BTreeSet::new());
    assert_eq!(environment_fingerprint(db.db()), before);
    assert_eq!(workspace_declaration_fingerprint(db.db()), workspace_before);
}

#[test]
fn changing_a_classpath_view_invalidates_the_environment_without_changing_archive_bytes() {
    let mut db = TestDb::new();
    let entry = JarEntry {
        path: "/dependencies/library.jar".into(),
        hash: [1; 16],
        release: None,
        sources: None,
        jdk_platform: false,
        source_set: None,
    };
    let input = ClasspathInput::new(db.db(), vec![entry.clone()].into());
    db.db_mut().set_classpath(input);
    let before = environment_fingerprint(db.db());
    for changed in [
        JarEntry {
            hash: [2; 16],
            ..entry.clone()
        },
        JarEntry {
            release: Some(11),
            ..entry.clone()
        },
        JarEntry {
            source_set: Some("commonMain".into()),
            ..entry.clone()
        },
        JarEntry {
            jdk_platform: true,
            ..entry.clone()
        },
        JarEntry {
            path: "/dependencies/renamed.jar".into(),
            ..entry.clone()
        },
    ] {
        input.set_jars(db.db_mut()).to(vec![changed].into());
        assert_ne!(environment_fingerprint(db.db()), before);
    }
    input.set_jars(db.db_mut()).to(vec![JarEntry {
        sources: Some("/dependencies/sources.jar".into()),
        ..entry
    }]
    .into());
    assert_eq!(environment_fingerprint(db.db()), before);
}

#[test]
fn dependency_order_declared_module_and_generated_roots_are_part_of_the_environment() {
    let mut db = TestDb::new();
    let module: smol_str::SmolStr = "app".into();
    let edges: Vec<smol_str::SmolStr> = vec!["one".into(), "two".into()];
    let table = ModuleAssignments::new(
        db.db(),
        BTreeMap::new(),
        [(module.clone(), edges.clone())].into(),
    );
    db.db_mut().set_module_assignments(table);
    let before = environment_fingerprint(db.db());
    let mut reversed = edges.clone();
    reversed.reverse();
    table
        .set_dependencies(db.db_mut())
        .to([(module.clone(), reversed)].into());
    assert_ne!(environment_fingerprint(db.db()), before);
    table
        .set_dependencies(db.db_mut())
        .to([(module.clone(), edges)].into());
    assert_eq!(environment_fingerprint(db.db()), before);
    table
        .set_declared_modules(db.db_mut())
        .to([(module, "p.app".into())].into());
    let declared = environment_fingerprint(db.db());
    assert_ne!(declared, before);
    table
        .set_generated_roots(db.db_mut())
        .to(["/generated".into()].into());
    assert_ne!(environment_fingerprint(db.db()), declared);
}

#[test]
fn changing_one_files_target_versions_invalidates_the_workspace() {
    let mut db = TestDb::new();
    let (_, file) = db.add_java("class A {}");
    db.seal_workspace();
    let versions = TargetVersions {
        java: JavaVersion(8),
        ..TargetVersions::default()
    };
    let table = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(table);
    let before = workspace_declaration_fingerprint(db.db());
    table.set_overrides(db.db_mut()).to([(
        file,
        TargetVersions {
            java: JavaVersion(11),
            ..versions
        },
    )]
    .into());
    assert_ne!(workspace_declaration_fingerprint(db.db()), before);
    table.set_overrides(db.db_mut()).to(BTreeMap::new());
    assert_eq!(workspace_declaration_fingerprint(db.db()), before);
}

#[test]
fn portable_archive_views_and_test_compilation_ids_hash_equally_in_sibling_worktrees() {
    let fingerprint = |root: &str, release| {
        let mut db = TestDb::new();
        let (_, file) = db.add_file_at(
            &format!("{root}/src/A.java"),
            "class A {}",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();
        let module: smol_str::SmolStr = format!("{root}/module").into();
        let assignments =
            ModuleAssignments::new(db.db(), [(file, module.clone())].into(), BTreeMap::new());
        assignments
            .set_workspace_roots(db.db_mut())
            .to([root.into()].into());
        db.db_mut().set_module_assignments(assignments);
        let compilation = CompilationId {
            module,
            name: "test".into(),
        };
        let table = FileCompilations::builder(
            [(file, compilation.clone())].into(),
            [(compilation.clone(), Compilation::default())].into(),
        )
        .new(db.db());
        table.set_tests(db.db_mut()).to([compilation].into());
        db.db_mut().set_file_compilations(table);
        let archive = JarEntry {
            path: format!("{root}/lib/archive.jar").into(),
            hash: [4; 16],
            release: Some(release),
            sources: None,
            jdk_platform: false,
            source_set: None,
        };
        let input = ClasspathInput::new(db.db(), vec![archive].into());
        db.db_mut().set_classpath(input);
        (
            environment_fingerprint(db.db()),
            workspace_declaration_fingerprint(db.db()),
        )
    };
    let main = fingerprint("/work/main", 11);
    assert_eq!(fingerprint("/work/sibling", 11), main);
    assert_ne!(fingerprint("/work/sibling", 17).0, main.0);
}

#[test]
fn archive_order_is_preserved_in_the_environment_fingerprint() {
    let mut db = TestDb::new();
    let archive = |name: &str, hash| JarEntry {
        path: format!("/deps/{name}.jar").into(),
        hash: [hash; 16],
        release: None,
        sources: None,
        jdk_platform: false,
        source_set: None,
    };
    let a = archive("a", 1);
    let b = archive("b", 2);
    let input = ClasspathInput::new(db.db(), vec![a.clone(), b.clone()].into());
    db.db_mut().set_classpath(input);
    let before = environment_fingerprint(db.db());
    input
        .set_jars(db.db_mut())
        .to(vec![b.clone(), a.clone()].into());
    assert_ne!(environment_fingerprint(db.db()), before);
    input
        .set_jars(db.db_mut())
        .to(vec![a.clone(), b.clone(), b.clone()].into());
    assert_ne!(environment_fingerprint(db.db()), before);
    input.set_jars(db.db_mut()).to(vec![a, b].into());
    assert_eq!(environment_fingerprint(db.db()), before);
}

#[test]
fn a_sibling_module_placement_changes_the_compilations_fingerprint() {
    use vlie_ide_invalidation::dependencies::closure_fingerprint;
    use vlie_salsa::{ModulePlacement, ModulePlacements};

    let mut db = TestDb::new();
    let (reader, reader_id) = db.add_file_at(
        "src/Reader.java",
        "package p; class Reader {}",
        vlie_salsa::Language::Java,
    );
    let (_, patch_id) = db.add_file_at(
        "src/Other.java",
        "package p; class Other {}",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();
    let compilation = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let compilations = FileCompilations::builder(
        [
            (reader_id, compilation.clone()),
            (patch_id, compilation.clone()),
        ]
        .into(),
        [(compilation, Compilation::default())].into(),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(compilations);
    let placements = ModulePlacements::new(db.db(), BTreeMap::new());
    db.db_mut().set_module_placements(placements);
    let fingerprints = |db: &TestDb| {
        (
            environment_fingerprint(db.db()),
            workspace_declaration_fingerprint(db.db()),
            closure_fingerprint(db.db(), reader),
        )
    };
    let before = fingerprints(&db);
    // Patching Other into java.base changes Reader's module readability,
    // although Reader never spells Other and neither source changes.
    for placement in [
        ModulePlacement::Patch {
            name: "java.base".into(),
        },
        ModulePlacement::Patch {
            name: "java.sql".into(),
        },
        ModulePlacement::SourcePath {
            name: "app".into(),
            root: "src".into(),
        },
    ] {
        let previous = fingerprints(&db);
        placements
            .set_by_file(db.db_mut())
            .to([(patch_id, placement)].into());
        let current = fingerprints(&db);
        assert_ne!(current.0, previous.0);
        assert_ne!(current.1, previous.1);
        assert_ne!(current.2, previous.2);
    }
    placements.set_by_file(db.db_mut()).to(BTreeMap::new());
    assert_eq!(fingerprints(&db), before);
}

#[test]
fn java_module_placement_fingerprints_are_portable_and_keep_logical_module_names() {
    use vlie_salsa::{ModulePlacement, ModulePlacements};

    let fingerprint = |root: &str, reverse: bool, module: &str| {
        let mut db = TestDb::new();
        let a = (format!("{root}/src/a/A.java"), "package a; class A {}");
        let b = (format!("{root}/src/b/B.java"), "package b; class B {}");
        let files = if reverse { [b, a] } else { [a, b] };
        let mut placements = BTreeMap::new();
        for (path, text) in files {
            let (_, id) = db.add_file_at(&path, text, vlie_salsa::Language::Java);
            let placement = if path.ends_with("A.java") {
                ModulePlacement::SourcePath {
                    name: module.into(),
                    root: format!("{root}/src/a").into(),
                }
            } else {
                ModulePlacement::Patch {
                    name: "java.sql".into(),
                }
            };
            placements.insert(id, placement);
        }
        db.seal_workspace();
        let assignments = ModuleAssignments::new(db.db(), BTreeMap::new(), BTreeMap::new());
        assignments
            .set_workspace_roots(db.db_mut())
            .to([root.into()].into());
        db.db_mut().set_module_assignments(assignments);
        let placements = ModulePlacements::new(db.db(), placements);
        db.db_mut().set_module_placements(placements);
        environment_fingerprint(db.db())
    };
    let main = fingerprint("/work/main", false, "m.app");
    assert_eq!(fingerprint("/work/other", true, "m.app"), main);
    assert_ne!(fingerprint("/work/other", true, "m.other"), main);
}

#[test]
fn same_path_module_placements_remain_distinct_by_compilation() {
    use vlie_salsa::{Language, ModulePlacement, ModulePlacements};

    let mut db = TestDb::new();
    let (_, main_file) = db.add_file_at("src/A.java", "class A {}", Language::Java);
    let (_, test_file) = db.add_file_at("src/A.java", "class A {}", Language::Java);
    db.seal_workspace();
    let main = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let test = CompilationId {
        module: "app".into(),
        name: "test".into(),
    };
    let compilations = FileCompilations::builder(
        [(main_file, main.clone()), (test_file, test.clone())].into(),
        [
            (main, Compilation::default()),
            (test, Compilation::default()),
        ]
        .into(),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(compilations);
    let java_base = ModulePlacement::Patch {
        name: "java.base".into(),
    };
    let java_sql = ModulePlacement::Patch {
        name: "java.sql".into(),
    };
    let table = ModulePlacements::new(
        db.db(),
        [
            (main_file, java_base.clone()),
            (test_file, java_sql.clone()),
        ]
        .into(),
    );
    db.db_mut().set_module_placements(table);
    let before = environment_fingerprint(db.db());
    table
        .set_by_file(db.db_mut())
        .to([(main_file, java_sql), (test_file, java_base)].into());
    assert_ne!(environment_fingerprint(db.db()), before);
}

#[test]
fn release_and_compilation_membership_changes_affect_the_correct_fingerprints() {
    use vlie_ide_invalidation::dependencies::closure_fingerprint;
    use vlie_salsa::Language;
    let mut db = TestDb::new();
    let (a, a_id) = db.add_file_at("a/A.java", "class A {}", Language::Java);
    let (b, b_id) = db.add_file_at("b/B.kt", "class B", Language::Kotlin);
    db.seal_workspace();
    let first = CompilationId {
        module: "core".into(),
        name: "main".into(),
    };
    let second = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let table = FileCompilations::builder(
        [(a_id, first.clone()), (b_id, second.clone())].into(),
        [
            (first.clone(), Compilation::default()),
            (second.clone(), Compilation::default()),
        ]
        .into(),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    let read = |db: &TestDb| {
        (
            environment_fingerprint(db.db()),
            workspace_declaration_fingerprint(db.db()),
            closure_fingerprint(db.db(), a),
            closure_fingerprint(db.db(), b),
        )
    };
    let before = read(&db);
    table.set_jar_releases(db.db_mut()).to([(first, 11)].into());
    let release = read(&db);
    assert_ne!(release.0, before.0);
    assert_ne!(release.1, before.1);
    assert_ne!(release.2, before.2);
    assert_ne!(release.3, before.3);
    table
        .set_by_file(db.db_mut())
        .to([(a_id, second.clone()), (b_id, second)].into());
    let moved = read(&db);
    assert_eq!(moved.0, release.0);
    assert_ne!(moved.1, release.1);
    assert_ne!(moved.2, release.2);
    assert_eq!(moved.3, release.3);
}

#[test]
fn observed_host_archive_bytes_and_unreadability_change_both_stamps() {
    use vlie_ide_invalidation::dependencies::closure_fingerprint;
    use vlie_test_mocks::{MemoryBinaryArchiveReader, field_class};

    let mut db = TestDb::new();
    let file = db.add_java("class User { p.Api field; }").0;
    db.seal_workspace();
    let path = std::path::PathBuf::from("virtual/api.jar");
    let mut first = MemoryBinaryArchiveReader::default();
    let entry = first.insert_zip(path.clone(), &[("p/Api.class", &field_class("p/Api", "I"))]);
    first.install(db.db_mut(), vec![entry.clone()]);
    let stamps = |db: &TestDb| {
        (
            environment_fingerprint(db.db()),
            workspace_declaration_fingerprint(db.db()),
            closure_fingerprint(db.db(), file),
        )
    };
    let before = stamps(&db);
    // Damage only a local header with the original central directory intact.
    let mut damaged = MemoryBinaryArchiveReader::default();
    let intact = damaged.insert_zip(path.clone(), &[("p/Api.class", &field_class("p/Api", "I"))]);
    assert_eq!(intact.hash, entry.hash);
    let corrupt = damaged.corrupt_first_local_header(&path);
    assert_eq!(corrupt.hash, entry.hash);
    damaged.install(db.db_mut(), vec![entry.clone()]);
    let corrupted = stamps(&db);
    assert_ne!(before.0, corrupted.0);
    assert_ne!(before.1, corrupted.1);
    assert_ne!(before.2, corrupted.2);
    let mut second = MemoryBinaryArchiveReader::default();
    second.insert_zip(path.clone(), &[("p/Api.class", &field_class("p/Api", "J"))]);
    second.install(db.db_mut(), vec![entry.clone()]);
    let after = stamps(&db);
    assert_ne!(before.0, after.0);
    assert_ne!(before.1, after.1);
    assert_ne!(before.2, after.2);
    MemoryBinaryArchiveReader::default().install(db.db_mut(), vec![entry.clone()]);
    let unreadable = stamps(&db);
    assert_ne!(after.0, unreadable.0);
    assert_ne!(after.1, unreadable.1);
    assert_ne!(after.2, unreadable.2);
    let mut restored = MemoryBinaryArchiveReader::default();
    restored.insert_zip(path, &[("p/Api.class", &field_class("p/Api", "I"))]);
    restored.install(db.db_mut(), vec![entry]);
    assert_eq!(stamps(&db), before);
}
