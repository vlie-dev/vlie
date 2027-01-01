// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::bootstrap::test_support::{java_module, module_with_roots, project};
use vlie_salsa::VlieDatabase;

#[test]
fn applying_a_replaced_archive_evicts_its_old_classpath_entries() {
    use vlie_store::Table;
    let root = tempfile::tempdir().unwrap();
    let jar = root.path().join("dependency.jar");
    let shared_cache_dir = root.path().join("shared-cache");
    // Hold a real version-initialized library cache lease across both applies
    // so both writes and assertions operate on the real table versions rather
    // than falling back to version 0 after idle retirement.
    let cache_lease = vlie_library_index::open_stub_cache_at(&shared_cache_dir).unwrap();
    let apply = |bytes: &[u8]| {
        std::fs::write(&jar, bytes).unwrap();
        let hash = compute_file_hash(&jar);
        let mut db = VlieDatabase::new();
        let warnings = apply_classpath(
            &mut db,
            ClasspathScan::reconciled(
                vec![JarEntry::new(jar.clone(), hash)],
                Vec::new(),
                &[root.path().into()],
                &shared_cache_dir,
                Some(cache_lease.clone()),
            ),
        );
        assert!(warnings.is_empty());
        hash
    };
    // The fixture owns both the archive and its shared cache, so a peer's
    // write lock cannot turn reconciliation into a read-only scan.
    let old = apply(b"archive a");
    let store = cache_lease.store();
    let key = vlie_store::archive_key(&old, "p/A.class");
    store
        .write(|w| {
            w.put(
                Table::DeclIndex,
                &old,
                &vlie_binary_archives::JarClassIndex::default(),
            )?;
            w.put(
                Table::Stubs,
                &key,
                &vlie_binary_declarations::ClassStub::new("p.A".into()),
            )
        })
        .unwrap();
    let present = || {
        store.present_masks(
            &[old.to_vec(), key.clone()],
            &[Table::Stubs, Table::DeclIndex],
        )
    };
    assert_eq!(present(), [Table::DeclIndex.bit(), Table::Stubs.bit()]);
    let before_status = vlie_store::inspect(&shared_cache_dir).unwrap();
    assert_eq!(before_status.tables["stubs"].entries, 1);
    assert_eq!(before_status.tables["decl_index"].entries, 1);

    assert_ne!(apply(b"archive b"), old);
    assert_eq!(present(), [0, 0]);
    assert!(
        store
            .get::<vlie_binary_declarations::ClassStub>(Table::Stubs, &key)
            .is_none()
    );
    assert!(
        store
            .get::<vlie_binary_archives::JarClassIndex>(Table::DeclIndex, &old)
            .is_none()
    );
    let after_status = vlie_store::inspect(&shared_cache_dir).unwrap();
    assert_eq!(
        after_status.tables["stubs"].entries, 0,
        "physical stub entries for the replaced archive must be evicted"
    );
    assert_eq!(
        after_status.tables["decl_index"].entries, 0,
        "physical decl_index entries for the replaced archive must be evicted"
    );
    drop(cache_lease);
}

#[test]
fn classpath_scan_transfers_library_lease_across_snapshot_rebuild_and_drop() {
    let root = tempfile::tempdir().unwrap();
    let shared_cache_dir = root.path().join("isolated-stubs");
    let jar = root.path().join("lib.jar");
    std::fs::write(&jar, b"jar-bytes").unwrap();
    let hash = compute_file_hash(&jar);

    let lease = vlie_library_index::open_stub_cache_at(&shared_cache_dir).unwrap();
    let weak = std::sync::Arc::downgrade(lease.store());
    let scan = ClasspathScan::reconciled(
        vec![JarEntry::new(jar, hash)],
        Vec::new(),
        &[root.path().into()],
        &shared_cache_dir,
        Some(lease),
    );
    assert!(vlie_store::Store::live_reader(&shared_cache_dir).is_some());

    let mut db = VlieDatabase::new();
    let warnings = apply_classpath(&mut db, scan);
    assert!(warnings.is_empty());
    assert!(weak.upgrade().is_some());

    // Snapshots (cloned database handles) retain the library cache lease
    // independently of the original db.
    let snapshot = db.clone();
    // Rebuilding into a fresh database also transfers the library cache lease.
    let rebuilt = db.rebuild_into(VlieDatabase::new());
    drop(db);
    assert!(
        weak.upgrade().is_some(),
        "snapshot and rebuilt db keep the library cache store live"
    );

    drop(snapshot);
    assert!(
        weak.upgrade().is_some(),
        "rebuilt db keeps the library cache store live after snapshot drops"
    );

    drop(rebuilt);
    assert!(
        weak.upgrade().is_none(),
        "dropping the final database handle retires the library cache store"
    );
    assert!(vlie_store::Store::live_reader(&shared_cache_dir).is_none());
}

