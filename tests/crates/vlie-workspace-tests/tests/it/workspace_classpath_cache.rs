// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::workspace_bootstrap_fixture::{java_module, module_with_roots, project};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vlie_salsa::{JarEntry, VlieDatabase};
use vlie_test_mocks::database_with_validation_count;
use vlie_vfs::Vfs;
use vlie_workspace::{
    bootstrap::{platform::platform_view, *},
    bootstrap_workspace,
};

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
        let hash = vlie_sync_core::compute_jar_hash(&jar).unwrap();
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

/// Whether some process has the store at `dir` open. An open store shares the
/// lock that a recovery takes alone.
fn store_is_open(dir: &std::path::Path) -> bool {
    let format = format!("format-{}", vlie_store::STORE_FORMAT_VERSION);
    std::fs::File::open(dir.join(format).join("recovery.lock"))
        .is_ok_and(|lock| matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

#[test]
fn classpath_scan_transfers_library_lease_across_snapshot_rebuild_and_drop() {
    let root = tempfile::tempdir().unwrap();
    let shared_cache_dir = root.path().join("isolated-stubs");
    let jar = root.path().join("lib.jar");
    std::fs::write(&jar, b"jar-bytes").unwrap();
    let hash = vlie_sync_core::compute_jar_hash(&jar).unwrap();

    let lease = vlie_library_index::open_stub_cache_at(&shared_cache_dir).unwrap();
    let weak = std::sync::Arc::downgrade(lease.store());
    let scan = ClasspathScan::reconciled(
        vec![JarEntry::new(jar, hash)],
        Vec::new(),
        &[root.path().into()],
        &shared_cache_dir,
        Some(lease),
    );
    assert!(store_is_open(&shared_cache_dir));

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
    assert!(!store_is_open(&shared_cache_dir));
}

/// REQ-9471: a compilation whose toolchain JDK has an image Vlie can't
/// read compiles against the detected JDK's view at its level, never
/// against the unreadable image as an empty platform.
#[test]
fn an_unreadable_toolchain_image_falls_back_to_the_detected_jdk() {
    let detected = platform_view(Some(11));
    if vlie_test_support::lacks("a JDK (JAVA_HOME)", detected.is_some()) {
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
            scan.jars().iter().all(|jar| jar.path != image),
            "the unreadable image joined the classpath"
        );
        assert!(
            scan.jars()
                .iter()
                .any(|jar| jar.path == view && jar.release == view_release),
            "the detected JDK's view at 11 is missing from the classpath"
        );
        let [ClasspathWarning::UnreadableToolchain(warning)] = scan.warnings() else {
            panic!(
                "one warning for the toolchain JDK, got {:?}",
                scan.warnings()
            );
        };
        assert_eq!(warning.home, home);
        assert!(warning.reason.contains(reason), "{warning}");
        assert!(warning.to_string().contains("vlie sync --resync"));

        let resolved = resolve_modules(tmp.path());
        assert_eq!(resolved.synced_root_count, 1);
        let modules = &resolved.modules;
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
        scan.jars()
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
        let mut reader =
            vlie_binary_archives::JarReader::from_path(&root.join("socket.jar")).unwrap();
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

    let scanned = || scan_classpath(&[root.path().to_path_buf()]).into_jars();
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
    if vlie_test_support::lacks("a JDK", last_platform.is_some()) {
        return;
    }
    let last_platform = last_platform.unwrap();
    assert!(
        jars[..=last_platform].iter().all(|jar| jar.jdk_platform),
        "platform archives come first"
    );
    assert!(last_platform < first_dependency);
    let stdlib = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_test_support::lacks("the Kotlin standard library jar", stdlib.is_some()) {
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
        .into_warnings()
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
    super::workspace_bootstrap_fixture::write_java(tmp.path(), "src/A.java", "class A {}");

    let validations = Arc::new(AtomicUsize::new(0));
    let mut db = database_with_validation_count(validations.clone());
    let mut vfs = Vfs::new();
    let _ = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let _ = apply_classpath(&mut db, ClasspathScan::empty());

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
    let dependency = vlie_sync_core::ResolvedJar {
        path: path.clone(),
        hash: vlie_sync_core::compute_jar_hash(&path).unwrap(),
        source_path: None,
    };
    std::fs::remove_file(&path).unwrap();
    let error = dependency.open().unwrap_err();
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
        let dependency = vlie_sync_core::ResolvedJar {
            path: classes.clone(),
            hash: vlie_sync_core::compute_jar_hash(&classes).unwrap(),
            source_path: None,
        };
        std::fs::set_permissions(&classes, std::fs::Permissions::from_mode(0o111)).unwrap();
        let opened = dependency.open();
        std::fs::set_permissions(&classes, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            matches!(opened, Ok(None)),
            "class directory classification needs search permission"
        );
    }
}

/// Java and Kotlin compilation checks report each unreadable toolchain
/// home once, in first encounter order across workspace roots.
#[test]
fn scan_classpath_deduplicates_unreadable_toolchains_in_order() {
    let tmp = tempfile::tempdir().unwrap();
    let temp_root = tmp.path().canonicalize().unwrap();
    let root_a = temp_root.join("project-a");
    let root_b = temp_root.join("project-b");
    for root in [&root_a, &root_b] {
        std::fs::create_dir_all(root.join("source")).unwrap();
    }
    let homes: Vec<_> = (0..3).map(|i| temp_root.join(format!("jdk-{i}"))).collect();
    for home in &homes {
        std::fs::create_dir(home).unwrap();
        std::fs::write(home.join("release"), "JAVA_VERSION=\"99\"\n").unwrap();
    }
    let config = |order: &[usize]| {
        let compilations: Vec<_> = order
            .iter()
            .enumerate()
            .map(|(i, home)| {
                serde_json::json!({"name": format!("comp-{i}"),
                "source_roots": ["source"], "scopes": ["compile"],
                "java_source": 11, "java_home": homes[*home],
                "kotlin_compiler_args": []})
            })
            .collect();
        serde_json::from_value::<vlie_project_model::ProjectConfig>(serde_json::json!({
            "version": 3, "modules": [{"id": ":app", "path": ".", "source_roots": [
                {"path": "source", "kind": "source", "language": "java"}
            ], "compilations": compilations}]
        }))
        .unwrap()
    };
    vlie_sync_core::write_project_config(&root_a, &config(&[0, 1, 0])).unwrap();
    vlie_sync_core::write_project_config(&root_b, &config(&[1, 2, 0])).unwrap();
    let scan = scan_classpath(&[root_a, root_b]);
    let warnings: Vec<_> = scan
        .warnings()
        .iter()
        .filter_map(|warning| match warning {
            ClasspathWarning::UnreadableToolchain(warning) => Some(warning),
            _ => None,
        })
        .collect();
    assert_eq!(
        warnings
            .iter()
            .map(|warning| &warning.home)
            .collect::<Vec<_>>(),
        homes.iter().collect::<Vec<_>>()
    );
    assert!(
        warnings
            .iter()
            .all(|warning| warning.reason.contains("lib/modules"))
    );
}

/// Each classpath scan consumes one complete model even when another
/// thread atomically replaces the published model during scanning.
#[test]
fn scan_classpath_consumes_a_complete_model_during_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let deps = |prefix| ["one", "two"].map(|suffix| root.join(format!("{prefix}-{suffix}.jar")));
    let old_paths = deps("old");
    let new_paths = deps("new");
    let model = |paths: &[PathBuf]| {
        let mut module = module_with_roots("app", &[], &[]);
        module.dependencies = paths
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
        project(vec![module])
    };
    let old_model = model(&old_paths);
    let new_model = model(&new_paths);
    vlie_sync_core::write_project_config(&root, &old_model).unwrap();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            for i in 0..32 {
                let selected = if i % 2 == 0 { &new_model } else { &old_model };
                vlie_sync_core::write_project_config(&root, selected).unwrap();
            }
        });
        start.wait();
        for _ in 0..3 {
            let scan = scan_classpath(std::slice::from_ref(&root));
            let observed: Vec<_> = scan
                .into_warnings()
                .into_iter()
                .filter_map(|warning| match warning {
                    ClasspathWarning::UnresolvedArchive(
                        vlie_sync_core::UnresolvedArchive::NotFound { path },
                    ) => Some(path),
                    _ => None,
                })
                .collect();
            assert!(
                observed == old_paths || observed == new_paths,
                "mixed classpath model: {observed:?}"
            );
        }
    });
}