/// REQ-9471: a compilation whose toolchain JDK has an image Vlie can't
/// read compiles against the detected JDK's view at its level, never
/// against the unreadable image as an empty platform.
#[test]
fn an_unreadable_toolchain_image_falls_back_to_the_detected_jdk() {
    let detected = platform_view(Some(11));
    if vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", detected.is_some()) {
        return;
    }
    let (view, view_release) = detected.unwrap();
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Main.java"), "class Main {}").unwrap();
    // A feature version no detected JDK has, so the toolchain's own
    // image is the one its compilation would read.
    let home = tmp.path().join("jdk-99");
    std::fs::create_dir_all(home.join("lib")).unwrap();
    std::fs::write(home.join("release"), "JAVA_VERSION=\"99\"\n").unwrap();
    let image = home.join("lib/modules");
    std::fs::write(&image, b"not a runtime image").unwrap();
    let config = vlie_project_model::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: Some("maven".to_string()),
        modules: vec![vlie_project_model::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![vlie_project_model::SourceRootConfig {
                path: "src/main/java".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: vec![vlie_project_model::CompilationConfig {
                name: "main".to_string(),
                source_roots: vec!["src/main/java".to_string()],
                scopes: vec!["main".to_string()],
                depends_on: Vec::new(),
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_module_compilations: Vec::new(),
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release: None,
                java_source: Some(11),
                java_compiler_args: None,
                java_compiler_command_line: false,
                java_home: Some(home.to_string_lossy().into_owned()),
                java_output: None,
                other_outputs: Vec::new(),
                classpath: Vec::new(),
                source_filter: None,
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            }],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let check = |reason: &str| {
        let scan = scan_classpath(&[tmp.path().to_path_buf()]);
        assert!(
            scan.0.iter().all(|jar| jar.path != image),
            "the unreadable image joined the classpath"
        );
        assert!(
            scan.0
                .iter()
                .any(|jar| jar.path == view && jar.release == view_release),
            "the detected JDK's view at 11 is missing from the classpath"
        );
        let [ClasspathWarning::UnreadableToolchain(warning)] = scan.1.as_slice() else {
            panic!("one warning for the toolchain JDK, got {:?}", scan.1);
        };
        assert_eq!(warning.home, home);
        assert!(warning.reason.contains(reason), "{warning}");
        assert!(warning.to_string().contains("vlie sync --resync"));

        let modules = resolve_synced_modules(tmp.path()).expect("the synced module");
        assert_eq!(
            modules[0].compilations["main"].platform,
            Some(vlie_salsa::PlatformArchive {
                path: view.clone(),
                release: view_release,
            })
        );
    };
    check("isn't a jimage runtime image");

    // A corrupt image still needs checking without a release file.
    std::fs::remove_file(home.join("release")).unwrap();
    check("isn't a jimage runtime image");

    // An uninstalled toolchain must have the same fallback and a warning.
    std::fs::remove_dir_all(&home).unwrap();
    check("lib/modules");
}

/// Confirms `bootstrap_classpath` adds a `kotlin-stdlib*.jar` entry when one is
/// discoverable on this host. Skips locally, and fails on CI, when no stdlib
/// is found.
#[test]
fn bootstrap_classpath_includes_kotlin_stdlib_when_available() {
    let Some(stdlib_path) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
        return;
    };

    let tmp = tempfile::TempDir::new().unwrap();
    let mut db = VlieDatabase::new();
    let warnings = bootstrap_classpath(&mut db, tmp.path());
    assert!(warnings.is_empty(), "{warnings:?}");

    let classpath = db.classpath().expect("classpath should be set");
    assert!(
        classpath
            .jars(&db)
            .iter()
            .any(|jar| jar.path == stdlib_path),
        "expected classpath to include the detected kotlin-stdlib jar at {stdlib_path:?}"
    );
    assert_eq!(
        db.availability(),
        vlie_salsa::AvailabilityLevel::FullSemantic
    );
}

#[test]
fn multi_release_dependencies_follow_each_compiler_and_share_plain_jars() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut modules = Vec::new();
    let mut deps = Vec::new();
    for (name, mr) in [("socket.jar", true), ("plain.jar", false)] {
        let path = root.join(name);
        let mut jar = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        jar.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        writeln!(jar, "Manifest-Version: 1.0\nMulti-Release: {mr}\n").unwrap();
        for (prefix, major) in [
            ("", 51),
            ("META-INF/versions/16/", 60),
            ("META-INF/versions/26/", 70),
        ] {
            jar.start_file(format!("{prefix}p/Socket.class"), opts)
                .unwrap();
            jar.write_all(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, major])
                .unwrap();
        }
        jar.finish().unwrap();
        deps.push(vlie_project_model::DependencyConfig {
            id: name.into(),
            group: "g".into(),
            artifact: name.into(),
            version: "1".into(),
            path: path.to_string_lossy().into_owned(),
            scope: "compile".into(),
            classifier: None,
            source_path: None,
            direct: true,
        });
    }
    for (name, release, feature) in [
        ("legacy", None, 8),
        ("modern", Some(17), 25),
        ("current", None, 25),
        ("shared", Some(17), 17),
    ] {
        let mut module = java_module(name, release, Some(8));
        let home = root.join(name);
        std::fs::create_dir_all(home.join("src/main/java")).unwrap();
        std::fs::write(home.join("release"), format!("JAVA_VERSION=\"{feature}\"")).unwrap();
        module.dependencies.clone_from(&deps);
        module.compilations = module.effective_compilations();
        module.compilations[0].java_home = Some(home.to_string_lossy().into_owned());
        modules.push(module);
    }
    vlie_sync_core::write_project_config(root, &project(modules)).unwrap();
    let scan = scan_classpath(&[root.to_path_buf()]);
    let releases = |name: &str| {
        scan.0
            .iter()
            .filter(|j| j.path == root.join(name))
            .map(|j| j.release)
            .collect::<Vec<_>>()
    };
    assert_eq!(releases("socket.jar"), [Some(8), Some(17), Some(25)]);
    assert_eq!(releases("plain.jar"), [None]);
    let mut db = VlieDatabase::new();
    bootstrap_workspace(&mut db, &mut Vfs::new(), root);
    let fc = db.file_compilations().unwrap();
    assert_eq!(fc.compilations(&db).len(), 4);
    for (id, compilation) in fc.compilations(&db) {
        assert!(
            compilation
                .archives
                .as_ref()
                .unwrap()
                .contains(&root.join("socket.jar"))
        );
        let release = fc.jar_releases(&db)[id];
        let mut reader = vlie_binary_archives::JarReader::from_path(&root.join("socket.jar")).unwrap();
        let entry = &reader.class_entries(Some(release)).unwrap()[0];
        let bytes = reader.read_class_bytes(&entry.1).unwrap();
        assert_eq!(bytes[7], if id.module == "legacy" { 51 } else { 60 });
    }
}

/// REQ-3121: the classpath lists the JDK's platform archives first, the
/// Kotlin stdlib next and the dependencies after them in a
/// stable order, which is the order the prefetch warms them in.
#[test]
fn scan_classpath_lists_platform_then_stdlib_then_dependencies_in_order() {
    let root = tempfile::TempDir::new().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
    let dependencies: Vec<PathBuf> = [
        "stdlib-slice.jar",
        "java-fixtures.jar",
        "kotlin-fixtures.jar",
    ]
    .into_iter()
    .map(|name| {
        let copy = root.path().join(format!("dep-{name}"));
        std::fs::copy(fixtures.join(name), &copy).unwrap();
        copy
    })
    .collect();
    let mut module = module_with_roots("a", &[], &[]);
    module.dependencies = dependencies
        .iter()
        .map(|path| vlie_project_model::DependencyConfig {
            id: path.to_string_lossy().into_owned(),
            group: "g".into(),
            artifact: "a".into(),
            version: "1".into(),
            classifier: None,
            path: path.to_string_lossy().into_owned(),
            source_path: None,
            scope: "compile".into(),
            direct: true,
        })
        .collect();
    vlie_sync_core::write_project_config(root.path(), &project(vec![module])).unwrap();

    let scanned = || scan_classpath(&[root.path().to_path_buf()]).0;
    let jars = scanned();
    let order =
        |jars: &[JarEntry]| -> Vec<PathBuf> { jars.iter().map(|jar| jar.path.clone()).collect() };
    assert_eq!(order(&jars), order(&scanned()), "the order is stable");
    let position = |path: &Path| jars.iter().position(|jar| jar.path == path);
    let first_dependency = dependencies
        .iter()
        .map(|path| position(path).expect("every dependency is listed"))
        .min()
        .unwrap();

    let last_platform = jars.iter().rposition(|jar| jar.jdk_platform);
    if vlie_fixtures::testing::lacks("a JDK", last_platform.is_some()) {
        return;
    }
    let last_platform = last_platform.unwrap();
    assert!(
        jars[..=last_platform].iter().all(|jar| jar.jdk_platform),
        "platform archives come first"
    );
    assert!(last_platform < first_dependency);
    let stdlib = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_fixtures::testing::lacks("the Kotlin standard library jar", stdlib.is_some()) {
        return;
    }
    let stdlib = position(&stdlib.unwrap()).expect("the stdlib is listed");
    assert!(last_platform < stdlib && stdlib < first_dependency);
}

#[test]
fn scan_classpath_deduplicates_missing_archives_preserving_first_seen_order() {
    let root_a = tempfile::TempDir::new().unwrap();
    let root_b = tempfile::TempDir::new().unwrap();
    let dep = |path: PathBuf| vlie_project_model::DependencyConfig {
        id: path.to_string_lossy().into_owned(),
        group: "g".into(),
        artifact: "a".into(),
        version: "1".into(),
        classifier: None,
        path: path.to_string_lossy().into_owned(),
        source_path: None,
        scope: "compile".into(),
        direct: true,
    };
    let shared = root_a.path().join("shared-missing.jar");
    let first = root_a.path().join("first-missing.jar");
    let third = root_b.path().join("third-missing.jar");

    let mod_with_deps = |id: &str, deps: Vec<vlie_project_model::DependencyConfig>| {
        vlie_project_model::ModuleConfig {
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
            dependency_refs: Vec::new(),
            id: id.to_string(),
            display_name: None,
            path: None,
            source_roots: Vec::new(),
            dependencies: deps,
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
        }
    };
    vlie_sync_core::write_project_config(
        root_a.path(),
        &project(vec![mod_with_deps(
            ":a",
            vec![dep(first.clone()), dep(shared.clone())],
        )]),
    )
    .unwrap();
    vlie_sync_core::write_project_config(
        root_b.path(),
        &project(vec![mod_with_deps(
            ":b",
            vec![dep(shared.clone()), dep(third.clone()), dep(first.clone())],
        )]),
    )
    .unwrap();

    let scan = scan_classpath(&[root_a.path().to_path_buf(), root_b.path().to_path_buf()]);
    let unresolved: Vec<PathBuf> = scan
        .1
        .into_iter()
        .filter_map(|w| match w {
            ClasspathWarning::UnresolvedArchive(vlie_sync_core::UnresolvedArchive::NotFound {
                path,
            }) => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(unresolved, vec![first, shared, third]);
}

#[test]
fn bootstrap_and_classpath_singletons_carry_high_durability() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vlie_salsa::Durability;

    #[salsa::tracked(returns(copy))]
    fn read_workspace_inner(db: &dyn vlie_salsa::Db) -> usize {
        let w = db.workspace().unwrap();
        let _ = w.files(db);
        let _ = w.copy_keepers(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_workspace(db: &dyn vlie_salsa::Db) -> usize {
        read_workspace_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_language_versions_inner(db: &dyn vlie_salsa::Db) -> usize {
        let lv = db.language_versions().unwrap();
        let _ = lv.overrides(db);
        let _ = lv.default(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_language_versions(db: &dyn vlie_salsa::Db) -> usize {
        read_language_versions_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_module_assignments_inner(db: &dyn vlie_salsa::Db) -> usize {
        let ma = db.module_assignments().unwrap();
        let _ = ma.by_file(db);
        let _ = ma.dependencies(db);
        let _ = ma.declared_modules(db);
        let _ = ma.workspace_roots(db);
        let _ = ma.generated_roots(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_module_assignments(db: &dyn vlie_salsa::Db) -> usize {
        read_module_assignments_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_file_compilations_inner(db: &dyn vlie_salsa::Db) -> usize {
        let fc = db.file_compilations().unwrap();
        let _ = fc.by_file(db);
        let _ = fc.compilations(db);
        let _ = fc.tests(db);
        let _ = fc.jar_releases(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_file_compilations(db: &dyn vlie_salsa::Db) -> usize {
        read_file_compilations_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_compiler_options_inner(db: &dyn vlie_salsa::Db) -> usize {
        let co = db.compiler_options().unwrap();
        let _ = co.by_module(db);
        let _ = co.by_compilation(db);
        let _ = co.default(db);
        let _ = co.descriptors(db);
        let _ = co.processor_archives(db);
        let _ = co.unpinned_compilations(db);
        let _ = co.unpinned_modules(db);
        let _ = co.module_names(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_compiler_options(db: &dyn vlie_salsa::Db) -> usize {
        read_compiler_options_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_classpath_completeness_inner(db: &dyn vlie_salsa::Db) -> usize {
        let cc = db.classpath_completeness().unwrap();
        let _ = cc.incomplete(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_classpath_completeness(db: &dyn vlie_salsa::Db) -> usize {
        read_classpath_completeness_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_default_build_inner(db: &dyn vlie_salsa::Db) -> usize {
        let b = db.default_build().unwrap();
        let _ = b.unbuilt(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_default_build(db: &dyn vlie_salsa::Db) -> usize {
        read_default_build_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_module_placements_inner(db: &dyn vlie_salsa::Db) -> usize {
        let mp = db.module_placements().unwrap();
        let _ = mp.by_file(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_module_placements(db: &dyn vlie_salsa::Db) -> usize {
        read_module_placements_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_source_paths_inner(db: &dyn vlie_salsa::Db) -> usize {
        let sp = db.source_paths().unwrap();
        let _ = sp.by_module(db);
        let _ = sp.default(db);
        let _ = sp.files(db);
        let _ = sp.by_compilation(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_source_paths(db: &dyn vlie_salsa::Db) -> usize {
        read_source_paths_inner(db)
    }
    #[salsa::tracked(returns(copy))]
    fn read_classpath_inner(db: &dyn vlie_salsa::Db) -> usize {
        let cp = db.classpath().unwrap();
        let _ = cp.jars(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_classpath(db: &dyn vlie_salsa::Db) -> usize {
        read_classpath_inner(db)
    }

    let tmp = tempfile::TempDir::new().unwrap();
    crate::bootstrap::test_support::write_java(tmp.path(), "src/A.java", "class A {}");

    let validations = Arc::new(AtomicUsize::new(0));
    let mut db = VlieDatabase::with_validation_count(validations.clone());
    let mut vfs = Vfs::new();
    let _ = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let _ = apply_classpath(&mut db, ClasspathScan(Vec::new(), Vec::new(), None));

    type SingletonQuery = fn(&dyn vlie_salsa::Db) -> usize;
    let queries: [(&str, SingletonQuery); 10] = [
        ("Workspace", read_workspace),
        ("LanguageVersions", read_language_versions),
        ("ModuleAssignments", read_module_assignments),
        ("FileCompilations", read_file_compilations),
        ("CompilerOptions", read_compiler_options),
        ("ClasspathCompleteness", read_classpath_completeness),
        ("DefaultBuild", read_default_build),
        ("ModulePlacements", read_module_placements),
        ("SourcePaths", read_source_paths),
        ("ClasspathInput", read_classpath),
    ];
    for &(_, query) in &queries {
        assert_eq!(query(&db), 1);
    }

    for (label, durability, expected_delta) in [
        ("LOW", Durability::LOW, 1),
        ("MEDIUM", Durability::MEDIUM, 1),
        ("HIGH", Durability::HIGH, 2),
    ] {
        salsa::Database::synthetic_write(&mut db, durability);
        for &(name, query) in &queries {
            let before = validations.load(Ordering::Relaxed);
            assert_eq!(query(&db), 1);
            assert_eq!(
                validations.load(Ordering::Relaxed) - before,
                expected_delta,
                "{name} expected validation delta {expected_delta} after a {label} write"
            );
        }
    }
}

#[test]
fn a_resolved_archive_replaced_before_authorized_open_is_unreadable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("dependency.jar");
    std::fs::write(&path, "archive").unwrap();
    assert!(vlie_sync_core::compute_jar_hash(&path).is_ok());
    std::fs::remove_file(&path).unwrap();
    let error = open_resolved_archive(&path).unwrap_err();
    let vlie_sync_core::UnresolvedArchive::Unreadable {
        path: reported,
        reason,
    } = error
    else {
        panic!("expected an unreadable archive warning");
    };
    assert_eq!(reported, path);
    assert!(!reason.is_empty());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let classes = directory.path().join("classes");
        std::fs::create_dir(&classes).unwrap();
        std::fs::set_permissions(&classes, std::fs::Permissions::from_mode(0o111)).unwrap();
        let opened = open_resolved_archive(&classes);
        std::fs::set_permissions(&classes, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            matches!(opened, Ok(None)),
            "class directory classification needs search permission"
        );
    }
}
